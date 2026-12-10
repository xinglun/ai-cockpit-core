#![cfg(windows)]

#[test]
#[ignore = "requires a dedicated UNC checkout, separate local checkout and staged Release fixture"]
fn windows_unc_original_remains_unchanged_during_isolated_install_acceptance() {
    use std::path::{Component, PathBuf, Prefix};

    let input = |name: &str| std::env::var_os(name).unwrap_or_else(|| panic!("missing {name}"));
    let original = PathBuf::from(input("COCKPIT_TEST_UNC_SOURCE"));
    let local_source = PathBuf::from(input("COCKPIT_TEST_UNC_LOCAL_SOURCE"))
        .canonicalize()
        .expect("independent local fixture checkout");
    assert!(
        matches!(local_source.components().next(), Some(Component::Prefix(prefix))
        if matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
    );
    assert_eq!(
        cockpit_repository::read_install_source_project_digest(&original).unwrap(),
        cockpit_repository::read_install_source_project_digest(&local_source).unwrap()
    );
    let before =
        cockpit_repository::observe_unc_checkout(&original).expect("read original UNC checkout");
    let local = tempfile::tempdir().expect("independent local output directory");
    let expected = std::process::Command::new("git")
        .args(["--no-optional-locks", "status", "--porcelain=v1"])
        .current_dir(&local_source)
        .output()
        .expect("observe expected Git status on the local fixture");
    assert!(expected.status.success(), "{expected:?}");
    let expected_status = std::str::from_utf8(&expected.stdout)
        .unwrap()
        .trim_end_matches(['\r', '\n']);
    for automatic in [true, false] {
        let output = local
            .path()
            .join(if automatic { "automatic" } else { "explicit" });
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_cockpit-release"));
        command
            .args(["adopter-acceptance", "--repository"])
            .arg(input("COCKPIT_TEST_UNC_RELEASE_REPOSITORY"))
            .arg("--tag")
            .arg(input("COCKPIT_TEST_UNC_RELEASE_TAG"))
            .args(["--target", "x86_64-pc-windows-msvc", "--candidate-dir"])
            .arg(input("COCKPIT_TEST_UNC_CANDIDATE"))
            .arg("--source-repo");
        if automatic {
            command.arg(&original);
        } else {
            command
                .arg(&local_source)
                .arg("--unc-source-repo")
                .arg(&original);
        }
        let result = command
            .arg("--output")
            .arg(&output)
            .output()
            .expect("run the native acceptance against the separate local checkout");
        assert_eq!(
            cockpit_repository::observe_unc_checkout(&original)
                .expect("reread original UNC checkout"),
            before
        );
        assert!(result.status.success(), "{result:?}");
        let isolation: serde_json::Value =
            serde_json::from_slice(&std::fs::read(output.join("isolation.json")).unwrap()).unwrap();
        assert_eq!(isolation["sourceUnchanged"], true);
        assert_eq!(isolation["repositoryIsolation"], true);
        let source: serde_json::Value = serde_json::from_slice(
            &std::fs::read(output.join("source-verification.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(source["source"]["status"], expected_status);
        let original_report = &isolation["originalUncSource"];
        assert_eq!(original_report["sourceUnchanged"], true);
        assert_eq!(
            original_report["beforeDigest"],
            before.tree_digest.to_string()
        );
        assert_eq!(
            original_report["afterDigest"],
            before.tree_digest.to_string()
        );
        assert_eq!(
            original_report["worktreeContentDigest"],
            before.worktree_content_digest.to_string()
        );
        assert_eq!(original_report["sourceRevision"], before.revision);
        let install_source =
            PathBuf::from(original_report["installSourceRepository"].as_str().unwrap());
        if automatic {
            assert!(
                !install_source.exists(),
                "private source checkout was not cleaned up"
            );
        } else {
            assert_eq!(install_source.canonicalize().unwrap(), local_source);
        }
    }
}
