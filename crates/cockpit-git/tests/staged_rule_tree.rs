use cockpit_git::GitRepository;
use std::{fs, path::Path, process::Command};

const RULE: &str = ".ai/governance/rules.toml";

fn git(root: &Path, args: &[&str]) -> Vec<u8> {
    let out = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}: {}",
        args.join(" "),
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

#[test]
fn isolated_tree_matches_staged_bytes_and_never_changes_source_objects_or_refs() {
    let repo = tempfile::tempdir().unwrap();
    let checkout = repo.path().join("checkout");
    fs::create_dir(&checkout).unwrap();
    let root = checkout.as_path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Synthetic fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["config", "commit.gpgsign", "false"]);
    fs::create_dir_all(root.join(".ai/governance")).unwrap();
    fs::write(root.join(RULE), b"base\n").unwrap();
    fs::write(root.join("ordinary.txt"), b"unchanged\n").unwrap();
    fs::write(root.join(".gitattributes"), b"ordinary.txt export-ignore\n").unwrap();
    git(root, &["add", "--", RULE, "ordinary.txt", ".gitattributes"]);
    git(root, &["commit", "-qm", "baseline"]);
    let oldest = git(root, &["rev-parse", "HEAD"]);
    git(root, &["commit", "--allow-empty", "-qm", "real parent"]);
    fs::write(root.join(RULE), b"staged exact bytes\n").unwrap();
    git(root, &["add", "--", RULE]);
    fs::write(root.join(RULE), b"unstaged replacement\n").unwrap();
    let git_repo = GitRepository::discover(root).unwrap();
    let witness = git_repo
        .read_exact_staged_regular_file(RULE, 1024)
        .unwrap()
        .unwrap();
    let head = git(root, &["rev-parse", "HEAD"]);
    let refs = git(root, &["show-ref"]);
    let index = git(root, &["ls-files", "--stage", "-z"]);
    let objects = git(root, &["count-objects", "-v"]);

    let tree = git_repo
        .materialize_isolated_staged_regular_tree(RULE, 1024, &witness)
        .unwrap();
    let query = format!("{}:{RULE}", tree.tree_oid());
    assert_eq!(
        git(tree.object_store(), &["cat-file", "blob", &query]),
        b"staged exact bytes\n"
    );
    let ordinary = format!("{}:ordinary.txt", tree.tree_oid());
    assert_eq!(
        git(tree.object_store(), &["cat-file", "blob", &ordinary]),
        b"unchanged\n"
    );
    assert_eq!(
        tree.parent_oid(),
        String::from_utf8(head.clone()).unwrap().trim()
    );
    assert_eq!(git(root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(root, &["show-ref"]), refs);
    assert_eq!(git(root, &["ls-files", "--stage", "-z"]), index);
    assert_eq!(git(root, &["count-objects", "-v"]), objects);
    assert_eq!(
        fs::read(root.join(RULE)).unwrap(),
        b"unstaged replacement\n"
    );

    let changed_tree = git_repo
        .materialize_isolated_staged_regular_tree(RULE, 1024, &witness)
        .unwrap();
    let changed_snapshot = changed_tree.materialize_execution_snapshot().unwrap();
    fs::write(
        changed_snapshot.root().join(RULE),
        b"bytes changed after verification\n",
    )
    .unwrap();
    assert!(
        changed_tree
            .materialize_private_tested_revision(changed_snapshot)
            .is_err()
    );

    let snapshot = tree.materialize_execution_snapshot().unwrap();
    assert_eq!(snapshot.tree_oid(), tree.tree_oid());
    assert_eq!(
        fs::read(snapshot.root().join(RULE)).unwrap(),
        b"staged exact bytes\n"
    );
    assert_eq!(
        fs::read(snapshot.root().join("ordinary.txt")).unwrap(),
        b"unchanged\n"
    );
    assert!(!snapshot.root().join(".git").exists());
    let private = tree.object_store().to_owned();

    let expected_tree = snapshot.tree_oid().to_owned();
    let revision = tree.materialize_private_tested_revision(snapshot).unwrap();
    assert!(!private.exists());
    assert_eq!(
        fs::read(revision.root().join(RULE)).unwrap(),
        b"staged exact bytes\n"
    );
    assert_eq!(revision.tree_oid(), expected_tree);
    assert_eq!(git(revision.root(), &["rev-parse", "HEAD^"]), head);
    assert_eq!(git(revision.root(), &["merge-base", "HEAD", "HEAD^"]), head);
    assert_eq!(
        revision.original_parent_oid(),
        String::from_utf8(head.clone()).unwrap().trim()
    );
    assert_eq!(
        git(revision.root(), &["rev-parse", "HEAD"]),
        format!("{}\n", revision.tested_revision()).as_bytes()
    );
    assert_eq!(
        git(revision.root(), &["rev-parse", "HEAD^{tree}"]),
        format!("{expected_tree}\n").as_bytes()
    );
    assert_eq!(
        git(
            revision.root(),
            &["cat-file", "blob", "HEAD:.ai/governance/rules.toml"]
        ),
        b"staged exact bytes\n"
    );
    assert!(
        !revision
            .root()
            .join(".git/objects/info/alternates")
            .exists()
    );
    assert_eq!(git(root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(root, &["show-ref"]), refs);
    assert_eq!(git(root, &["count-objects", "-v"]), objects);
    let source_metadata = root.join(".git");
    let source_offline = root.join("original-git-offline");
    fs::rename(&source_metadata, &source_offline).unwrap();
    assert_eq!(git(revision.root(), &["rev-parse", "HEAD^^"]), oldest);
    assert_eq!(
        git(
            revision.root(),
            &["cat-file", "blob", "HEAD:.ai/governance/rules.toml"]
        ),
        b"staged exact bytes\n"
    );
    fs::rename(&source_offline, &source_metadata).unwrap();
    revision.verify_current_checkout().unwrap();

    let expected_parent = revision.original_parent_oid();
    assert_eq!(
        git(root, &["write-tree"]),
        format!("{expected_tree}\n").as_bytes()
    );
    let original_older = std::str::from_utf8(&oldest).unwrap().trim();
    let wrong_parent = git(
        root,
        &[
            "commit-tree",
            &expected_tree,
            "-p",
            original_older,
            "-m",
            "Different parent",
        ],
    );
    let wrong_parent = std::str::from_utf8(&wrong_parent).unwrap().trim();
    let baseline_tree = git(root, &["rev-parse", "HEAD^{tree}"]);
    let baseline_tree = std::str::from_utf8(&baseline_tree).unwrap().trim();
    let wrong_tree = git(
        root,
        &[
            "commit-tree",
            baseline_tree,
            "-p",
            expected_parent,
            "-m",
            "Different tree",
        ],
    );
    let wrong_tree = std::str::from_utf8(&wrong_tree).unwrap().trim();
    for wrong in [wrong_parent, wrong_tree] {
        git(root, &["update-ref", "HEAD", wrong, expected_parent]);
        assert!(revision.import_final_commit(&git_repo, wrong).is_err());
        git(root, &["update-ref", "HEAD", expected_parent, wrong]);
    }
    assert!(
        revision
            .import_final_commit(&git_repo, revision.tested_revision())
            .is_err()
    );

    let base = repo.path().canonicalize().unwrap();
    let remote = base.join("rule-source.git");
    let remote_text = remote.to_str().unwrap();
    let full_ref = git(root, &["symbolic-ref", "HEAD"]);
    let full_ref = std::str::from_utf8(&full_ref).unwrap().trim();
    git(
        root,
        &[
            "clone",
            "--bare",
            "--no-local",
            "-q",
            ".",
            "../rule-source.git",
        ],
    );
    assert_eq!(remote.canonicalize().unwrap(), remote);
    git(root, &["remote", "add", "reviewed", remote_text]);
    git(root, &["commit", "-qm", "Reviewed final rule"]);
    let final_oid = git(root, &["rev-parse", "HEAD"]);
    let final_oid = std::str::from_utf8(&final_oid).unwrap().trim();
    let source_before = git(root, &["count-objects", "-v"]);
    let final_witness = revision.import_final_commit(&git_repo, final_oid).unwrap();
    assert_eq!(final_witness.revision(), final_oid);
    assert_ne!(final_witness.revision(), revision.tested_revision());
    assert_eq!(
        git(revision.root(), &["cat-file", "commit", final_oid]),
        git(root, &["cat-file", "commit", final_oid])
    );
    assert_eq!(git(root, &["count-objects", "-v"]), source_before);
    revision.verify_current_checkout().unwrap();

    use cockpit_git::LocalOrdinaryGitSend;
    let alternate = base.join("other.git");
    let alternate_text = alternate.to_str().unwrap();
    git(
        &remote,
        &["clone", "--bare", "--no-local", "-q", ".", "../other.git"],
    );
    git(
        root,
        &["remote", "set-url", "--push", "reviewed", alternate_text],
    );
    assert_eq!(
        final_witness.send_bound_local_branch_once(&git_repo, "reviewed", remote_text, full_ref),
        LocalOrdinaryGitSend::Refused
    );
    assert_eq!(git(&remote, &["rev-parse", full_ref]), head);
    assert_eq!(git(&alternate, &["rev-parse", full_ref]), head);
    git(root, &["config", "--unset-all", "remote.reviewed.pushurl"]);

    let final_witness = revision.import_final_commit(&git_repo, final_oid).unwrap();
    assert_eq!(
        final_witness.send_bound_local_branch_once(&git_repo, "reviewed", remote_text, full_ref),
        LocalOrdinaryGitSend::Confirmed
    );
    assert_eq!(
        git(&remote, &["rev-parse", full_ref]),
        format!("{final_oid}\n").as_bytes()
    );
    assert_eq!(git(&alternate, &["rev-parse", full_ref]), head);

    let stale = revision.import_final_commit(&git_repo, final_oid).unwrap();
    assert_eq!(
        stale.send_bound_local_branch_once(&git_repo, "reviewed", remote_text, full_ref),
        LocalOrdinaryGitSend::Refused
    );

    fs::write(
        revision.root().join(RULE),
        b"snapshot file changed by test runner\n",
    )
    .unwrap();
    assert!(revision.verify_current_checkout().is_err());
    let execution_path = revision.root().to_owned();
    drop(revision);
    assert!(!execution_path.exists());
    git(root, &["add", "--", RULE]);
    assert!(
        git_repo
            .materialize_isolated_staged_regular_tree(RULE, 1024, &witness)
            .is_err()
    );
}
