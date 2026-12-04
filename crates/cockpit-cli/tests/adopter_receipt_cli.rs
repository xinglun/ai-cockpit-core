use std::{fs, path::Path, process::Command};

#[test]
fn adopter_receipts_match_the_release_close_contract() {
    let temp = tempfile::tempdir().unwrap();
    let install = r#"{"schemaVersion":1,"tag":"v1","adopterAcceptance":"passed","cleanupState":"passed","closeDecision":{"validated":true}}"#;
    let upgrade = r#"{"schemaVersion":1,"fromTag":"v0","toTag":"v1","adopterAcceptance":"passed","cleanupState":"passed","closeDecision":{"validated":true}}"#;
    let na = r#"{"schemaVersion":1,"releasePublished":true,"adopterAcceptance":"not_applicable","fromTag":null,"toTag":"v1","reason":"no predecessor"}"#;
    for (name, content) in [
        ("install", install),
        ("upgrade", upgrade),
        ("na", na),
        ("bad", "{"),
    ] {
        fs::write(temp.path().join(name), content).unwrap();
    }
    for count in 0..=2 {
        fs::write(temp.path().join(format!("close{count}")), serde_json::json!({
            "schemaVersion":1, "results": vec![serde_json::json!({"phase":"close","status":"succeeded"});count]
        }).to_string()).unwrap();
    }
    let phase_error = "phase receipt does not contain exactly one succeeded close phase";
    for (receipt, phases, tag, kind, error) in [
        ("install", "close1", "v1", "install", ""),
        ("upgrade", "close1", "v1", "upgrade", ""),
        ("na", "missing", "v1", "upgrade", ""),
        (
            "na",
            "missing",
            "v1",
            "install",
            "only an upgrade receipt may be not applicable",
        ),
        (
            "upgrade",
            "close1",
            "v2",
            "upgrade",
            "upgrade receipt is not bound to the requested Release tag",
        ),
        (
            "install",
            "close1",
            "v2",
            "install",
            "install receipt is not bound to the requested Release tag",
        ),
        (
            "missing",
            "close1",
            "v1",
            "install",
            "receipt file is missing",
        ),
        (
            "bad",
            "close1",
            "v1",
            "install",
            "receipt state or close decision is invalid",
        ),
        (
            "install",
            "missing",
            "v1",
            "install",
            "phase receipt file is missing",
        ),
        ("install", "bad", "v1", "install", phase_error),
        ("install", "close0", "v1", "install", phase_error),
        ("install", "close2", "v1", "install", phase_error),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .current_dir(temp.path())
            .args([
                "validate-adopter-acceptance-receipt",
                "--receipt",
                receipt,
                "--phases",
                phases,
                "--tag",
                tag,
                "--kind",
                kind,
            ])
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(i32::from(!error.is_empty())));
        assert!(output.stdout.is_empty());
        let expected = if error.is_empty() {
            String::new()
        } else {
            format!("cockpit-release: adopter acceptance receipt validation failed: {error}\n")
        };
        assert_eq!(String::from_utf8(output.stderr).unwrap(), expected);
    }
}

fn write_candidate_identity(path: &Path) {
    let identity = serde_json::json!({
        "source": {
            "repository": format!("sha256:{}", "a".repeat(64)),
            "commit": "a".repeat(40),
            "cargoLockDigest": format!("sha256:{}", "b".repeat(64))
        },
        "candidate": {
            "version": "1.0.1",
            "tag": "v1.0.1",
            "manifestDigest": format!("sha256:{}", "c".repeat(64)),
            "assets": {"archive.tar.gz": format!("sha256:{}", "d".repeat(64))}
        },
        "previous": null,
        "runtime": {"version": "1.0.1", "digest": format!("sha256:{}", "e".repeat(64))},
        "target": "x86_64-unknown-linux-gnu",
        "isolation": {
            "home": path.join("home"),
            "xdgConfigHome": path.join("xdg"),
            "tmp": path.join("tmp"),
            "cargoHome": path.join("cargo")
        }
    });
    fs::write(path.join("identity.json"), identity.to_string()).unwrap();
}

#[test]
fn scoped_adopter_phase_plans_reuse_completed_close_after_restart() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path();
    write_candidate_identity(path);

    for (scope, completed) in [
        (
            "candidate",
            &[
                "prepare",
                "source_verification_build",
                "candidate_acceptance",
            ][..],
        ),
        (
            "public",
            &[
                "prepare",
                "source_verification_build",
                "publish",
                "public_acceptance",
            ][..],
        ),
    ] {
        let receipts = format!("{scope}-receipts.json");
        let run = |command, tail: &[&str]| {
            let output = Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
                .current_dir(path)
                .args([
                    command,
                    "--scope",
                    scope,
                    "--identity",
                    "identity.json",
                    "--receipts",
                    &receipts,
                ])
                .args(tail)
                .output()
                .unwrap();
            assert!(output.status.success(), "{scope} {command}: {output:?}");
        };
        let record = |phase| {
            let evidence = format!("{scope}-{phase}.json");
            fs::write(
                path.join(&evidence),
                serde_json::json!({"scope": scope, "phase": phase}).to_string(),
            )
            .unwrap();
            run(
                "acceptance-record",
                &["--phase", phase, "--evidence", &evidence],
            );
        };
        let assert_plan = |file, close_action| {
            run("acceptance-plan", &["--output", file]);
            let plan: serde_json::Value =
                serde_json::from_slice(&fs::read(path.join(file)).unwrap()).unwrap();
            assert_eq!(plan["scope"], scope);
            let observed: Vec<_> = plan["actions"]
                .as_array()
                .unwrap()
                .iter()
                .map(|action| {
                    (
                        action["phase"].as_str().unwrap(),
                        action["action"].as_str().unwrap(),
                    )
                })
                .collect();
            let expected = [
                ("prepare", "reuse"),
                ("source_verification_build", "reuse"),
                (
                    "candidate_acceptance",
                    if scope == "candidate" {
                        "reuse"
                    } else {
                        "not_applicable"
                    },
                ),
                (
                    "publish",
                    if scope == "public" {
                        "reuse"
                    } else {
                        "not_applicable"
                    },
                ),
                (
                    "public_acceptance",
                    if scope == "public" {
                        "reuse"
                    } else {
                        "not_applicable"
                    },
                ),
                ("close", close_action),
            ];
            assert_eq!(observed, expected, "{scope}");
        };

        for phase in completed {
            record(phase);
        }
        assert_plan("before-close.json", "run");
        record("close");
        let stored: serde_json::Value =
            serde_json::from_slice(&fs::read(path.join(&receipts)).unwrap()).unwrap();
        assert_eq!(
            stored["results"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|result| result["phase"] == "close")
                .map(|result| result["status"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["succeeded"]
        );
        assert_plan("after-close.json", "reuse");
    }
}

#[test]
fn restored_adopter_bundle_requires_its_own_phase_evidence() {
    let temp = tempfile::tempdir().unwrap();
    let original = temp.path().join("prior-attempt");
    let restored = temp.path().join("restored-attempt");
    fs::create_dir(&original).unwrap();
    fs::create_dir(&restored).unwrap();
    write_candidate_identity(&original);
    let evidence = original.join("isolation.json");
    fs::write(&evidence, b"{}").unwrap();
    let recorded = Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .current_dir(&original)
        .args([
            "acceptance-record",
            "--scope",
            "candidate",
            "--identity",
            "identity.json",
            "--receipts",
            "phase-receipts.json",
            "--phase",
            "prepare",
            "--evidence",
        ])
        .arg(&evidence)
        .output()
        .unwrap();
    assert!(recorded.status.success(), "{recorded:?}");

    for filename in ["identity.json", "phase-receipts.json", "isolation.json"] {
        fs::copy(original.join(filename), restored.join(filename)).unwrap();
    }
    let plan = |filename| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .current_dir(&restored)
            .args([
                "acceptance-plan",
                "--scope",
                "candidate",
                "--identity",
                "identity.json",
                "--receipts",
                "phase-receipts.json",
                "--output",
                filename,
            ])
            .output()
            .unwrap()
    };
    let accepted = plan("restored-plan.json");
    assert!(accepted.status.success(), "{accepted:?}");
    let restored_plan: serde_json::Value =
        serde_json::from_slice(&fs::read(restored.join("restored-plan.json")).unwrap()).unwrap();
    assert_eq!(restored_plan["actions"][0]["phase"], "prepare");
    assert_eq!(restored_plan["actions"][0]["action"], "reuse");

    fs::remove_file(restored.join("isolation.json")).unwrap();
    assert!(evidence.is_file());
    let rejected = plan("incomplete-plan.json");
    assert!(!rejected.status.success());
    assert!(
        String::from_utf8(rejected.stderr)
            .unwrap()
            .contains("evidence is missing, symlinked, or not a regular file")
    );
    assert!(!restored.join("incomplete-plan.json").exists());
}
