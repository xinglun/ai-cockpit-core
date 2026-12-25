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

    let wrong_index = cockpit_git::StagedRegularFileReview {
        head_oid: witness.head_oid.clone(),
        index_digest: "sha256:ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff"
            .into(),
        blob_oid: witness.blob_oid.clone(),
        bytes: witness.bytes.clone(),
    };
    assert!(
        git_repo
            .materialize_isolated_staged_regular_tree(RULE, 1024, &wrong_index)
            .is_err()
    );
    assert!(
        git_repo
            .materialize_isolated_staged_regular_tree("ordinary.txt", 1024, &witness)
            .is_err()
    );

    let extra_tree = git_repo
        .materialize_isolated_staged_regular_tree(RULE, 1024, &witness)
        .unwrap();
    let extra_snapshot = extra_tree.materialize_execution_snapshot().unwrap();
    fs::write(
        extra_snapshot.root().join("unexpected.txt"),
        b"not in the tree",
    )
    .unwrap();
    assert!(
        extra_tree
            .materialize_private_tested_revision(extra_snapshot)
            .is_err()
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
    let extra_parent = git(
        root,
        &[
            "commit-tree",
            &expected_tree,
            "-p",
            expected_parent,
            "-p",
            original_older,
            "-m",
            "Same first parent with an extra parent",
        ],
    );
    let extra_parent = std::str::from_utf8(&extra_parent).unwrap().trim();
    let not_current = git(
        root,
        &[
            "commit-tree",
            &expected_tree,
            "-p",
            expected_parent,
            "-m",
            "Exact content not at HEAD",
        ],
    );
    let not_current = std::str::from_utf8(&not_current).unwrap().trim();
    assert!(
        revision
            .import_final_commit(&git_repo, not_current)
            .is_err()
    );
    for wrong in [wrong_parent, wrong_tree, extra_parent] {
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

    let reset_fixture_ref = |fixture: &Path, observed: &[u8]| {
        if observed != head.as_slice() {
            git(
                fixture,
                &[
                    "update-ref",
                    full_ref,
                    expected_parent,
                    std::str::from_utf8(observed).unwrap().trim(),
                ],
            );
        }
    };
    let target_changed_during_authority =
        revision.import_final_commit(&git_repo, final_oid).unwrap();
    let target_result = target_changed_during_authority.send_bound_local_branch_once_if_current(
        &git_repo,
        "reviewed",
        remote_text,
        full_ref,
        || {
            git(
                root,
                &["remote", "set-url", "--push", "reviewed", alternate_text],
            );
            true
        },
    );
    let target_remote_after = git(&remote, &["rev-parse", full_ref]);
    let target_alternate_after = git(&alternate, &["rev-parse", full_ref]);
    reset_fixture_ref(&remote, &target_remote_after);
    reset_fixture_ref(&alternate, &target_alternate_after);
    git(root, &["config", "--unset-all", "remote.reviewed.pushurl"]);

    let source_changed_during_authority =
        revision.import_final_commit(&git_repo, final_oid).unwrap();
    let source_result = source_changed_during_authority.send_bound_local_branch_once_if_current(
        &git_repo,
        "reviewed",
        remote_text,
        full_ref,
        || {
            git(root, &["update-ref", "HEAD", wrong_parent, final_oid]);
            true
        },
    );
    let source_remote_after = git(&remote, &["rev-parse", full_ref]);
    let source_alternate_after = git(&alternate, &["rev-parse", full_ref]);
    reset_fixture_ref(&remote, &source_remote_after);
    reset_fixture_ref(&alternate, &source_alternate_after);
    git(root, &["update-ref", "HEAD", final_oid, wrong_parent]);
    let private_hooks = revision.root().join(".git/hooks");
    let hooks_existed = private_hooks.is_dir();
    let inert_marker = private_hooks.join("inert-fixture-marker");
    let private_config_changed_during_authority =
        revision.import_final_commit(&git_repo, final_oid).unwrap();
    let private_config_result = private_config_changed_during_authority
        .send_bound_local_branch_once_if_current(
            &git_repo,
            "reviewed",
            remote_text,
            full_ref,
            || {
                fs::create_dir_all(&private_hooks).unwrap();
                fs::write(&inert_marker, b"inert file, not a Git hook").unwrap();
                true
            },
        );
    let private_remote_after = git(&remote, &["rev-parse", full_ref]);
    let private_alternate_after = git(&alternate, &["rev-parse", full_ref]);
    reset_fixture_ref(&remote, &private_remote_after);
    reset_fixture_ref(&alternate, &private_alternate_after);
    fs::remove_file(&inert_marker).unwrap();
    if !hooks_existed {
        fs::remove_dir(&private_hooks).unwrap();
    }
    eprintln!(
        "final authority before={} target={target_result:?} original_after={} alternate_after={}, source={source_result:?} original_after={} alternate_after={}, private-config={private_config_result:?} original_after={} alternate_after={}",
        String::from_utf8_lossy(&head).trim(),
        String::from_utf8_lossy(&target_remote_after).trim(),
        String::from_utf8_lossy(&target_alternate_after).trim(),
        String::from_utf8_lossy(&source_remote_after).trim(),
        String::from_utf8_lossy(&source_alternate_after).trim(),
        String::from_utf8_lossy(&private_remote_after).trim(),
        String::from_utf8_lossy(&private_alternate_after).trim()
    );
    assert!(
        target_result == LocalOrdinaryGitSend::Refused
            && target_remote_after == head
            && target_alternate_after == head
            && source_result == LocalOrdinaryGitSend::Refused
            && source_remote_after == head
            && source_alternate_after == head
            && private_config_result == LocalOrdinaryGitSend::Refused
            && private_remote_after == head
            && private_alternate_after == head,
        "final authority drift must be refused before any send: before={}, target drift result={target_result:?} original_after={} alternate_after={}, source drift result={source_result:?} original_after={} alternate_after={}, private-config drift result={private_config_result:?} original_after={} alternate_after={}",
        String::from_utf8_lossy(&head).trim(),
        String::from_utf8_lossy(&target_remote_after).trim(),
        String::from_utf8_lossy(&target_alternate_after).trim(),
        String::from_utf8_lossy(&source_remote_after).trim(),
        String::from_utf8_lossy(&source_alternate_after).trim(),
        String::from_utf8_lossy(&private_remote_after).trim(),
        String::from_utf8_lossy(&private_alternate_after).trim()
    );

    let bare_before = git(
        &remote,
        &["--git-dir", ".", "rev-parse", "--is-bare-repository"],
    );
    let transport_changed_during_authority =
        revision.import_final_commit(&git_repo, final_oid).unwrap();
    let transport_result = transport_changed_during_authority
        .send_bound_local_branch_once_if_current(
            &git_repo,
            "reviewed",
            remote_text,
            full_ref,
            || {
                git(&remote, &["--git-dir", ".", "config", "core.bare", "false"]);
                git(
                    &remote,
                    &[
                        "--git-dir",
                        ".",
                        "config",
                        "receive.denyCurrentBranch",
                        "ignore",
                    ],
                );
                true
            },
        );
    let bare_after = git(
        &remote,
        &["--git-dir", ".", "rev-parse", "--is-bare-repository"],
    );
    let transport_remote_after = git(&remote, &["--git-dir", ".", "rev-parse", full_ref]);
    let transport_alternate_after = git(&alternate, &["rev-parse", full_ref]);
    git(&remote, &["--git-dir", ".", "config", "core.bare", "true"]);
    git(
        &remote,
        &[
            "--git-dir",
            ".",
            "config",
            "--unset",
            "receive.denyCurrentBranch",
        ],
    );
    reset_fixture_ref(&remote, &transport_remote_after);
    reset_fixture_ref(&alternate, &transport_alternate_after);
    let transport_observation = format!(
        "bare transport drift: before_bare={} after_bare={} result={transport_result:?} before={} original_after={} alternate_after={}",
        String::from_utf8_lossy(&bare_before).trim(),
        String::from_utf8_lossy(&bare_after).trim(),
        String::from_utf8_lossy(&head).trim(),
        String::from_utf8_lossy(&transport_remote_after).trim(),
        String::from_utf8_lossy(&transport_alternate_after).trim()
    );
    eprintln!("{transport_observation}");
    assert_eq!(bare_before, b"true\n");
    assert_eq!(bare_after, b"false\n");
    assert!(
        transport_result == LocalOrdinaryGitSend::Refused
            && transport_remote_after == head
            && transport_alternate_after == head,
        "{transport_observation}"
    );

    let stale_parent = revision.import_final_commit(&git_repo, final_oid).unwrap();
    let send = stale_parent.send_bound_local_branch_once_if_current(
        &git_repo,
        "reviewed",
        remote_text,
        full_ref,
        || {
            git(
                &remote,
                &["update-ref", full_ref, original_older, expected_parent],
            );
            true
        },
    );
    assert_eq!(send, LocalOrdinaryGitSend::Unconfirmed);
    assert_eq!(git(&remote, &["rev-parse", full_ref]), oldest);
    git(
        &remote,
        &["update-ref", full_ref, expected_parent, original_older],
    );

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
