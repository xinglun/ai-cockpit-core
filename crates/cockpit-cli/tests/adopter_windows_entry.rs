#![cfg(all(windows, target_arch = "x86_64"))]

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use serde_json::{Value, json};

fn upgrade_entry(root: &Path, source: &Path, output: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-release"));
    command
        .args([
            "adopter-upgrade-acceptance",
            "--repository",
            "fixture/adopter",
            "--from-tag",
            "v0.2.5",
            "--to-tag",
            "v0.2.90",
            "--target",
            "x86_64-pc-windows-msvc",
            "--source-repo",
        ])
        .arg(source)
        .arg("--output")
        .arg(output)
        .env("TMPDIR", root)
        .env_remove("COCKPIT_RELEASE_BIN")
        .env_remove("ACCEPTANCE_ATTEMPT");
    command
}

fn report(output: &Path, name: &str) -> Value {
    serde_json::from_slice(&fs::read(output.join(name)).unwrap()).unwrap()
}

fn seed_phase_files(output: &Path) {
    for name in ["phase-identity.json", "phase-receipts.json"] {
        fs::write(output.join(name), b"{}\n").unwrap();
    }
}

#[test]
fn direct_windows_upgrade_uses_local_paths_and_seals_a_tagged_receipt() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let output = root.join("upgrade output with spaces");
    let invalid_home = root.join("not a toolchain directory");
    fs::write(&invalid_home, b"fixture").unwrap();
    let result = run(upgrade_entry(root, &source, &output).env("RUSTUP_HOME", &invalid_home));
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let acceptance = report(&output, "acceptance.json");
    let cleanup = report(&output, "cleanup.json");
    assert_eq!(acceptance["adopterAcceptance"], "failed");
    assert!(
        acceptance["failureReason"]
            .as_str()
            .unwrap()
            .contains("RUSTUP_HOME")
    );
    assert_eq!(acceptance["cleanupState"], "passed");
    assert_eq!(cleanup["validated"], true);
    assert_eq!(cleanup["removed"], true);
    assert!(
        cleanup["target"]["deviceInode"]
            .as_str()
            .unwrap()
            .starts_with("win32:")
    );
    assert!(
        cleanup["target"]["basename"]
            .as_str()
            .unwrap()
            .starts_with("ai-cockpit-n-minus-one.")
    );
    assert_eq!(
        Path::new(cleanup["nativeWindowsOutput"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        output.canonicalize().unwrap()
    );
    assert!(!Path::new(cleanup["target"]["path"].as_str().unwrap()).exists());
    assert!(!output.join("from-runtime.json").exists());
    let checksums = fs::read_to_string(output.join("SHA256SUMS")).unwrap();
    for name in ["acceptance.json", "cleanup.json"] {
        let digest = cockpit_release::manifest::sha256_file(&output.join(name)).unwrap();
        assert!(
            checksums
                .lines()
                .any(|line| line == format!("{digest}  {name}")),
            "{name}"
        );
    }
}

#[test]
fn direct_windows_upgrade_rejects_unc_output_before_starting_a_run() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let output = Path::new(r"\\fixture.invalid\share\reports");
    let result = run(&mut upgrade_entry(root, &source, output));
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("requires a local drive path"));
    assert_eq!(fs::read_dir(root).unwrap().count(), 1);
}

#[test]
fn direct_windows_upgrade_distinguishes_compatibility_and_malformed_receipts() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let output = root.join("output");
    fs::create_dir(&output).unwrap();
    for (identity, diagnostic) in [
        (
            "17\t19",
            "resume with the original Git Bash upgrade harness from the version that created this receipt",
        ),
        ("win32:0017:0019", "malformed directory identity"),
        ("17\t19\t21", "malformed directory identity"),
    ] {
        let old = json!({"state":"failed", "target":{"deviceInode":identity}}).to_string();
        fs::write(output.join("cleanup.json"), &old).unwrap();
        let result = run(upgrade_entry(root, &source, &output).arg("--resume"));
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(diagnostic), "{stderr}");
        if identity != "17\t19" {
            assert!(!stderr.contains("resume with"), "{stderr}");
        }
        assert_eq!(
            fs::read_to_string(output.join("cleanup.json")).unwrap(),
            old
        );
        assert!(!output.join("work-items").exists());
        assert!(!output.join("acceptance.json").exists());
    }
}

#[test]
fn direct_windows_upgrade_blocks_foreign_output_and_changed_directory_identity() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let temporary = root.join("temp");
    let previous = temporary.join("ai-cockpit-n-minus-one.previous");
    fs::create_dir_all(&previous).unwrap();
    fs::write(previous.join("retained"), b"fixture").unwrap();
    let [volume, directory] =
        cockpit_repository::read_pinned_directory_identity(&previous).unwrap();
    let foreign = root.join("other output");
    fs::create_dir(&foreign).unwrap();
    for (name, output_bound) in [("foreign", false), ("changed", true)] {
        let output = root.join(name);
        fs::create_dir(&output).unwrap();
        seed_phase_files(&output);
        let origin = if output_bound { &output } else { &foreign };
        let old = json!({
            "state":"failed",
            "nativeWindowsOutput":origin,
            "target":{
                "path":previous,
                "parent":temporary,
                "basename":"ai-cockpit-n-minus-one.previous",
                "deviceInode":format!("win32:{volume:016x}:{:016x}", directory ^ 1)
            }
        })
        .to_string();
        fs::write(output.join("cleanup.json"), &old).unwrap();
        let result = run(upgrade_entry(&temporary, &source, &output).arg("--resume"));
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        if output_bound {
            let failure = report(&output, "phase-failure.json");
            assert_eq!(failure["failureCode"], "cleanup_target_unrecoverable");
            assert_eq!(failure["failureKind"], "cleanup");
            let cleanup = report(&output, "cleanup.json");
            assert_eq!(cleanup["state"], "failed");
            assert_eq!(cleanup["removed"], false);
            assert_eq!(cleanup["validated"], false);
        } else {
            assert!(
                String::from_utf8_lossy(&result.stderr)
                    .contains("outside its original output directory")
            );
            assert_eq!(
                fs::read_to_string(output.join("cleanup.json")).unwrap(),
                old
            );
            assert!(!output.join("work-items").exists());
        }
        assert_eq!(fs::read(previous.join("retained")).unwrap(), b"fixture");
        assert_eq!(fs::read_dir(&temporary).unwrap().count(), 1);
        assert!(!output.join(".resume-cache").exists());
    }
}

#[test]
fn direct_windows_upgrade_rejects_wrong_target_in_legacy_cached_manifest() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let temporary = root.join("temp");
    fs::create_dir(&temporary).unwrap();
    let output = root.join("output");
    let cache = output.join(".resume-cache");
    fs::create_dir_all(&cache).unwrap();
    seed_phase_files(&output);
    fs::write(
        output.join("cleanup.json"),
        br#"{"state":"passed","removed":true,"validated":true,"target":null}"#,
    )
    .unwrap();
    let archive = cache.join("from-ai-cockpit-v0.2.5-x86_64-pc-windows-msvc.zip");
    let manifest = cache.join("from-release-manifest.json");
    let old = br#"{"tag":"v0.2.5","version":"0.2.5","artifacts":[{"target":"aarch64-apple-darwin","archive":{"sha256":"0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}}]}"#;
    fs::write(&archive, b"not extracted").unwrap();
    fs::write(&manifest, old).unwrap();
    fs::write(cache.join("from-SHA256SUMS"), b"not reached\n").unwrap();
    let result = run(upgrade_entry(&temporary, &source, &output).arg("--resume"));
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let acceptance = report(&output, "acceptance.json");
    assert_eq!(
        acceptance["failureReason"],
        "from Release v0.2.5 manifest has no archive for target x86_64-pc-windows-msvc"
    );
    assert_eq!(acceptance["releasePublished"], false);
    let cleanup = report(&output, "cleanup.json");
    assert_eq!(cleanup["state"], "passed");
    assert_eq!(cleanup["removed"], true);
    assert_eq!(cleanup["validated"], true);
    assert!(!output.join("from-runtime.json").exists());
    assert_eq!(fs::read(&manifest).unwrap(), old);
    assert_eq!(fs::read(&archive).unwrap(), b"not extracted");
    assert_eq!(fs::read_dir(&temporary).unwrap().count(), 0);
}

#[test]
fn direct_windows_upgrade_verifies_legacy_checksum_binding_before_pinning() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let temporary = root.join("temp");
    fs::create_dir(&temporary).unwrap();
    let output = root.join("output");
    let cache = output.join(".resume-cache");
    fs::create_dir_all(&cache).unwrap();
    seed_phase_files(&output);
    let archive_name = "ai-cockpit-v0.2.5-x86_64-pc-windows-msvc.zip";
    let archive = cache.join(format!("from-{archive_name}"));
    fs::write(&archive, b"fixture, deliberately not a ZIP archive").unwrap();
    let digest = cockpit_release::manifest::sha256_file(&archive).unwrap();
    let old = json!({
        "tag":"v0.2.5","version":"0.2.5",
        "artifacts":{"windows": {
            "target":"x86_64-pc-windows-msvc","archive":{"sha256":digest.clone()}
        }}
    })
    .to_string();
    fs::write(cache.join("from-release-manifest.json"), &old).unwrap();
    fs::write(
        cache.join("from-SHA256SUMS"),
        format!("{digest}  {archive_name}\n"),
    )
    .unwrap();
    let result = run(upgrade_entry(&temporary, &source, &output).arg("--resume"));
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(
        fs::read_to_string(output.join("from-release-manifest.json")).unwrap(),
        old
    );
    assert_eq!(
        fs::read_to_string(output.join("from-SHA256SUMS.release")).unwrap(),
        format!("{digest}  {archive_name}\n")
    );
    assert!(!output.join("from-runtime.json").exists());
    assert_eq!(report(&output, "cleanup.json")["state"], "passed");
    assert_eq!(fs::read_dir(&temporary).unwrap().count(), 0);
}

fn run(command: &mut Command) -> Output {
    command.output().expect("launch fixture command")
}

fn source(root: &Path) -> PathBuf {
    let source = root.join("source with spaces");
    fs::create_dir_all(source.join(".ai")).unwrap();
    let init = run(Command::new("git")
        .arg("-C")
        .arg(&source)
        .args(["init", "-q"]));
    assert!(init.status.success(), "{init:?}");
    fs::write(
        source.join(".ai/project.json"),
        json!({"repositoryId": format!("sha256:{}", "a".repeat(64))}).to_string(),
    )
    .unwrap();
    source
}

fn entry(root: &Path, source: &Path, output: &Path) -> Command {
    entry_for_target(root, source, output, "x86_64-pc-windows-msvc")
}

fn entry_for_target(root: &Path, source: &Path, output: &Path, target: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-release"));
    command
        .args([
            "adopter-acceptance",
            "--repository",
            "fixture/adopter",
            "--tag",
            "v0.2.90",
            "--target",
            target,
            "--source-repo",
        ])
        .arg(source)
        .arg("--output")
        .arg(output)
        .env("TMPDIR", root)
        .env_remove("COCKPIT_RELEASE_BIN")
        .env_remove("ACCEPTANCE_ATTEMPT");
    command
}

#[test]
fn direct_windows_entry_rejects_an_unsupported_target_before_creating_output() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let output = root.join("output");
    let result = run(&mut entry_for_target(root, &source, &output, "unsupported"));
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("unsupported"));
    assert!(!output.exists());
}

#[test]
fn direct_windows_install_requires_local_output_and_temporary_paths() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let network = Path::new(r"\\fixture.invalid\share\acceptance");
    let local_report = root.join("local-report");
    for (output, temporary, diagnostic) in [
        (network, root, "install acceptance output directory"),
        (
            local_report.as_path(),
            network,
            "install acceptance temporary directory",
        ),
    ] {
        let result = run(entry(root, &source, output).env("TMPDIR", temporary));
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains(diagnostic), "{stderr}");
        assert!(stderr.contains("requires a local drive path"), "{stderr}");
        assert!(!local_report.exists());
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    }
}

#[test]
fn direct_windows_entry_preserves_legacy_resume_evidence() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let output = root.join("output with spaces");
    fs::create_dir(&output).unwrap();
    for state in ["failed", "passed"] {
        let old = format!(
            r#"{{"state":"{state}","target":{{"path":"/c/fixture/ai-cockpit-adopter-acceptance.old","parent":"/c/fixture","basename":"ai-cockpit-adopter-acceptance.old","deviceInode":"17\t19"}}}}"#,
        );
        fs::write(output.join("cleanup.json"), &old).unwrap();
        let result = run(entry(root, &source, &output).arg("--resume"));
        assert_eq!(result.status.code(), Some(1), "{result:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains("this version cannot resume it"), "{stderr}");
        assert!(
            stderr.contains("use that version's original Git Bash install harness with the original output directory"),
            "{stderr}"
        );
        assert_eq!(
            fs::read(output.join("cleanup.json")).unwrap(),
            old.as_bytes()
        );
        assert!(!output.join("acceptance.json").exists());
        assert!(!output.join("work-items").exists());
    }
}

#[test]
fn direct_windows_entry_rejects_malformed_identities_without_compatibility_redirect() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let output = root.join("output");
    fs::create_dir(&output).unwrap();
    for identity in ["17 19", "17\t19\n", "17\t19\t21", "win32:0001:0002"] {
        let old = json!({"state": "failed", "target": {"deviceInode": identity}}).to_string();
        fs::write(output.join("cleanup.json"), &old).unwrap();
        let result = run(entry(root, &source, &output).arg("--resume"));
        assert_eq!(result.status.code(), Some(1), "{identity:?}: {result:?}");
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(stderr.contains("malformed directory identity"), "{stderr}");
        assert!(!stderr.contains("resume with"), "{stderr}");
        assert_eq!(
            fs::read_to_string(output.join("cleanup.json")).unwrap(),
            old
        );
        assert!(!output.join("work-items").exists());
        assert!(!output.join("acceptance.json").exists());
    }
}

#[test]
fn direct_windows_entry_seals_native_cleanup_after_toolchain_rejection() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let output = root.join("output");
    let invalid_home = root.join("rustup is not a directory");
    fs::write(&invalid_home, b"fixture").unwrap();
    let result = run(entry(root, &source, &output).env("RUSTUP_HOME", &invalid_home));
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let report: Value =
        serde_json::from_slice(&fs::read(output.join("acceptance.json")).unwrap()).unwrap();
    let cleanup: Value =
        serde_json::from_slice(&fs::read(output.join("cleanup.json")).unwrap()).unwrap();
    assert_eq!(report["adopterAcceptance"], "failed");
    assert!(
        report["failureReason"]
            .as_str()
            .unwrap()
            .contains("RUSTUP_HOME")
    );
    assert_eq!(report["cleanupState"], "passed");
    assert_eq!(cleanup["validated"], true);
    assert_eq!(cleanup["removed"], true);
    let identity = cleanup["target"]["deviceInode"].as_str().unwrap();
    assert!(identity.starts_with("win32:"), "{identity}");
    assert_eq!(
        Path::new(cleanup["nativeWindowsOutput"].as_str().unwrap())
            .canonicalize()
            .unwrap(),
        output.canonicalize().unwrap(),
    );
    assert!(!Path::new(cleanup["target"]["path"].as_str().unwrap()).exists());
    let checksums = fs::read_to_string(output.join("SHA256SUMS")).unwrap();
    for name in ["acceptance.json", "cleanup.json"] {
        let digest = cockpit_release::manifest::sha256_file(&output.join(name)).unwrap();
        assert!(
            checksums
                .lines()
                .any(|line| line == format!("{digest}  {name}")),
            "missing or stale checksum for {name}"
        );
    }
    assert!(!output.join("runtime.json").exists());
    assert!(!fs::read_dir(root).unwrap().any(|entry| {
        entry
            .unwrap()
            .file_name()
            .as_encoded_bytes()
            .starts_with(b"ai-cockpit-adopter-acceptance.")
    }));
}

#[test]
fn direct_windows_entry_preserves_cleanup_bound_to_another_output() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let output = root.join("output");
    let previous_output = root.join("previous output");
    let previous_run = root.join("ai-cockpit-adopter-acceptance.previous");
    for path in [&output, &previous_output, &previous_run] {
        fs::create_dir(path).unwrap();
    }
    let old = json!({
        "state":"failed",
        "nativeWindowsOutput":previous_output,
        "target": {
            "path":previous_run,
            "parent":root,
            "basename":"ai-cockpit-adopter-acceptance.previous",
            "deviceInode":"win32:0000000000000001:0000000000000002",
        },
    })
    .to_string();
    fs::write(output.join("cleanup.json"), &old).unwrap();
    let result = run(entry(root, &source, &output).arg("--resume"));
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("outside its original output directory"),
        "{result:?}"
    );
    assert_eq!(
        fs::read_to_string(output.join("cleanup.json")).unwrap(),
        old
    );
    assert!(!output.join("acceptance.json").exists());
    assert!(previous_run.is_dir());
}

#[test]
fn direct_windows_install_recovers_a_failed_tagged_receipt_from_its_original_output() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let source = source(root);
    let temporary = root.join("temp");
    let previous = temporary.join("ai-cockpit-adopter-acceptance.previous");
    let output = root.join("output");
    fs::create_dir_all(&previous).unwrap();
    fs::create_dir(&output).unwrap();
    seed_phase_files(&output);
    let [volume, file] = cockpit_repository::read_pinned_directory_identity(&previous).unwrap();
    fs::write(
        output.join("cleanup.json"),
        json!({
            "state":"failed",
            "nativeWindowsOutput":output,
            "target": {
                "path":previous,
                "parent":temporary,
                "basename":"ai-cockpit-adopter-acceptance.previous",
                "deviceInode":format!("win32:{volume:016x}:{file:016x}"),
            },
        })
        .to_string(),
    )
    .unwrap();
    let invalid_home = root.join("rustup is not a directory");
    fs::write(&invalid_home, b"fixture").unwrap();
    let result = run(entry(&temporary, &source, &output)
        .arg("--resume")
        .env("RUSTUP_HOME", &invalid_home));
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("RUSTUP_HOME"));
    assert!(!previous.exists());
    assert_eq!(
        report(&output, "cleanup.json")["priorTargetRecovery"]["state"],
        "passed"
    );
    assert_eq!(fs::read_dir(&temporary).unwrap().count(), 0);
}
