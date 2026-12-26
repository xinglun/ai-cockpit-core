use super::{
    GitError, GitRepository, GitTopology, IsolatedExecutionSnapshot, IsolatedStagedTree,
    bounded_process_output_with_input_file, bounded_process_output_with_timeout,
    isolated_staged_tree::{private_git, private_git_command},
    valid_commit_oid,
};
use std::{
    io::{Seek, Write},
    path::Path,
    time::Duration,
};

const MAX_CLOSURE_BYTES: usize = 64 * 1024 * 1024;
const PACK_TIME_LIMIT: Duration = Duration::from_secs(45);
const EXACT_OID_LIMIT: usize = 1024;
const SYNTHETIC_ACTOR: &str = "AI Cockpit Verification";
const SYNTHETIC_EMAIL: &str = "verification@ai-cockpit.invalid";

pub struct PrivateTestedRevision {
    snapshot: IsolatedExecutionSnapshot,
    tested_revision: String,
    original_parent: String,
    source_layout: GitTopology,
}

impl PrivateTestedRevision {
    pub fn root(&self) -> &Path {
        self.snapshot.root()
    }

    pub fn tree_oid(&self) -> &str {
        self.snapshot.tree_oid()
    }

    pub fn tested_revision(&self) -> &str {
        &self.tested_revision
    }

    pub fn verify_current_checkout(&self) -> Result<(), GitError> {
        let root = self.root();
        super::isolated_tree_snapshot::verify_private_execution_checkout(root, self.tree_oid())?;
        verify_revision_identity(
            root,
            self.tested_revision(),
            self.tree_oid(),
            self.original_parent_oid(),
        )
    }

    pub fn original_parent_oid(&self) -> &str {
        &self.original_parent
    }
}

impl IsolatedStagedTree {
    pub fn materialize_private_tested_revision(
        self,
        snapshot: IsolatedExecutionSnapshot,
    ) -> Result<PrivateTestedRevision, GitError> {
        self.verify_exact_execution_snapshot(&snapshot)?;
        let parent = self.parent_oid();
        let tree = self.tree_oid();
        let oid_format = match tree.len() {
            40 => "--object-format=sha1",
            64 => "--object-format=sha256",
            _ => return Err(revision_unverified()),
        };
        if !valid_commit_oid(parent) || parent.len() != tree.len() {
            return Err(revision_unverified());
        }
        let mut requests = tempfile::tempfile().map_err(|_| revision_unverified())?;
        writeln!(requests, "{parent}\n{tree}").map_err(|_| revision_unverified())?;
        requests.rewind().map_err(|_| revision_unverified())?;
        let pack = bounded_process_output_with_input_file(
            private_git_command(self.object_store(), &["pack-objects", "--revs", "--stdout"]),
            requests,
            MAX_CLOSURE_BYTES,
            PACK_TIME_LIMIT,
        )?;
        if !pack.success || !pack.stdout.starts_with(b"PACK") {
            return Err(revision_unverified());
        }

        let root = snapshot.root();
        private_git(root, &["init", "-q", "--template=", oid_format])?;
        let mut data = tempfile::tempfile().map_err(|_| revision_unverified())?;
        data.write_all(&pack.stdout)
            .map_err(|_| revision_unverified())?;
        data.rewind().map_err(|_| revision_unverified())?;
        drop(pack);
        let indexed = bounded_process_output_with_input_file(
            private_git_command(root, &["index-pack", "--stdin"]),
            data,
            EXACT_OID_LIMIT,
            PACK_TIME_LIMIT,
        )?;
        if !indexed.success {
            return Err(revision_unverified());
        }

        let mut commit = private_git_command(
            root,
            &[
                "commit-tree",
                tree,
                "-p",
                parent,
                "--no-gpg-sign",
                "-m",
                "AI Cockpit private candidate for verification only",
            ],
        );
        commit
            .env("GIT_AUTHOR_NAME", SYNTHETIC_ACTOR)
            .env("GIT_AUTHOR_EMAIL", SYNTHETIC_EMAIL)
            .env("GIT_COMMITTER_NAME", SYNTHETIC_ACTOR)
            .env("GIT_COMMITTER_EMAIL", SYNTHETIC_EMAIL)
            .env("GIT_AUTHOR_DATE", "@1 +0000")
            .env("GIT_COMMITTER_DATE", "@1 +0000");
        let created =
            bounded_process_output_with_timeout(commit, EXACT_OID_LIMIT, PACK_TIME_LIMIT)?;
        let tested = exact_oid(&created.stdout)?;
        if !created.success || tested.len() != tree.len() {
            return Err(revision_unverified());
        }
        private_git(root, &["read-tree", tree])?;
        private_git(root, &["update-ref", "--no-deref", "HEAD", tested])?;
        private_git(
            root,
            &[
                "fsck",
                "--connectivity-only",
                "--no-reflogs",
                "--no-dangling",
            ],
        )?;

        verify_revision_identity(root, tested, tree, parent)?;
        Ok(PrivateTestedRevision {
            snapshot,
            tested_revision: tested.to_owned(),
            original_parent: parent.to_owned(),
            source_layout: self.source_layout().clone(),
        })
    }
}

fn verify_revision_identity(
    root: &Path,
    tested: &str,
    tree: &str,
    parent: &str,
) -> Result<(), GitError> {
    let head = private_git(root, &["rev-parse", "--verify", "HEAD"])?;
    let observed_tree = private_git(root, &["rev-parse", "--verify", "HEAD^{tree}"])?;
    let observed_head = exact_oid(&head.stdout)?;
    let observed_commit = private_git(root, &["cat-file", "commit", observed_head])?;
    let parents = GitRepository::parse_commit_parent_oids(&observed_commit.stdout)?;
    if !matches_private_revision!(
        typed,
        observed_head,
        tested,
        exact_oid(&observed_tree.stdout)?,
        tree,
        parents.as_slice(),
        parent,
        exact_value,
        single_owned_parent
    ) {
        return Err(revision_unverified());
    }
    let rechecked_head = private_git(root, &["rev-parse", "--verify", "HEAD"])?;
    if !private_head_still_current!(
        observed_head,
        exact_oid(&rechecked_head.stdout)?,
        exact_value
    ) {
        return Err(revision_unverified());
    }
    Ok(())
}

mod selection_rule;
use selection_rule::{
    exact_optional_identity, matches_private_commit_content, matches_private_revision,
    private_head_still_current,
};

fn exact_value<T: Eq + ?Sized>(left: &T, right: &T) -> bool {
    left == right
}

fn single_owned_parent(parents: &[String]) -> Option<&str> {
    match parents {
        [parent] => Some(parent.as_str()),
        _ => None,
    }
}

fn exact_oid(stdout: &[u8]) -> Result<&str, GitError> {
    let oid = std::str::from_utf8(stdout)
        .map_err(|_| revision_unverified())?
        .trim();
    if valid_commit_oid(oid) {
        Ok(oid)
    } else {
        Err(revision_unverified())
    }
}

fn revision_unverified() -> GitError {
    GitError::Command(
        "standalone private revision does not verify exact candidate tree and real parent".into(),
    )
}

mod final_commit;
pub use final_commit::ImportedFinalCommit;

mod local_send;
pub use local_send::LocalOrdinaryGitSend;
mod committed_branch;
pub use committed_branch::{BranchPublish, BranchPublishRefusal};
