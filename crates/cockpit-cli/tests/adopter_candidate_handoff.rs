use std::{fs, path::Path, process::Command};

use serde_json::{Value, json};

fn binary() -> &'static str {
    env!("CARGO_BIN_EXE_cockpit-release")
}

fn handoff(
    prepared: &Path,
    archive_digest: &str,
    output: &Path,
    runtime_report: &Path,
    phase_identity: &Path,
    steps: &Path,
) -> std::process::Output {
    Command::new(binary())
        .args(["complete-adopter-candidate-handoff"])
        .arg("--prepared-candidate")
        .arg(prepared)
        .arg("--archive-digest")
        .arg(archive_digest)
        .args([
            "--tag",
            "v0.2.91",
            "--version",
            "0.2.91",
            "--target",
            "x86_64-unknown-linux-gnu",
            "--platform",
            "Linux-x86_64",
            "--archive",
            "ai-cockpit-v0.2.91-x86_64-unknown-linux-gnu.tar.gz",
            "--download-source",
            "workflow-artifact:ai-cockpit-candidate/archive.tar.gz",
            "--release-url",
            "",
            "--manifest-digest",
            "sha256:manifest",
            "--source-repository-id",
            "sha256:source",
            "--source-commit",
            "0123456789abcdef0123456789abcdef01234567",
            "--cargo-lock-digest",
            "sha256:cargolock",
            "--formula-digest",
            "",
            "--handoff-digest",
            "",
            "--handoff-asset",
            "selected-release-handoff.json",
            "--output-dir",
        ])
        .arg(output)
        .arg("--runtime-report")
        .arg(runtime_report)
        .arg("--phase-identity")
        .arg(phase_identity)
        .arg("--steps-jsonl")
        .arg(steps)
        .output()
        .unwrap()
}

#[test]
fn candidate_handoff_writes_runtime_identity_and_step_in_phase_order() {
    let root = tempfile::tempdir().unwrap();
    let entry = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/bin/cockpit-release/adopter_install_acceptance/assets.rs");
    let entry = fs::read_to_string(entry).unwrap();
    let prepare = entry.find("adopter_candidate::prepare").unwrap();
    let prepared = entry
        .find("write_json(&prepared_candidate, &candidate)")
        .unwrap();
    let handoff_offset = entry
        .find("adopter_candidate_handoff::run(report)")
        .unwrap();
    assert!(prepare < prepared && prepared < handoff_offset);
    assert!(entry.contains(r#"phase_identity: inputs.output.join("phase-identity.json")"#));
    assert!(entry.contains(r#"steps_jsonl: inputs.run_root.join("steps.jsonl")"#));

    let output = root.path().join("output");
    fs::create_dir(&output).unwrap();
    let archive_digest = "a".repeat(64);
    let runtime_digest = format!("sha256:{}", "b".repeat(64));
    let prepared = root.path().join("prepared-candidate.json");
    fs::write(
        &prepared,
        serde_json::to_vec(&json!({
            "archiveDigest": archive_digest,
            "runtime": {"version": "0.2.91", "digest": runtime_digest}
        }))
        .unwrap(),
    )
    .unwrap();
    let runtime_report = output.join("runtime.json");
    let phase_identity = output.join("phase-identity.json");
    let steps = root.path().join("steps.jsonl");
    fs::write(&steps, b"").unwrap();

    let success = handoff(
        &prepared,
        &archive_digest,
        &output,
        &runtime_report,
        &phase_identity,
        &steps,
    );
    assert_eq!(success.status.code(), Some(0), "{success:?}");
    assert_eq!(
        success.stdout,
        format!("0.2.91\t{runtime_digest}\n").as_bytes()
    );
    assert!(success.stderr.is_empty(), "{success:?}");

    let runtime: Value = serde_json::from_slice(&fs::read(&runtime_report).unwrap()).unwrap();
    assert_eq!(
        runtime,
        json!({
            "schemaVersion": 1,
            "tag": "v0.2.91",
            "version": "0.2.91",
            "target": "x86_64-unknown-linux-gnu",
            "platform": "Linux-x86_64",
            "archive": "ai-cockpit-v0.2.91-x86_64-unknown-linux-gnu.tar.gz",
            "archiveDigest": format!("sha256:{archive_digest}"),
            "binaryDigest": runtime_digest,
            "downloadSource": "workflow-artifact:ai-cockpit-candidate/archive.tar.gz",
            "releaseUrl": null,
            "manifestDigest": "sha256:manifest",
            "releasePublished": false,
            "stagedCandidate": true
        })
    );
    let identity: Value = serde_json::from_slice(&fs::read(&phase_identity).unwrap()).unwrap();
    assert_eq!(
        identity,
        json!({
            "source": {
                "repository": "sha256:source",
                "commit": "0123456789abcdef0123456789abcdef01234567",
                "cargoLockDigest": "sha256:cargolock"
            },
            "candidate": {
                "version": "0.2.91",
                "tag": "v0.2.91",
                "manifestDigest": "sha256:manifest",
                "assets": {"ai-cockpit-v0.2.91-x86_64-unknown-linux-gnu.tar.gz": archive_digest}
            },
            "previous": null,
            "runtime": {"version": "0.2.91", "digest": runtime_digest},
            "target": "x86_64-unknown-linux-gnu",
            "isolation": {
                "home": format!("{}/.resume-scope/home", output.display()),
                "xdgConfigHome": format!("{}/.resume-scope/xdg", output.display()),
                "tmp": format!("{}/.resume-scope/tmp", output.display()),
                "cargoHome": format!("{}/.resume-scope/cargo", output.display())
            }
        })
    );
    let steps_text = fs::read_to_string(&steps).unwrap();
    let steps: Vec<Value> = steps_text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(steps, vec![json!({"name":"runtime-pin", "state":"passed"})]);

    let invalid = root.path().join("invalid-prepared-candidate.json");
    fs::write(
        &invalid,
        serde_json::to_vec(&json!({"runtime": {"version": "0.2.91"}})).unwrap(),
    )
    .unwrap();
    let failed_output = root.path().join("failed-output");
    fs::create_dir(&failed_output).unwrap();
    let failed_report = failed_output.join("runtime.json");
    let failed_identity = failed_output.join("phase-identity.json");
    let failed_steps = root.path().join("failed-steps.jsonl");
    fs::write(&failed_steps, b"").unwrap();
    let missing_field = handoff(
        &invalid,
        &archive_digest,
        &failed_output,
        &failed_report,
        &failed_identity,
        &failed_steps,
    );
    assert_eq!(missing_field.status.code(), Some(1), "{missing_field:?}");
    assert!(!failed_report.exists());
    assert!(!failed_identity.exists());
    assert_eq!(fs::read(&failed_steps).unwrap(), b"");

    let digest_mismatch = handoff(
        &prepared,
        &"c".repeat(64),
        &failed_output,
        &failed_report,
        &failed_identity,
        &failed_steps,
    );
    assert_eq!(
        digest_mismatch.status.code(),
        Some(1),
        "{digest_mismatch:?}"
    );
    assert!(!failed_report.exists());
    assert!(!failed_identity.exists());
    assert_eq!(fs::read(&failed_steps).unwrap(), b"");
}
