#![cfg(unix)]

use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn candidate_verifier_launches_only_a_checked_helper_and_preserves_its_result() {
    let sandbox = tempfile::tempdir().unwrap();
    let root = sandbox.path();
    let tools = root.join("tools");
    fs::create_dir(&tools).unwrap();
    let source = root.join("fixture.rs");
    let helper = tools.join("cockpit-release");
    fs::write(
        &source,
        r#"fn main() {
            let args = std::env::args().skip(1).collect::<Vec<_>>();
            match args.first().map(String::as_str) {
                Some("validate") => assert_eq!(args, ["validate", "--manifest", "dist/release-manifest.json", "--dist", "dist", "--inspect-archives"]),
                Some("ci-aggregate") => {
                    assert_eq!(args, ["ci-aggregate", "--dist", "dist"]);
                    assert_eq!(std::env::var("PLAN_MODE").as_deref(), Ok("source_only_preview"));
                    assert_eq!(std::env::var("VERIFIED_RELEASE_SOURCE_REVISION").as_deref(), Ok("synthetic-source"));
                }
                _ => panic!("unexpected operation"),
            }
            std::fs::OpenOptions::new().create_new(true).write(true).open("verified").unwrap();
            std::process::exit(21);
        }"#,
    )
    .unwrap();
    assert!(
        Command::new("rustc")
            .arg(&source)
            .arg("-o")
            .arg(&helper)
            .status()
            .unwrap()
            .success()
    );
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o644)).unwrap();
    let sidecar = tools.join("cockpit-release.sha256");
    let workflow = "a".repeat(40);
    let invoke = |actual: &str, operation: &str| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-ci-verify-release-helper"))
            .env("GITHUB_WORKSPACE", root)
            .env("GITHUB_WORKFLOW_SHA", &workflow)
            .env("RELEASE_VERIFY_WORKFLOW_CHECKOUT", actual)
            .env("PLAN_MODE", "source_only_preview")
            .env("VERIFIED_RELEASE_SOURCE_REVISION", "synthetic-source")
            .arg(operation)
            .output()
            .unwrap()
    };
    fs::write(&sidecar, format!("{}  cockpit-release\n", "0".repeat(64))).unwrap();
    let rejected = invoke(&workflow, "validate-release-candidate");
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("digest does not match"),
        "{rejected:?}"
    );
    assert!(!root.join("verified").exists());
    assert_eq!(
        fs::metadata(&helper).unwrap().permissions().mode() & 0o777,
        0o644
    );

    let digest = hex::encode(Sha256::digest(fs::read(&helper).unwrap()));
    fs::write(&sidecar, format!("{digest}  cockpit-release\n")).unwrap();
    let wrong_workflow = invoke(&"b".repeat(40), "validate-release-candidate");
    assert_eq!(wrong_workflow.status.code(), Some(1), "{wrong_workflow:?}");
    assert!(String::from_utf8_lossy(&wrong_workflow.stderr).contains("checkout does not match"));
    assert!(!root.join("verified").exists());
    let actual = invoke(&workflow, "validate-release-candidate");
    assert_eq!(actual.status.code(), Some(21), "{actual:?}");
    assert!(root.join("verified").is_file());
    fs::remove_file(root.join("verified")).unwrap();
    fs::remove_file(&sidecar).unwrap();
    let missing = invoke(&workflow, "aggregate-release-candidate");
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert!(!root.join("verified").exists());
    fs::write(&sidecar, format!("{digest}  cockpit-release\n")).unwrap();
    let aggregated = invoke(&workflow, "aggregate-release-candidate");
    assert_eq!(aggregated.status.code(), Some(21), "{aggregated:?}");
    assert!(root.join("verified").is_file());
}

#[test]
fn staged_driver_checks_digest_before_every_operation_and_preserves_argv_status() {
    let work = tempfile::tempdir().unwrap();
    let root = work.path().canonicalize().unwrap();
    let tools = root.join("tools");
    let scratch = root.join("runner temp");
    fs::create_dir(&tools).unwrap();
    fs::create_dir(&scratch).unwrap();
    let helper = tools.join("cockpit-release");
    let source = root.join("fixture.rs");
    fs::write(
        &source,
        r#"fn main() {
        assert_eq!(std::env::var("CANDIDATE_DIR").as_deref(), Ok("synthetic candidate"));
        for arg in std::env::args().skip(1) { println!("{arg}"); }
        std::process::exit(29);
    }"#,
    )
    .unwrap();
    assert!(
        Command::new("rustc")
            .arg(source)
            .arg("-o")
            .arg(&helper)
            .status()
            .unwrap()
            .success()
    );
    fs::set_permissions(&helper, fs::Permissions::from_mode(0o644)).unwrap();
    let invoke = |stage: &str, action: &str, actual: &str| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-ci-verify-release-helper"))
            .env("GITHUB_WORKSPACE", &root)
            .env("GITHUB_WORKFLOW_SHA", "a".repeat(40))
            .env("RELEASE_VERIFY_WORKFLOW_CHECKOUT", actual)
            .env("CANDIDATE_DIR", "synthetic candidate")
            .env("RUNNER_TEMP", &scratch)
            .args(["dispatch-staged", stage, action])
            .output()
            .unwrap()
    };
    let sidecar = tools.join("cockpit-release.sha256");
    fs::write(&sidecar, format!("{}  cockpit-release\n", "0".repeat(64))).unwrap();
    let rejected = invoke("install", "restore", &"a".repeat(40));
    assert_eq!(rejected.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("digest does not match"),
        "{rejected:?}"
    );
    assert_eq!(
        fs::metadata(&helper).unwrap().permissions().mode() & 0o777,
        0o644
    );

    let digest = hex::encode(Sha256::digest(fs::read(&helper).unwrap()));
    fs::write(&sidecar, format!("{digest}  cockpit-release\n")).unwrap();
    let invalid_stage = invoke("install", "record-not-applicable", &"a".repeat(40));
    assert_eq!(invalid_stage.status.code(), Some(1));
    assert!(invalid_stage.stdout.is_empty());

    for (stage, dir, contract, verbs) in [
        (
            "install",
            "staged-adopter-acceptance",
            "staged_adopter_acceptance",
            &["restore", "run", "seal"][..],
        ),
        (
            "upgrade",
            "staged-adopter-upgrade",
            "staged_adopter_upgrade_acceptance",
            &[
                "resolve-pair",
                "restore",
                "run",
                "record-not-applicable",
                "seal",
            ][..],
        ),
    ] {
        for verb in verbs {
            let result = invoke(stage, verb, &"a".repeat(40));
            assert_eq!(result.status.code(), Some(29), "{result:?}");
            let output = String::from_utf8(result.stdout).unwrap();
            let mut expected = vec!["--stage", contract];
            let repo = root.join("release-source");
            let out = scratch.join(dir);
            if *verb == "run" {
                expected.insert(0, "run-staged-acceptance");
                expected.extend(["--source-repo", repo.to_str().unwrap()]);
            } else {
                expected.splice(..0, ["staged-attempt-artifact", verb]);
            }
            expected.extend(["--output", out.to_str().unwrap()]);
            assert_eq!(output.lines().collect::<Vec<_>>(), expected);
        }
    }
}

#[test]
fn staged_pair_retains_both_roles_and_propagates_failure_or_typed_first_release() {
    let work = tempfile::tempdir().unwrap();
    let root = work.path().canonicalize().unwrap();
    let tools = root.join("tools");
    fs::create_dir(&tools).unwrap();
    let helper = tools.join("cockpit-release");
    let source = root.join("staged_pair_fixture.rs");
    fs::write(
        &source,
        r#"fn main() {
            let args = std::env::args().collect::<Vec<_>>();
            let option = |flag: &str| args.windows(2).find(|pair| pair[0] == flag).unwrap()[1].clone();
            let stage = option("--stage");
            let output = std::path::PathBuf::from(option("--output"));
            let resume = std::env::var("RESUME_ACCEPTANCE").unwrap();
            let from = std::env::var("FROM_TAG").unwrap_or_default();
            let github = std::path::PathBuf::from(std::env::var_os("GITHUB_OUTPUT").unwrap());
            let temp = std::path::PathBuf::from(std::env::var_os("TMPDIR").unwrap());
            assert_eq!(github, temp.join("github-output"));
            assert!(github.is_file());
            assert_ne!(github, output);
            std::fs::write(output, format!("{stage}|{resume}|{from}|{}", args[1..3].join(":"))).unwrap();
            if stage == "staged_adopter_acceptance" && std::env::var_os("FIXTURE_INSTALL_RED").is_some() {
                std::process::exit(29);
            }
        }"#,
    )
    .unwrap();
    assert!(
        Command::new("rustc")
            .arg(source)
            .arg("-o")
            .arg(&helper)
            .status()
            .unwrap()
            .success()
    );
    let digest = hex::encode(Sha256::digest(fs::read(&helper).unwrap()));
    fs::write(
        tools.join("cockpit-release.sha256"),
        format!("{digest}  cockpit-release\n"),
    )
    .unwrap();
    for (name, predecessor, install_red) in
        [("failure", "v1.9.0", true), ("first-release", "", false)]
    {
        let scratch = root.join(name);
        fs::create_dir(&scratch).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-ci-verify-release-helper"));
        command
            .arg("run-staged-pair")
            .env("GITHUB_WORKSPACE", &root)
            .env("RUNNER_TEMP", &scratch)
            .env("GITHUB_WORKFLOW_SHA", "a".repeat(40))
            .env("RELEASE_VERIFY_WORKFLOW_CHECKOUT", "a".repeat(40))
            .env("FROM_TAG", predecessor)
            .env("TO_TAG", "v2.0.0")
            .env("INSTALL_RESUME_ACCEPTANCE", "install-proof")
            .env("UPGRADE_RESUME_ACCEPTANCE", "upgrade-proof");
        if install_red {
            command.env("FIXTURE_INSTALL_RED", "1");
        } else {
            command.env_remove("FIXTURE_INSTALL_RED");
        }
        let result = command.output().unwrap();
        assert_eq!(
            result.status.code(),
            Some(i32::from(install_red)),
            "{result:?}"
        );
        let install = fs::read_to_string(scratch.join("staged-adopter-acceptance")).unwrap();
        assert_eq!(
            install,
            "staged_adopter_acceptance|install-proof||run-staged-acceptance:--stage"
        );
        let upgrade = fs::read_to_string(scratch.join("staged-adopter-upgrade")).unwrap();
        let action = if predecessor.is_empty() {
            "staged-attempt-artifact:record-not-applicable"
        } else {
            "run-staged-acceptance:--stage"
        };
        assert_eq!(
            upgrade,
            format!("staged_adopter_upgrade_acceptance|upgrade-proof|{predecessor}|{action}")
        );
    }
}
