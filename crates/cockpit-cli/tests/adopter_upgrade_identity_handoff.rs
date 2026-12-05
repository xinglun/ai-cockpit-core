use std::{fs, path::Path, process::Command};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const TARGET: &str = "x86_64-unknown-linux-gnu";
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_cockpit-release")
}

fn digest(bytes: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
}

fn manifest(version: &str, tag: &str, archive_digest: &str) -> Value {
    let archive = format!("ai-cockpit-{tag}-{TARGET}.tar.gz");
    json!({
        "schemaVersion": 3,
        "product": "ai-cockpit",
        "package": "cockpit-cli",
        "version": version,
        "tag": tag,
        "commit": COMMIT,
        "cargoLockSha256": "c".repeat(64),
        "artifacts": [{
            "target": TARGET,
            "os": "linux",
            "architecture": "x86_64",
            "runnerImage": "ubuntu-24.04",
            "archive": {
                "filename": archive,
                "bytes": 10,
                "sha256": archive_digest
            },
            "sbom": {
                "filename": format!("ai-cockpit-{tag}-{TARGET}.spdx.json"),
                "bytes": 1,
                "sha256": "d".repeat(64)
            },
            "provenanceSubject": archive
        }]
    })
}

fn identity(
    output: &Path,
    source: &Path,
    from_manifest: &Path,
    to_manifest: &Path,
    target: &str,
    formula_digest: &str,
    handoff_digest: &str,
) -> std::process::Output {
    let runtime_digest = format!("sha256:{}", "b".repeat(64));
    Command::new(binary())
        .args([
            "render-adopter-upgrade-phase-identity",
            "--source-repository-id",
            "sha256:source",
            "--source-commit",
            COMMIT,
            "--source-repository",
        ])
        .arg(source)
        .args(["--from-tag", "v1.2.0", "--from-version", "1.2.0"])
        .arg("--from-manifest")
        .arg(from_manifest)
        .args(["--to-tag", "v1.3.0", "--to-version", "1.3.0"])
        .arg("--to-manifest")
        .arg(to_manifest)
        .args([
            "--target",
            target,
            "--archive-extension",
            "tar.gz",
            "--runtime-digest",
            &runtime_digest,
            "--formula-digest",
            formula_digest,
            "--handoff-digest",
            handoff_digest,
            "--handoff-asset",
            "homebrew-handoff.json",
            "--output-dir",
        ])
        .arg(output)
        .arg("--output")
        .arg(output.join("phase-identity.json"))
        .output()
        .unwrap()
}

#[test]
fn n_minus_one_identity_handoff_preserves_manifest_bound_report() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("Cargo.lock"), b"fixture cargo lock\n").unwrap();
    let from_manifest = root.path().join("from-release-manifest.json");
    let from_bytes = serde_json::to_vec(&manifest("1.2.0", "v1.2.0", &"a".repeat(64))).unwrap();
    fs::write(&from_manifest, &from_bytes).unwrap();
    let to_manifest = root.path().join("to-release-manifest.json");
    let to_bytes = serde_json::to_vec(&manifest("1.3.0", "v1.3.0", &"e".repeat(64))).unwrap();
    fs::write(&to_manifest, &to_bytes).unwrap();
    let output = root.path().join("output");
    fs::create_dir(&output).unwrap();

    let formula_digest = "f".repeat(64);
    let handoff_digest = format!("sha256:{}", "9".repeat(64));
    let success = identity(
        &output,
        &source,
        &from_manifest,
        &to_manifest,
        TARGET,
        &formula_digest,
        &handoff_digest,
    );
    assert_eq!(success.status.code(), Some(0), "{success:?}");
    assert!(success.stdout.is_empty(), "{success:?}");
    assert!(success.stderr.is_empty(), "{success:?}");
    let actual: Value =
        serde_json::from_slice(&fs::read(output.join("phase-identity.json")).unwrap()).unwrap();
    assert_eq!(
        actual,
        json!({
            "source": {
                "repository": "sha256:source",
                "commit": COMMIT,
                "cargoLockDigest": digest(b"fixture cargo lock\n")
            },
            "candidate": {
                "version": "1.3.0",
                "tag": "v1.3.0",
                "manifestDigest": digest(&to_bytes),
                "assets": {
                    format!("ai-cockpit-v1.3.0-{TARGET}.tar.gz"): "e".repeat(64),
                    "ai-cockpit.rb": formula_digest,
                    "homebrew-handoff.json": handoff_digest
                }
            },
            "previous": {
                "version": "1.2.0",
                "tag": "v1.2.0",
                "manifestDigest": digest(&from_bytes),
                "assets": {format!("ai-cockpit-v1.2.0-{TARGET}.tar.gz"): "a".repeat(64)}
            },
            "runtime": {"version":"1.3.0","digest":format!("sha256:{}", "b".repeat(64))},
            "target": TARGET,
            "isolation": {
                "home": format!("{}/.resume-scope/home", output.display()),
                "xdgConfigHome": format!("{}/.resume-scope/xdg", output.display()),
                "tmp": format!("{}/.resume-scope/tmp", output.display()),
                "cargoHome": format!("{}/.resume-scope/cargo", output.display())
            }
        })
    );

    let invalid_manifest = root.path().join("invalid-manifest.json");
    fs::write(
        &invalid_manifest,
        serde_json::to_vec(&json!({"artifacts": [{"target": TARGET, "archive": {}}]})).unwrap(),
    )
    .unwrap();
    let failed_output = root.path().join("failed-output");
    fs::create_dir(&failed_output).unwrap();
    let failure = identity(
        &failed_output,
        &source,
        &from_manifest,
        &invalid_manifest,
        TARGET,
        "",
        "",
    );
    assert_eq!(failure.status.code(), Some(1), "{failure:?}");
    assert!(
        String::from_utf8_lossy(&failure.stderr)
            .contains("release manifest target archive digest is missing"),
        "{failure:?}"
    );
    assert!(!failed_output.join("phase-identity.json").exists());

    let no_publish = root.path().join("no-publish");
    fs::create_dir(&no_publish).unwrap();
    let no_publish_result = identity(
        &no_publish,
        &source,
        &from_manifest,
        &to_manifest,
        TARGET,
        "",
        "",
    );
    assert_eq!(
        no_publish_result.status.code(),
        Some(0),
        "{no_publish_result:?}"
    );
    let no_publish_identity: Value =
        serde_json::from_slice(&fs::read(no_publish.join("phase-identity.json")).unwrap()).unwrap();
    assert_eq!(
        no_publish_identity["candidate"]["assets"],
        json!({format!("ai-cockpit-v1.3.0-{TARGET}.tar.gz"): "e".repeat(64)})
    );

    let entry = include_str!("../src/bin/cockpit-release/adopter_upgrade_entry.rs");
    let source_stage = entry
        .split_once("phase::source_verification_with(")
        .unwrap()
        .1
        .split_once("check_child(status, \"source verification\")")
        .unwrap()
        .0;
    assert!(
        source_stage
            .contains(r#"from_manifest: self.inputs.output.join("from-release-manifest.json")"#)
    );
    assert!(
        source_stage
            .contains(r#"target_manifest: self.inputs.output.join("to-release-manifest.json")"#)
    );
    assert!(source_stage.contains("phase_identity: self.identity()"));
    let progress = include_str!("../src/bin/cockpit-release/adopter_phase_progress.rs");
    let identity = progress
        .split_once("let identity_inputs = super::adopter_upgrade_identity::Inputs")
        .unwrap()
        .1
        .split_once("super::adopter_upgrade_identity::run(identity_inputs)?")
        .unwrap()
        .0;
    assert!(identity.contains("source_commit: release_source_commit.clone()"));
    assert!(identity.contains("output: inputs.phase_identity.clone()"));
}
