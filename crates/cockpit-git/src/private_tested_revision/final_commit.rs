use super::{
    PrivateTestedRevision, exact_oid, exact_value, private_git_command,
    selection_rule::{
        exact_optional_identity, final_commit_at_reviewed_source, matches_private_commit_content,
    },
    single_owned_parent,
};
use crate::{
    GitError, GitRepository, bounded_process_output_with_input_file,
    bounded_process_output_with_timeout, valid_commit_oid, with_observation_deadline,
};
use std::{
    io::{Seek, Write},
    time::{Duration, Instant},
};

const MAX_FINAL_COMMIT_BYTES: usize = 64 * 1024;
const IMPORT_BUDGET: Duration = Duration::from_secs(15);

pub struct ImportedFinalCommit<'a> {
    checkout: &'a PrivateTestedRevision,
    revision: String,
}

impl ImportedFinalCommit<'_> {
    pub fn revision(&self) -> &str {
        &self.revision
    }

    pub fn checkout(&self) -> &PrivateTestedRevision {
        self.checkout
    }
}

impl PrivateTestedRevision {
    pub fn import_final_commit<'a>(
        &'a self,
        source: &GitRepository,
        revision: &str,
    ) -> Result<ImportedFinalCommit<'a>, GitError> {
        if !valid_commit_oid(revision)
            || revision.len() != self.tree_oid().len()
            || revision == self.tested_revision()
        {
            return Err(import_unverified());
        }
        self.verify_current_checkout()?;
        let deadline = Instant::now() + IMPORT_BUDGET;
        let observes_same_checkout = || self.observes_final_source(source, revision, deadline);
        if !observes_same_checkout() {
            return Err(import_unverified());
        }
        let source_tree = GitRepository::commit_tree_oid_until(source.root(), revision, deadline)?;
        let source_parents = with_observation_deadline(deadline, || {
            source.commit_parent_oids_bounded(revision, MAX_FINAL_COMMIT_BYTES)
        })?;
        if !observes_same_checkout()
            || !matches_private_commit_content!(
                source_tree.as_str(),
                self.tree_oid(),
                source_parents.as_slice(),
                self.original_parent_oid(),
                exact_value,
                single_owned_parent
            )
        {
            return Err(import_unverified());
        }

        let raw = bounded_process_output_with_timeout(
            private_git_command(source.root(), &["cat-file", "commit", revision]),
            MAX_FINAL_COMMIT_BYTES,
            remaining(deadline)?,
        )?;
        if !raw.success {
            return Err(import_unverified());
        }
        let mut input = tempfile::tempfile().map_err(|_| import_unverified())?;
        input
            .write_all(&raw.stdout)
            .map_err(|_| import_unverified())?;
        input.rewind().map_err(|_| import_unverified())?;
        let written = bounded_process_output_with_input_file(
            private_git_command(
                self.root(),
                &["hash-object", "-t", "commit", "-w", "--stdin"],
            ),
            input,
            1024,
            remaining(deadline)?,
        )?;
        if !written.success || exact_oid(&written.stdout)? != revision || !observes_same_checkout()
        {
            return Err(import_unverified());
        }
        let private = GitRepository::discover(self.root())?;
        let final_tree = GitRepository::commit_tree_oid_until(private.root(), revision, deadline)?;
        let parents = with_observation_deadline(deadline, || {
            private.commit_parent_oids_bounded(revision, MAX_FINAL_COMMIT_BYTES)
        })?;
        if !observes_same_checkout()
            || !matches_private_commit_content!(
                final_tree.as_str(),
                self.tree_oid(),
                parents.as_slice(),
                self.original_parent_oid(),
                exact_value,
                single_owned_parent
            )
        {
            return Err(import_unverified());
        }
        Ok(ImportedFinalCommit {
            checkout: self,
            revision: revision.to_owned(),
        })
    }

    pub(super) fn observes_final_source(
        &self,
        source: &GitRepository,
        revision: &str,
        deadline: Instant,
    ) -> bool {
        let expected = &self.source_layout;
        with_observation_deadline(deadline, || source.topology()).is_ok_and(|current| {
            final_commit_at_reviewed_source!(
                typed,
                &current,
                expected,
                revision,
                self.tested_revision(),
                exact_value,
                exact_head_identity
            )
        })
    }
}

fn exact_head_identity(observed: &Option<String>, expected: &str) -> bool {
    exact_optional_identity!(observed.as_deref(), expected, exact_value)
}

fn remaining(deadline: Instant) -> Result<Duration, GitError> {
    let time = deadline.saturating_duration_since(Instant::now());
    if time.is_zero() {
        Err(import_unverified())
    } else {
        Ok(time)
    }
}

fn import_unverified() -> GitError {
    GitError::Command(
        "final local commit does not match the reviewed checkout, tree and parent".into(),
    )
}
