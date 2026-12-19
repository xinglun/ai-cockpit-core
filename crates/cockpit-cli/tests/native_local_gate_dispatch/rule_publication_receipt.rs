use super::*;

const SUPPORTED_CASE: &str = r#"mod local_git_custody { mod one_state { mod restart_cases {
#[test]
fn signed_stale_epoch_after_reopen_is_denied_and_lost_reply_never_republishes() {
    assert_eq!(std::env::var("RUST_TEST_NOCAPTURE").as_deref(), Ok("0"));
    println!("captured trace must not become evidence");
}
} } }
#[test]
fn sibling_survives() {}"#;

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
    fs::write(&tests, SUPPORTED_CASE).unwrap();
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

    #[cfg(target_os = "linux")]
    {
        let (manifest, route, report) =
            hosted_gate_fixture_route(&root, "v5-hosted-good", "HEAD~2", "pull_request");
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        clear_governance_hosted_context(&mut command);
        let output = command
            .args(["__repository-gate-execute", "--hosted-session", "--repo"])
            .arg(root.path())
            .arg("--manifest")
            .arg(manifest)
            .arg("--route-receipt")
            .arg(route)
            .arg("--report")
            .arg(&report)
            .env_remove("CARGO_TARGET_DIR")
            .env("RUSTFLAGS", "-D warnings")
            .env("CARGO_TERM_COLOR", "never")
            .env("RUST_TEST_NOCAPTURE", "1")
            .current_dir(root.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let report: Value = serde_json::from_slice(&fs::read(report).unwrap()).unwrap();
        assert_eq!(report["gates"][0]["state"], "passed", "{report:?}");
        assert_eq!(
            report["gates"][0]["rulePublicationExecutedCases"],
            individual["rulePublicationExecutedCases"]
        );
        assert!(
            !String::from_utf8_lossy(&output.stdout)
                .contains("captured trace must not become evidence")
        );
    }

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
        SUPPORTED_CASE.replace("#[test]\nfn signed", "#[test]\n#[ignore]\nfn signed"),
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

#[test]
fn committed_candidate_rule_publication_normalizes_ambient_capture_without_handoff() {
    const GATE: &str = "ci_hci_governance_rule_publication";
    const SOURCE: &str = "crates/cockpit-repository/tests/rule_publication.rs";
    const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";

    use native_fixture::candidate_case_trace::{Case, Trace};
    let trace = Trace::setup(Case::RulePublication);
    let step = trace.step(1);
    let repository = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let checkout = tempfile::tempdir().unwrap();
    let shared_target = tempfile::tempdir().unwrap();
    let root = checkout.path().canonicalize().unwrap();
    let clone = Command::new("git")
        .args(["clone", "--quiet", "--shared", "--no-checkout", "--"])
        .arg(repository)
        .arg(&root)
        .output()
        .unwrap();
    assert!(clone.status.success(), "{clone:?}");
    git(&root, &["checkout", "-q", "--detach", "HEAD"]);
    drop(step);
    let revision = || {
        let output = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let commit = |message| {
        git(
            &root,
            &[
                "-c",
                "user.name=Rule Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                message,
            ],
        )
    };
    let step = trace.step(2);
    fs::write(
        root.join(MANIFEST),
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    git(&root, &["add", MANIFEST]);
    git(
        &root,
        &[
            "-c",
            "user.name=Rule Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "bind compiled manifest",
        ],
    );
    let base = revision();
    drop(step);
    let step = trace.step(3);
    let rustc = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let sysroot = Command::new(rustc)
        .args(["--print", "sysroot"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(sysroot.status.success(), "{sysroot:?}");
    let sysroot = String::from_utf8(sysroot.stdout).unwrap();
    let cargo = std::path::Path::new(sysroot.trim())
        .join("bin/cargo")
        .canonicalize()
        .unwrap();
    drop(step);
    let step = trace.step(4);
    let ignored = SUPPORTED_CASE.replace("#[test]\nfn signed", "#[test]\n#[ignore]\nfn signed");
    assert_ne!(SUPPORTED_CASE, ignored);
    drop(step);
    for (body, accepted) in [(SUPPORTED_CASE, true), (ignored.as_str(), false)] {
        let trace = trace.variant(accepted);
        let step = trace.step(5);
        fs::write(root.join(SOURCE), body).unwrap();
        git(&root, &["add", SOURCE]);
        commit("select enrolled publication behavior");
        let candidate = revision();
        drop(step);
        let step = trace.step(6);
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__source-repository-prechecks", "--repo"])
            .arg(&root)
            .args(["--candidate-base", &base, "--expected-head", &candidate])
            .arg("--candidate-cargo")
            .arg(&cargo)
            .args(["--diagnose-from", GATE])
            .env_remove("GITHUB_ACTIONS")
            .env("COCKPIT_PRIVATE_CANDIDATE_PREPOLICY_TRACE", "1")
            .env("CARGO_TARGET_DIR", shared_target.path())
            .env("CARGO_TERM_COLOR", "never")
            .env("RUST_TEST_NOCAPTURE", "1")
            .current_dir(&root)
            .output()
            .unwrap();
        drop(step);
        native_fixture::candidate_case_trace::prepolicy(&trace, &output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        trace.result(
            output.status.code(),
            stdout.contains("candidate committed source policy passed:"),
            stdout.contains("candidate diagnostic selected checks (not evidence):"),
            stdout.contains("candidate pre-CI verified evidence:"),
        );
        let step = trace.step(7);
        assert!(
            stdout.contains(&format!(
                "candidate committed source policy passed: {base}..{candidate}"
            )),
            "{output:?}"
        );
        drop(step);
        let step = trace.step(8);
        let evidence: Value = serde_json::from_str(
            stdout
                .lines()
                .find_map(|line| {
                    line.strip_prefix("candidate diagnostic selected checks (not evidence): ")
                })
                .unwrap_or_else(|| panic!("{output:?}")),
        )
        .unwrap();
        assert_eq!(evidence["headRevision"], candidate);
        assert!(
            evidence["requiredBehaviorEvidence"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| row["checkId"] == GATE && row["matchedInputs"] == json!([SOURCE])),
            "{evidence}"
        );
        drop(step);
        let step = trace.step(9);
        assert_eq!(
            output.status.code(),
            Some(if accepted { 2 } else { 1 }),
            "{output:?}"
        );
        assert!(
            !stdout.contains("candidate pre-CI verified evidence:"),
            "{output:?}"
        );
        drop(step);
        let step = trace.step(10);
        if accepted {
            assert!(
                stdout.contains(&format!(
                    "candidate diagnostic executed successfully: {GATE}"
                )),
                "{output:?}"
            );
            assert!(
                stdout.contains("full preflight pending; not push-ready"),
                "{output:?}"
            );
            assert!(
                !stdout.contains("captured trace must not become evidence"),
                "{output:?}"
            );
        } else {
            assert!(
                stderr.contains("gate_test_execution_unconfirmed")
                    && stderr
                        .contains("no unique successful execution for required native Cargo test"),
                "{output:?}"
            );
            assert!(
                stdout.contains("candidate pre-CI interrupted evidence (not handoff)"),
                "{output:?}"
            );
        }
        drop(step);
    }
}
