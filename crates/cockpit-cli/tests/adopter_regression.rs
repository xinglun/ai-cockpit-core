#![cfg(unix)]

#[path = "support/adopter_workflow.rs"]
mod adopter_workflow;

use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    ffi::OsStr,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

fn shim(path: &Path, body: &str) {
    fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

fn acceptance_entry() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-release"));
    command.arg("adopter-acceptance");
    command
}

fn read_json(root: &Path, file: &str) -> Value {
    serde_json::from_slice(&fs::read(root.join(file)).unwrap()).unwrap()
}

fn check_checksums(root: &Path) {
    let checksums = fs::read_to_string(root.join("SHA256SUMS")).unwrap();
    assert!(!checksums.trim().is_empty());
    for line in checksums.lines() {
        let (expected, name) = line.split_once("  ").expect("SHA256SUMS entry");
        assert!(
            Path::new(name)
                .components()
                .all(|part| matches!(part, std::path::Component::Normal(_))),
            "unexpected checksum path: {name}"
        );
        let actual = hex::encode(Sha256::digest(fs::read(root.join(name)).unwrap()));
        assert_eq!(actual, expected, "digest mismatch: {name}");
    }
}

fn adopter_offline_failure_reports_and_cleanup() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let workspace = workspace.path();
    let source = workspace.join("source");
    fs::create_dir(&source).unwrap();
    for args in [
        &["init", "-q"][..],
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "offline source fixture",
        ],
    ] {
        let git = Command::new("git")
            .args(args)
            .current_dir(&source)
            .output()
            .unwrap();
        assert!(git.status.success(), "{git:?}");
    }
    let mut runtime = if let Some(binary) =
        std::env::var_os("AI_COCKPIT_ISOLATION_BIN").filter(|value| !value.is_empty())
    {
        Command::new(binary)
    } else {
        let mut cargo = Command::new(env!("CARGO"));
        cargo.args([
            "run",
            "--locked",
            "--offline",
            "--quiet",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--",
        ]);
        cargo
    };
    let attach = runtime
        .current_dir(&root)
        .args(["attach", "--repo"])
        .arg(&source)
        .output()
        .unwrap();
    assert!(attach.status.success(), "{attach:?}");
    let candidate = workspace.join("candidate");
    fs::create_dir(&candidate).unwrap();
    for name in [
        "ai-cockpit-v0.2.28-aarch64-apple-darwin.tar.gz",
        "SHA256SUMS",
    ] {
        fs::write(candidate.join(name), b"").unwrap();
    }
    fs::write(candidate.join("release-manifest.json"),
        r#"{"version":"0.2.28","tag":"v0.2.28","commit":"0000000000000000000000000000000000000000","artifacts":[]}"#).unwrap();
    let rustup = workspace.join("invalid-rustup-home");
    fs::write(&rustup, "not a rustup directory\n").unwrap();
    let network = workspace.join("offline");
    fs::create_dir(&network).unwrap();
    shim(&network.join("curl"), "exit 97");
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    for (name, tag, target) in [
        ("unsupported", "v0.1.1", "unsupported"),
        ("candidate", "v0.2.28", "aarch64-apple-darwin"),
        ("toolchain", "v0.2.23", "aarch64-apple-darwin"),
        ("download", "v0.2.6", "x86_64-unknown-linux-gnu"),
        ("intel-download", "v0.2.6", "x86_64-apple-darwin"),
    ] {
        let tmp = workspace.join(format!("{name}-tmp"));
        let output = workspace.join(format!("{name}-output"));
        fs::create_dir(&tmp).unwrap();
        fs::create_dir(&output).unwrap();
        let mut paths = vec![network.clone()];
        let mut command = acceptance_entry();
        command
            .args([
                "--repository",
                "fixture/offline-adopter",
                "--tag",
                tag,
                "--target",
                target,
                "--output",
            ])
            .arg(&output)
            .arg("--source-repo")
            .arg(&source)
            .current_dir(&root)
            .env("TMPDIR", &tmp);
        match name {
            "candidate" => {
                command.arg("--candidate-dir").arg(&candidate);
            }
            "toolchain" => {
                command.env("RUSTUP_HOME", &rustup);
            }
            _ => {}
        }
        paths.extend(std::env::split_paths(&inherited));
        let result = command
            .env("PATH", std::env::join_paths(paths).unwrap())
            .output()
            .unwrap();
        if name == "unsupported" {
            assert!(!result.status.success(), "{name}: {result:?}");
            continue;
        }
        assert_eq!(result.status.code(), Some(1), "{name}: {result:?}");
        let state = "passed";
        assert!(
            output.join("acceptance.json").is_file(),
            "{name}: {result:?}"
        );
        let acceptance = read_json(&output, "acceptance.json");
        assert_eq!(acceptance["adopterAcceptance"], "failed", "{name}");
        assert_eq!(acceptance["cleanupState"], state, "{name}");
        match name {
            "candidate" => assert_eq!(acceptance["stagedCandidate"], true),
            "download" | "intel-download" => assert!(acceptance["cleanupError"].is_null()),
            _ => {}
        }
        if matches!(name, "candidate" | "download" | "intel-download") {
            assert_eq!(acceptance["releasePublished"], false, "{name}");
        }
        if name != "candidate" {
            let cleanup = read_json(&output, "cleanup.json");
            assert_eq!(cleanup["state"], state, "{name}");
            assert_eq!(cleanup["removed"], true, "{name}");
            assert_eq!(cleanup["validated"], true, "{name}");
        }
        let run_roots: Vec<PathBuf> = fs::read_dir(&tmp)
            .unwrap()
            .map(|entry| entry.unwrap())
            .filter(|entry| {
                entry.file_type().unwrap().is_dir()
                    && entry.file_name().as_encoded_bytes().starts_with(
                        OsStr::new("ai-cockpit-adopter-acceptance.").as_encoded_bytes(),
                    )
            })
            .map(|entry| entry.path())
            .collect();
        assert!(run_roots.is_empty(), "{name}: {run_roots:?}");
        check_checksums(&output);
    }
}

fn adopter_source_contract_and_order() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let install = fs::read_to_string(
        root.join("crates/cockpit-cli/src/bin/cockpit-release/adopter_runtime_command/install.rs"),
    )
    .unwrap();
    let dispatch = fs::read_to_string(
        root.join("crates/cockpit-cli/src/bin/cockpit-release/adopter_runtime_command.rs"),
    )
    .unwrap();
    let workflow = fs::read_to_string(root.join(".github/workflows/release.yml")).unwrap();
    adopter_workflow::assert_release_source_routes(&workflow);
    let summary = fs::read_to_string(
        root.join("crates/cockpit-cli/src/bin/cockpit-release/adopter_result_summary.rs"),
    )
    .unwrap();
    let outcome = summary
        .split_once("adopter_acceptance: if inputs.exit_code == 0")
        .unwrap()
        .1;
    assert!(outcome.split_once("},").unwrap().0.contains(r#""failed""#));
    assert!(install.contains("first-adopter-smoke"));
    assert!(install.contains("nodesReused"));
    for token in [
        r#"&["profile", "confirm"]"#,
        r#""--program""#,
        r#""cargo""#,
        r#""--args""#,
        r#""test,--locked,--package,adopter""#,
    ] {
        assert!(
            dispatch.contains(token),
            "missing fixed profile argument {token}"
        );
    }
    assert!(install.contains(r#"&["work-item", "finalize-plan"]"#));
    let require_order = |text: &str, sequence: &[&str]| {
        let offsets: Vec<_> = sequence
            .iter()
            .map(|token| {
                text.find(token)
                    .unwrap_or_else(|| panic!("missing ordered adopter source token {token}"))
            })
            .collect();
        assert!(
            offsets.windows(2).all(|pair| pair[0] < pair[1]),
            "invalid adopter order: {sequence:?}"
        );
    };
    require_order(
        &install,
        &[
            "self.plan_finalization()?",
            "lifecycle-preflight.json",
            "lifecycle-checkpoint.json",
            "lifecycle-verify.json",
            "lifecycle-finish.json",
            "lifecycle-archive.json",
        ],
    );
    require_order(
        &install,
        &[
            r#"let repository_id = match smoke"#,
            r#"context.commit_all("attach adopter governance state")?"#,
            "context.verify_reuse(&runtime)?",
        ],
    );
    require_order(
        &install,
        &[
            r#"capture(Step::Attach, "attach.json")"#,
            r#"File::create(root.join("adopter/AGENTS.md"))"#,
            r#"capture(Step::ProfileConfirm, "profile-confirm.json")"#,
            r#""first-adopter-smoke.json""#,
        ],
    );
    let native = fs::read_to_string(
        root.join("crates/cockpit-cli/src/bin/cockpit-release/adopter_install_acceptance.rs"),
    )
    .unwrap();
    require_order(
        &native,
        &[
            "assets::prepare",
            ".refresh()",
            "ReleasePhase::Prepare,",
            "source-verification.json",
            "ReleasePhase::SourceVerificationBuild,",
            "ReleasePhase::Publish,",
            "state.should_run(acceptance)",
            "adopter_scaffold::scaffold",
            "install::prepare_archive",
            "install::complete_archive",
            "adopter_source_integrity::run_install",
            "repository.json",
        ],
    );
    assert!(
        native.find("repository.json").unwrap() < native.rfind("state.record(acceptance,").unwrap()
    );
    let entry = fs::read_to_string(
        root.join("crates/cockpit-cli/src/bin/cockpit-release/adopter_install_entry.rs"),
    )
    .unwrap();
    let finalizer = fs::read_to_string(
        root.join("crates/cockpit-cli/src/bin/cockpit-release/adopter_install_entry/finish.rs"),
    )
    .unwrap();
    require_order(
        &entry,
        &[
            "resume_identity_missing",
            "resume_receipt_missing",
            "finish::recover_prior",
            "create_run_root(&self.temporary_parent",
            "install::run_observed",
        ],
    );
    require_order(
        &finalizer,
        &[
            "summary::write_report",
            "staged_acceptance_checksums::run",
            "remove_current(state)",
            "evidence::record",
        ],
    );
    adopter_workflow::assert_public_helper_probe(
        &workflow,
        &[r#"["adopter-acceptance", "--help"]"#],
    );
}

fn scanner(root: &Path) -> PathBuf {
    if let Some(path) = std::env::var_os("AI_COCKPIT_ISOLATION_BIN").filter(|path| !path.is_empty())
    {
        return path.into();
    }
    let output = Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--offline",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--message-format=json-render-diagnostics",
        ])
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "could not build fixture scanner: {output:?}"
    );
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|message| {
            if message["reason"] == "compiler-artifact" && message["target"]["name"] == "ai-cockpit"
            {
                message["executable"].as_str().map(PathBuf::from)
            } else {
                None
            }
        })
        .expect("Cargo did not identify the built fixture scanner")
}

fn public_target(explicit: Option<String>, os: &str, arch: &str) -> Result<String, &'static str> {
    if let Some(target) = explicit.filter(|value| !value.is_empty()) {
        return Ok(target);
    }
    match (os, arch) {
        ("macos", "aarch64") => Ok("aarch64-apple-darwin".into()),
        ("linux", "x86_64") => Ok("x86_64-unknown-linux-gnu".into()),
        ("macos", "x86_64") => Ok("x86_64-apple-darwin".into()),
        _ => Err("set AI_COCKPIT_ACCEPTANCE_TARGET for this host"),
    }
}

fn check_public_reports(root: &Path, expected_tag: &str) {
    let acceptance = read_json(root, "acceptance.json");
    assert_eq!(acceptance["adopterAcceptance"], "passed");
    assert_eq!(acceptance["releasePublished"], true);
    assert!(
        acceptance["steps"]
            .as_array()
            .unwrap()
            .iter()
            .all(|step| step["state"] == "passed")
    );
    let runtime = read_json(root, "runtime.json");
    assert_eq!(runtime["version"], expected_tag);
    assert_eq!(runtime["releasePublished"], true);
    assert!(
        runtime["binaryDigest"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    let contract = read_json(root, "work-items/first-adopter-smoke.contract.json");
    assert_eq!(contract["state"], "not_ready");
    assert_eq!(contract["intent"], "");
    assert_eq!(contract["scope"], serde_json::json!([]));
    assert_eq!(contract["authority"], "unknown");
    check_checksums(root);
}

fn public_acceptance(repo: &Path) {
    let repository = std::env::var("AI_COCKPIT_ACCEPTANCE_REPOSITORY")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .expect("set AI_COCKPIT_ACCEPTANCE_REPOSITORY for opt-in public acceptance");
    let tag = std::env::var("AI_COCKPIT_ACCEPTANCE_TAG")
        .ok()
        .filter(|value| !value.trim().is_empty())
        .expect("set AI_COCKPIT_ACCEPTANCE_TAG for opt-in public acceptance");
    let target = public_target(
        std::env::var("AI_COCKPIT_ACCEPTANCE_TARGET").ok(),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
    .unwrap_or_else(|error| panic!("{error}"));
    let fixture = tempfile::tempdir().unwrap();
    let output = fixture.path().join("public-output");
    let tmp = fixture.path().join("public-tmp");
    fs::create_dir(&output).unwrap();
    fs::create_dir(&tmp).unwrap();
    let status = acceptance_entry()
        .args([
            "--repository",
            &repository,
            "--tag",
            &tag,
            "--target",
            &target,
            "--output",
        ])
        .arg(&output)
        .arg("--source-repo")
        .arg(repo)
        .current_dir(repo)
        .env("TMPDIR", &tmp)
        .status()
        .unwrap();
    assert!(
        status.success(),
        "public adopter acceptance failed: {status}"
    );
    check_public_reports(&output, &tag);
    assert!(
        !fs::read_dir(tmp).unwrap().any(|entry| {
            let entry = entry.unwrap();
            entry.file_type().unwrap().is_dir()
                && entry
                    .file_name()
                    .as_encoded_bytes()
                    .starts_with(b"ai-cockpit-adopter-acceptance.")
        }),
        "public acceptance left a run root behind"
    );
}

#[test]
fn registered_adopter_regression() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let scanner = scanner(&root);
    let legacy_available = std::env::var_os("AI_COCKPIT_ISOLATION_LEGACY_HELPER").is_some();
    for legacy_comparison in [false].into_iter().chain(legacy_available.then_some(true)) {
        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-release"));
        command
            .args(["isolation-manifest-regression", "--repo"])
            .arg(&root);
        if legacy_comparison {
            command.arg("--legacy-comparison");
        }
        let status = command
            .current_dir(&root)
            .env("AI_COCKPIT_ISOLATION_BIN", &scanner)
            .status()
            .unwrap();
        assert!(
            status.success(),
            "isolation manifest regression failed (legacy={legacy_comparison}): {status}"
        );
    }
    adopter_source_contract_and_order();
    adopter_offline_failure_reports_and_cleanup();
    if std::env::var("AI_COCKPIT_RUN_PUBLIC_ACCEPTANCE").as_deref() == Ok("1") {
        public_acceptance(&root);
    }
    let cleanup = Command::new(env!("CARGO"))
        .args([
            "test",
            "--locked",
            "--offline",
            "-p",
            "cockpit-cli",
            "--bin",
            "cockpit-release",
            "install_cleanup_tests::",
        ])
        .current_dir(&root)
        .status()
        .unwrap();
    assert!(
        cleanup.success(),
        "install cleanup regression failed: {cleanup}"
    );
    let status = Command::new(env!("CARGO"))
        .args([
            "test",
            "--locked",
            "--offline",
            "-p",
            "cockpit-cli",
            "--test",
            "acceptance_recovery",
            "--",
            "--test-threads=1",
        ])
        .current_dir(&root)
        .status()
        .unwrap();
    assert!(
        status.success(),
        "acceptance recovery regression failed: {status}"
    );
}

#[test]
fn public_target_defaults_match_the_existing_opt_in() {
    assert_eq!(
        public_target(None, "macos", "aarch64"),
        Ok("aarch64-apple-darwin".into())
    );
    assert_eq!(
        public_target(None, "linux", "x86_64"),
        Ok("x86_64-unknown-linux-gnu".into())
    );
    assert_eq!(
        public_target(None, "macos", "x86_64"),
        Ok("x86_64-apple-darwin".into())
    );
    assert!(public_target(None, "linux", "aarch64").is_err());
    assert_eq!(
        public_target(Some("aarch64-unknown-linux-gnu".into()), "linux", "aarch64"),
        Ok("aarch64-unknown-linux-gnu".into())
    );
}
