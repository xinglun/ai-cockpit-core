use super::*;

#[test]
fn v5_rule_publication_e2e_local_gate_uses_actual_libtest_receipt() {
    let argv = json!([
        "cargo",
        "test",
        "--locked",
        "--offline",
        "-p",
        "cockpit-repository",
        "--test",
        "rule_publication"
    ]);
    let id = "ci_hci_governance_rule_publication";
    let root = fixture_with_gate_commands(
        argv,
        json!(["git", "--version"]),
        "fixtures/change.txt",
        false,
    );
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["gates"][0]["id"] = json!(id);
    manifest["gates"][1]["dependsOn"] = json!([id]);
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    fs::create_dir_all(root.path().join("src")).unwrap();
    fs::create_dir_all(root.path().join("tests")).unwrap();
    fs::write(
        root.path().join("Cargo.toml"),
        "[package]\nname='cockpit-repository'\nversion='0.1.0'\nedition='2024'\n",
    )
    .unwrap();
    fs::write(root.path().join("src/lib.rs"), "").unwrap();
    let tests = root.path().join("tests/rule_publication.rs");
    let supported_case = r#"mod local_git_custody { mod one_state { mod restart_cases {
#[test]
fn signed_stale_epoch_after_reopen_is_denied_and_lost_reply_never_republishes() {
    println!("captured trace must not become evidence");
}
} } }
#[test]
fn sibling_survives() {}"#;
    fs::write(&tests, supported_case).unwrap();
    let output = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(root.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "fixture publication suite"]);
    let run = |label: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["local-gates", "--repo"])
            .arg(root.path())
            .args(["--manifest"])
            .arg(&manifest_path)
            .args(["--base", "HEAD~2", "--report"])
            .arg(format!("target/{label}/gates.json"))
            .args(["--result"])
            .arg(format!("target/{label}/result.json"))
            .args(["--timeout-seconds", "45"])
            .env_remove("CARGO_TARGET_DIR")
            .env("RUSTFLAGS", "-D warnings")
            .env("CARGO_TERM_COLOR", "never")
            .env("RUST_TEST_NOCAPTURE", "1")
            .current_dir(root.path())
            .output()
            .unwrap();
        let report: Value = serde_json::from_slice(
            &fs::read(root.path().join(format!("target/{label}/gates.json")))
                .unwrap_or_else(|_| panic!("{output:?}")),
        )
        .unwrap();
        (output, report)
    };
    let (output, report) = run("v5-good");
    assert!(output.status.success(), "{output:?} {report:?}");
    assert_eq!(report["gates"][0]["state"], "passed", "{report:?}");
    assert_eq!(
        report["gates"][0]["rulePublicationExecutedCases"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(
        !String::from_utf8_lossy(&output.stdout)
            .contains("captured trace must not become evidence")
    );
    let individual: Value = serde_json::from_slice(
        &fs::read(
            root.path()
                .join(format!("target/v5-good/repository-gate-receipts/{id}.json")),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        individual["rulePublicationExecutedCases"],
        report["gates"][0]["rulePublicationExecutedCases"]
    );
    assert!(individual.get("stdout").is_none());

    let pending_path = root.path().join("target/pending.json");
    let pending = json!({
      "operation":"final", "reportPath":pending_path,
      "route":{"impactMode":"full"}, "executionOrder":[id],
      "gates":[{"id":id,"state":"not_applicable","notApplicableReason":"native_rule_publication_unix_evidence_pending","coverageClaimed":false}],
      "launchedGateIds":[], "reusedGateIds":[], "impactMode":"full", "supplementalFailureRoots":[]
    });
    assert!(run_rust_gate_report(&pending).status.success());
    let pending: Value = serde_json::from_slice(&fs::read(pending_path).unwrap()).unwrap();
    assert_eq!(pending["state"], "partial");
    assert_eq!(pending["nativePlatformPendingGateIds"], json!([id]));
    assert_eq!(pending["coverageClaimed"], false);
    assert!(
        pending["gates"][0]
            .get("rulePublicationExecutedCases")
            .is_none()
    );

    fs::write(
        tests,
        supported_case.replace("#[test]\nfn signed", "#[test]\n#[ignore]\nfn signed"),
    )
    .unwrap();
    git(root.path(), &["add", "tests/rule_publication.rs"]);
    git(
        root.path(),
        &["commit", "-qm", "fixture omits required case"],
    );
    let (output, report) = run("v5-bad");
    assert!(!output.status.success(), "{output:?} {report:?}");
    assert_eq!(report["gates"][0]["state"], "failed", "{report:?}");
    assert!(
        report["gates"][0]
            .get("rulePublicationExecutedCases")
            .is_none()
    );
    assert_eq!(report["gates"][0]["processExitCode"], 0);
}
