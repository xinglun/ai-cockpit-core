#![cfg(unix)]

use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

fn setup() -> tempfile::TempDir {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    fs::create_dir(root.join("bin")).unwrap();
    let source = root.join("transport.rs");
    fs::write(&source, include_str!("fixtures/public_rerun_transport.rs")).unwrap();
    let output = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--edition=2024", "-Dwarnings"])
        .arg(source)
        .arg("-o")
        .arg(root.join("bin/gh"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    fs::create_dir(root.join("tools")).unwrap();
    fs::copy(root.join("bin/gh"), root.join("tools/cockpit-release")).unwrap();
    let digest = Sha256::digest(fs::read(root.join("tools/cockpit-release")).unwrap());
    fs::write(
        root.join("tools/cockpit-release.sha256"),
        format!("{digest:x}  cockpit-release\n"),
    )
    .unwrap();
    fixture
}

fn driver(root: &Path, operation: &str) -> Command {
    let executable = if operation == "public-install" {
        env!("CARGO_BIN_EXE_cockpit-ci-verify-release-helper")
    } else {
        env!("CARGO_BIN_EXE_cockpit-ci-release-close")
    };
    let mut cmd = Command::new(executable);
    cmd.current_dir(root)
        .arg(operation)
        .env("PATH", root.join("bin"))
        .env("FIXTURE_ROOT", root)
        .env("RUNNER_TEMP", root)
        .env("GITHUB_REPOSITORY", "fixture/local")
        .env("GITHUB_RUN_ID", "31")
        .env("GITHUB_RUN_ATTEMPT", "3")
        .env("RELEASE_PLAN_MODE", "source_only_release")
        .env("INPUT_FROM_TAG", "")
        .env("RELEASE_TAG", "v2.0.0");
    cmd
}

fn install_args(root: &Path) -> Vec<String> {
    let output = driver(root, "public-install")
        .env("GITHUB_WORKSPACE", root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn same_tag_first_release_rerun_uses_earliest_handoff_when_no_later_handoff_exists() {
    let fixture = setup();
    let root = fixture.path();
    let original = "ai-cockpit-publish-handoff-31-1";
    fs::write(root.join("inventory.json"), json!([
        {"artifacts":[{"name":"ai-cockpit-publish-handoff-31-3","expired":false}]},
        {"artifacts":[{"name":original,"expired":false},{"name":"ai-cockpit-publish-handoff-32-2","expired":false}]}
    ]).to_string()).unwrap();
    let artifact = root.join("provider").join(original);
    fs::create_dir_all(&artifact).unwrap();
    fs::write(
        artifact.join("homebrew-handoff.json"),
        b"original exact handoff",
    )
    .unwrap();
    let result = driver(root, "restore-public-handoff").output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert_eq!(
        fs::read(root.join("handoff/homebrew-handoff.json")).unwrap(),
        b"original exact handoff"
    );
}

#[test]
fn missing_first_release_install_receipt_allows_fresh_read_only_acceptance() {
    let fixture = setup();
    let root = fixture.path();
    fs::write(root.join("inventory.json"), br#"[{"artifacts":[]}]"#).unwrap();
    let result = driver(root, "restore-public-install").output().unwrap();
    assert!(result.status.success(), "{result:?}");
    assert!(!root.join("release-adopter-acceptance").exists());
    let args = install_args(root);
    assert!(args.windows(2).any(|pair| pair == ["--tag", "v2.0.0"]));
    assert!(
        args.windows(2)
            .any(|pair| pair == ["--repository", "fixture/local"])
    );
    assert!(args.iter().any(|arg| arg == "--publish-handoff"));
    assert!(!args.iter().any(|arg| arg == "--resume"));

    for (name, value) in [
        ("RELEASE_PLAN_MODE", Some("normal_release")),
        ("RELEASE_PLAN_MODE", None),
        ("INPUT_FROM_TAG", Some("v1.9.0")),
        ("INPUT_FROM_TAG", None),
    ] {
        let mut command = driver(root, "public-install");
        command.env("GITHUB_WORKSPACE", root);
        if let Some(value) = value {
            command.env(name, value);
        } else {
            command.env_remove(name);
        }
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(
            String::from_utf8(output.stdout)
                .unwrap()
                .lines()
                .any(|arg| arg == "--resume")
        );
    }

    let unknown = driver(root, "restore-public-install")
        .env("RELEASE_PLAN_MODE", "normal_release")
        .output()
        .unwrap();
    assert!(!unknown.status.success(), "{unknown:?}");
    fs::write(root.join("inventory.json"), b"[]").unwrap();
    let malformed = driver(root, "restore-public-install").output().unwrap();
    assert!(!malformed.status.success(), "{malformed:?}");
}

#[test]
fn existing_partial_install_identity_cannot_be_discarded_and_complete_identity_can_resume() {
    let fixture = setup();
    let root = fixture.path();
    let prior = "release-adopter-acceptance-v2.0.0-31-2";
    fs::write(
        root.join("inventory.json"),
        json!([
            {"artifacts":[{"name":prior,"expired":false}]}
        ])
        .to_string(),
    )
    .unwrap();
    let artifact = root.join("provider").join(prior);
    fs::create_dir_all(&artifact).unwrap();
    fs::write(
        artifact.join("phase-identity.json"),
        b"exact phase identity",
    )
    .unwrap();
    let partial = driver(root, "restore-public-install").output().unwrap();
    assert!(!partial.status.success(), "{partial:?}");
    assert!(String::from_utf8_lossy(&partial.stderr).contains("incomplete phase identity"));
    assert!(!root.join("release-adopter-acceptance").exists());
    assert!(artifact.join("phase-identity.json").exists());

    fs::write(
        artifact.join("phase-receipts.json"),
        b"bound phase receipts",
    )
    .unwrap();
    let restored = driver(root, "restore-public-install").output().unwrap();
    assert!(restored.status.success(), "{restored:?}");
    assert_eq!(
        fs::read(root.join("release-adopter-acceptance/phase-receipts.json")).unwrap(),
        b"bound phase receipts"
    );
    assert!(install_args(root).iter().any(|arg| arg == "--resume"));
}

#[test]
fn release_workflow_first_source_rerun_orders_staged_install_and_refreshes_public_evidence() {
    let workflow = include_str!("../../../../.github/workflows/release.yml");
    let job = |name: &str| {
        let body = workflow.split_once(&format!("\n  {name}:\n")).unwrap().1;
        body.split_inclusive('\n')
            .scan(false, |done, line| {
                if *done || (line.starts_with("  ") && !line.starts_with("   ")) {
                    *done = true;
                    None
                } else {
                    Some(line)
                }
            })
            .collect::<String>()
    };
    assert!(job("publish").contains("staged_adopter_acceptance"));
    assert!(job("publish").contains("smoke_homebrew, smoke_linux, smoke_windows"));
    let public = job("adopter_acceptance");
    assert!(public.contains("needs.publish_handoff.result == 'success'"));
    assert!(public.contains("actions: read"));
    assert!(public.contains("plan_mode == 'independent_public_acceptance'"));
    assert!(public.contains("run-public-pair"));
    assert!(public.contains("steps.public_pair.outputs.install"));
    assert!(public.contains("steps.public_pair.outputs.upgrade"));
    assert!(public.contains("upload_public_install"));
    assert!(public.contains("upload_public_upgrade"));
    assert!(public.contains("INPUT_FROM_TAG:"));
    assert!(public.contains("RELEASE_PLAN_MODE:"));
    let version = job("post_release_version_consistency");
    assert!(
        version
            .contains("plan_mode == 'source_only_release' && github.event.inputs.from_tag == ''")
    );
    assert!(version.contains("verify-version'"));
}
