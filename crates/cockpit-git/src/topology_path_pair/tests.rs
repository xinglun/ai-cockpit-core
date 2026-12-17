use super::*;
use std::{cell::Cell, time::Duration};

fn capture(exit_code: Option<i32>, body: &[u8]) -> BoundedGitOutput {
    BoundedGitOutput {
        success: exit_code == Some(0),
        stdout: body.to_vec(),
        stderr: Vec::new(),
        exit_code,
    }
}

fn paths(dir: &Path) -> (PathBuf, PathBuf) {
    (dir.to_owned(), dir.to_owned())
}

#[test]
fn complete_canonical_pair_saves_one_command_and_rejects_caps_or_ambiguous_frames() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let known = root.join("metadata with spaces");
    std::fs::create_dir(&known).unwrap();
    let joined = b"metadata with spaces\nmetadata with spaces\n";
    let legacy_calls = Cell::new(0);
    let choose = |observed| {
        select_pair(
            observed,
            &root,
            || true,
            || {
                legacy_calls.set(legacy_calls.get() + 2);
                Ok(paths(&root))
            },
        )
        .unwrap()
    };
    assert_eq!(choose(Ok(capture(Some(0), joined))), paths(&known));
    assert_eq!(legacy_calls.get(), 0);
    for output in [
        capture(Some(1), joined),
        capture(Some(0), b"metadata with spaces\r\nmetadata with spaces\r\n"),
        capture(Some(0), b"metadata with spaces \nmetadata with spaces\n"),
        capture(Some(0), b"metadata with spaces\nmetadata\nextra\n"),
        capture(Some(0), b"metadata with spaces\nmetadata-with-\xff\n"),
        capture(Some(0), b"metadata with spaces\nmissing\n"),
        capture(Some(0), b"metadata with spaces\n"),
        capture(Some(0), b"metadata with spaces\nmetadata with spaces"),
        capture(
            Some(0),
            &vec![b'a'; super::super::SCOPED_GIT_OUTPUT_BYTES + 1],
        ),
    ] {
        let before = legacy_calls.get();
        assert_eq!(choose(Ok(output)), paths(&root));
        assert_eq!(legacy_calls.get(), before + 2);
    }

    let rooted =
        |first: &Path, suffix: &str| format!("{}\n{suffix}", first.to_str().unwrap()).into_bytes();
    let known = rooted(&root, "metadata with spaces\nmetadata with spaces\n");
    assert_eq!(
        select_rooted_pair(Ok(capture(Some(0), &known)), &root, || true).unwrap(),
        Some(paths(&root.join("metadata with spaces")))
    );
    let foreign = root.join("foreign");
    for paths in [".\n.\n", "missing dir\nmissing common dir\n"] {
        let output = capture(Some(0), &rooted(&foreign, paths));
        assert!(matches!(
            select_rooted_pair(Ok(output), &root, || true),
            Err(GitError::InvalidTopology(path)) if path == root
        ));
    }
    let mut unsuitable = vec![
        rooted(&foreign, ".\n"),
        rooted(&foreign, ".\n.\nextra\n"),
        b".\n.\n.\n".to_vec(),
    ];
    unsuitable.extend(
        [
            "metadata with spaces\n",
            "metadata\nextra\nline\n",
            "metadata\nextra\r\n",
            "metadata with spaces \nmetadata with spaces\n",
            "metadata with spaces\nmissing\n",
            "metadata with spaces\nmetadata with spaces",
        ]
        .map(|suffix| rooted(&root, suffix)),
    );
    for bytes in unsuitable {
        assert_eq!(
            select_rooted_pair(Ok(capture(Some(0), &bytes)), &root, || true).unwrap(),
            None
        );
    }
    assert_eq!(
        select_rooted_pair(Ok(capture(Some(128), &known)), &root, || true).unwrap(),
        None
    );
    assert!(rooted_query_may_use_native_environment(|_| false));
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_IMPLICIT_WORK_TREE",
        "GIT_CEILING_DIRECTORIES",
        "GIT_DISCOVERY_ACROSS_FILESYSTEM",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
    ] {
        assert!(!rooted_query_may_use_native_environment(
            |present| present == key
        ));
    }
    assert!(rooted_query_may_use_native_environment(
        |present| present == "GIT_ALLOW_PROTOCOL"
    ));
    let issued = Cell::new(0);
    let expired = Instant::now() - Duration::from_millis(1);
    let error = observe_pair_before(expired, || {
        issued.set(issued.get() + 1);
        Ok(capture(Some(0), joined))
    })
    .unwrap_err();
    assert!(matches!(error, GitError::CommandTimeout { timeout_ms: 0 }));
    assert_eq!(issued.get(), 0);
}

#[test]
fn every_capture_error_unknown_exit_or_exhausted_deadline_stops_without_fallback() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let fallback = || -> Result<_, GitError> { panic!("unconfirmed capture must not retry") };
    for error in [
        GitError::CommandTimeout { timeout_ms: 17 },
        GitError::OutputPipeCloseTimeout { timeout_ms: 19 },
        GitError::OutputLimitExceeded { limit: 23 },
        GitError::Command("unconfirmed child result".into()),
    ] {
        let before = error.to_string();
        let variant = std::mem::discriminant(&error);
        let after = select_pair(Err(error), &root, || true, fallback).unwrap_err();
        assert_eq!(std::mem::discriminant(&after), variant);
        assert_eq!(after.to_string(), before);
    }
    assert!(matches!(
        select_pair(Ok(capture(None, b".\n.\n")), &root, || true, fallback),
        Err(GitError::Command(_))
    ));
    for exit in [Some(0), Some(128)] {
        let error =
            select_pair(Ok(capture(exit, b".\n.\n")), &root, || false, fallback).unwrap_err();
        assert!(matches!(error, GitError::CommandTimeout { timeout_ms: 0 }));
    }
    let checked = Cell::new(false);
    let expired_while_canonicalizing = select_pair(
        Ok(capture(Some(0), b".\n.\n")),
        &root,
        || !checked.replace(true),
        fallback,
    );
    assert!(matches!(
        expired_while_canonicalizing,
        Err(GitError::CommandTimeout { timeout_ms: 0 })
    ));
    assert!(matches!(
        select_rooted_pair(Ok(capture(None, b"ignored")), &root, || true),
        Err(GitError::Command(_))
    ));
    assert!(matches!(
        select_rooted_pair(
            Err(GitError::OutputPipeCloseTimeout { timeout_ms: 37 }),
            &root,
            || true
        ),
        Err(GitError::OutputPipeCloseTimeout { timeout_ms: 37 })
    ));
    assert!(matches!(
        select_rooted_pair(Ok(capture(Some(0), b"ignored")), &root, || false),
        Err(GitError::CommandTimeout { timeout_ms: 0 })
    ));
    assert!(TEST_QUERIES.replace(Some(Vec::new())).is_none());
    let expired_root = with_observation_deadline(Instant::now(), || {
        GitRepository::observe_registered_root_topology(&root)
    });
    if cfg!(windows) {
        assert!(expired_root.unwrap().is_none());
    } else {
        assert!(matches!(
            expired_root,
            Err(GitError::CommandTimeout { timeout_ms: 0 })
        ));
    }
    assert!(TEST_QUERIES.replace(None).unwrap().is_empty());
    let denial = select_pair(
        Ok(capture(Some(128), b"")),
        &root,
        || true,
        || Err(GitError::InvalidTopology(root.clone())),
    );
    assert!(matches!(denial, Err(GitError::InvalidTopology(path)) if path == root));
}

#[test]
fn bounded_topology_matches_legacy_git_for_primary_linked_unborn_and_detached() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let primary = base.join("primary");
    let linked = base.join("linked path");
    let run = |root: &Path, args: &[&str]| {
        let mut command = observation_command();
        let output = command
            .arg("-C")
            .arg(root)
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", base.join("no-global-config"))
            .env("GIT_AUTHOR_NAME", "Synthetic")
            .env("GIT_AUTHOR_EMAIL", "synthetic@example.invalid")
            .env("GIT_COMMITTER_NAME", "Synthetic")
            .env("GIT_COMMITTER_EMAIL", "synthetic@example.invalid")
            .output()
            .unwrap();
        assert!(output.status.success());
    };
    std::fs::create_dir(&primary).unwrap();
    run(&primary, &["init", "--quiet"]);
    let verify = |root: &Path| {
        let repo = GitRepository::discover(root).unwrap();
        let start_queries = || assert!(TEST_QUERIES.replace(Some(Vec::new())).is_none());
        let take_queries = || TEST_QUERIES.replace(None).unwrap();
        start_queries();
        let legacy = repo.topology().unwrap();
        let old_queries = take_queries();
        assert_eq!(old_queries, ["git_dir", "common_dir", "branch", "head"]);
        start_queries();
        let actual = with_observation_deadline(Instant::now() + Duration::from_secs(3), || {
            repo.topology_with_bounded_path_pair()
        })
        .unwrap();
        let fresh_queries = take_queries();
        if cfg!(windows) {
            assert_eq!(fresh_queries, old_queries);
        } else {
            assert_eq!(fresh_queries, ["pair", "branch", "head"]);
        }
        assert_eq!(actual, legacy);

        start_queries();
        let old_registered =
            with_observation_deadline(Instant::now() + Duration::from_secs(3), || {
                GitRepository::discover(root)?.topology_with_bounded_path_pair()
            })
            .unwrap();
        let registered_queries = take_queries();
        start_queries();
        let rooted = with_observation_deadline(Instant::now() + Duration::from_secs(3), || {
            GitRepository::observe_registered_root_topology(root)
        })
        .unwrap();
        let combined_queries = take_queries();
        if cfg!(windows) {
            assert!(rooted.is_none());
            assert!(combined_queries.is_empty());
            assert_eq!(
                registered_queries,
                ["discover", "git_dir", "common_dir", "branch", "head"]
            );
        } else {
            assert_eq!(rooted.as_ref(), Some(&old_registered));
            assert_eq!(registered_queries, ["discover", "pair", "branch", "head"]);
            assert_eq!(combined_queries, ["rooted_pair", "branch", "head"]);
        }
        actual
    };
    assert!(verify(&primary).head.is_none());
    run(
        &primary,
        &["commit", "--quiet", "--allow-empty", "-m", "synthetic"],
    );
    run(
        &primary,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "linked",
            linked.to_str().unwrap(),
        ],
    );
    let first = verify(&primary);
    let second = verify(&linked);
    assert_ne!(first.git_dir, second.git_dir);
    assert_eq!(first.common_dir, second.common_dir);
    let nested = primary.join("nested");
    std::fs::create_dir(&nested).unwrap();
    assert!(TEST_QUERIES.replace(Some(Vec::new())).is_none());
    let nested_result = with_observation_deadline(Instant::now() + Duration::from_secs(3), || {
        GitRepository::observe_registered_root_topology(&nested)
    });
    let nested_queries = TEST_QUERIES.replace(None).unwrap();
    if cfg!(windows) {
        assert!(nested_result.unwrap().is_none());
        assert!(nested_queries.is_empty());
    } else {
        assert!(matches!(
            nested_result,
            Err(GitError::InvalidTopology(path)) if path == nested
        ));
        assert_eq!(nested_queries, ["rooted_pair"]);
    }
    let discovered = GitRepository::discover(&nested)
        .unwrap()
        .topology()
        .unwrap();
    assert_eq!(discovered.repository_root, first.repository_root);
    assert_ne!(discovered.repository_root, nested);

    let foreign = base.join("independent repository");
    std::fs::create_dir(&foreign).unwrap();
    run(&foreign, &["init", "--quiet"]);
    let foreign = verify(&foreign);
    assert_ne!(foreign.common_dir, first.common_dir);
    run(&linked, &["checkout", "--quiet", "--detach"]);
    assert!(verify(&linked).branch.is_none());
}
