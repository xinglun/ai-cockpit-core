use cockpit_verification::{
    cargo_suite_evidence,
    verification_case_catalog::{VERIFICATION_CASES, VerificationPlatform},
    workflow_structure::{
        WorkflowFile, validate_verification_dispatch_workflow, validate_workflow_structure,
    },
};
use std::{fs, path::Path, process::Command};

const WORKFLOW: &str = include_str!("../../../.github/workflows/verification-ci.yml");

#[test]
fn verification_workflow_refuses_drift_in_triggers_authority_commands_and_artifacts() {
    let source_policy =
        |source: &str| validate_workflow_structure(source, WorkflowFile::Workflow, Some("1.100.1"));
    source_policy(WORKFLOW).unwrap();
    validate_verification_dispatch_workflow(WORKFLOW).unwrap();
    let multiline = WORKFLOW.replacen(
        "run: cargo fetch --locked",
        "run: |\n          cargo fetch --locked\n          cargo build --locked",
        1,
    );
    assert_ne!(WORKFLOW, multiline);
    assert!(
        source_policy(&multiline)
            .unwrap_err()
            .contains("workflow run must contain exactly one native command")
    );
    let manifest = cockpit_verification::gate_plan::load_manifest(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let gate = manifest
        .gates
        .iter()
        .find(|gate| gate.id == "ci_hci_optional_verification_dispatch")
        .unwrap();
    assert!(
        gate.command
            .windows(2)
            .any(|pair| pair == ["--test", "verification_dispatch_contract"])
    );
    assert!(gate.command.iter().any(|arg| arg == "--exact"));
    for source in [
        ".github/workflows/verification-ci.yml",
        "crates/cockpit-verification/src/bin/cockpit-verification-dispatch.rs",
        "crates/cockpit-evidence/src/cargo_suite_evidence.rs",
    ] {
        assert!(gate.matches_impact_input(source), "{source}");
    }
    assert!(!gate.matches_impact_input("crates/cockpit-release/tests/archive.rs"));

    for (from, to) in [
        (
            "  workflow_dispatch:\n",
            "  push: {}\n  workflow_dispatch:\n",
        ),
        ("  contents: read", "  contents: write"),
        (
            "github.triggering_actor == github.repository_owner",
            "github.triggering_actor != github.repository_owner",
        ),
        ("inputs.platform == 'linux'", "runner.os == 'Linux'"),
        ("  workflow_dispatch:", "  Workflow_Dispatch:"),
        (
            "          persist-credentials: false",
            "          persist-credentials: true",
        ),
        ("          - linux-cross-wi", "          - unknown"),
        (
            "working-directory: controller",
            "working-directory: candidate",
        ),
        ("-- admit", "-- execute"),
        ("-- execute", "-- admit"),
        (
            "${{ runner.temp }}/verification-controller",
            "${{ runner.temp }}/candidate-target",
        ),
        (
            "run: cargo run --locked --offline -p cockpit-verification --bin cockpit-verification-dispatch -- execute",
            "run: cargo test --locked --workspace",
        ),
        (
            "          REQUEST_SOURCE_SHA:",
            "          SCRIPT: unsafe\n          REQUEST_SOURCE_SHA:",
        ),
        ("name: verification-ci-diagnostic-", "name: release-"),
        (
            "        if: always() && steps.diagnostic.outputs.diagnostic_available == 'true'",
            "        if: always()",
        ),
    ] {
        assert_ne!(WORKFLOW, WORKFLOW.replacen(from, to, 1), "{from}");
        assert!(
            validate_verification_dispatch_workflow(&WORKFLOW.replacen(from, to, 1)).is_err(),
            "{to}"
        );
    }
}

fn git(root: &Path, args: &[&str]) -> String {
    let reply = Command::new("git")
        .args(args)
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .output()
        .unwrap();
    assert!(
        reply.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&reply.stderr)
    );
    String::from_utf8(reply.stdout).unwrap()
}

#[test]
fn real_dispatcher_requires_owner_main_exact_sha_and_native_case() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = temp.path().join("controller");
    fs::create_dir(&fixture).unwrap();
    git(&fixture, &["init", "-q", "-b", "main"]);
    git(
        &fixture,
        &[
            "-c",
            "user.name=Verification fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-qm",
            "fixture",
        ],
    );
    let sha = git(&fixture, &["rev-parse", "HEAD"]).trim().to_owned();
    let native = VerificationPlatform::parse(std::env::consts::OS).unwrap();
    let case = VERIFICATION_CASES
        .iter()
        .find(|case| case.platform == native)
        .unwrap();
    let cases = [
        (None, true),
        (Some(("GITHUB_TRIGGERING_ACTOR", "outside")), false),
        (Some(("GITHUB_REF", "refs/heads/other")), false),
        (Some(("REQUEST_SOURCE_SHA", "main")), false),
        (Some(("REQUEST_CASE", "--workspace")), false),
        (Some(("REQUEST_PLATFORM", "unknown")), false),
    ];
    for (overridden, admitted) in cases {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_cockpit-verification-dispatch"));
        cmd.arg("admit")
            .env("CONTROLLER_ROOT", &fixture)
            .env("GITHUB_REPOSITORY", "fixture/repo")
            .env("GITHUB_REPOSITORY_OWNER", "fixture")
            .env("GITHUB_ACTOR", "fixture")
            .env("GITHUB_TRIGGERING_ACTOR", "fixture")
            .env("GITHUB_REF", "refs/heads/main")
            .env(
                "GITHUB_WORKFLOW_REF",
                "fixture/repo/.github/workflows/verification-ci.yml@refs/heads/main",
            )
            .env("GITHUB_EVENT_NAME", "workflow_dispatch")
            .env("EXPECTED_WORKFLOW_SHA", &sha)
            .env("REQUEST_SOURCE_SHA", &sha)
            .env("REQUEST_PLATFORM", native.id())
            .env("REQUEST_CASE", case.id)
            .env(
                "GIT_INDEX_FILE",
                temp.path().join("must-not-name-a-new-index"),
            )
            .env("GIT_DIR", temp.path().join("incorrect-git-dir"))
            .env("GIT_WORK_TREE", temp.path().join("incorrect-git-root"));
        if let Some((key, value)) = overridden {
            cmd.env(key, value);
        }
        let result = cmd.output().unwrap();
        assert_eq!(
            result.status.success(),
            admitted,
            "{overridden:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        if !admitted {
            assert!(String::from_utf8_lossy(&result.stderr).contains("dispatch_not_admitted"));
        }
    }
}

#[test]
fn diagnostic_single_suite_cannot_borrow_a_named_footer_or_official_evidence() {
    let valid = "running 1 test\ntest a ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
    assert_eq!(
        cargo_suite_evidence::single_exact_success(valid, "a"),
        Some(0)
    );
    for fake in [
        valid.replace("test a ... ok", "test a ... mixed diagnostic\nok"),
        valid.replace("running 1 test", "running 0 tests"),
        format!("{valid}{valid}"),
        r#"{"kind":"verification_ci_diagnostic","complete":false,"observedNamedPasses":1}"#.into(),
    ] {
        assert_eq!(cargo_suite_evidence::single_exact_success(&fake, "a"), None);
    }
    let (official, malformed) = cargo_suite_evidence::cargo_test_suites(&format!(
        "{valid}{}",
        valid.replace("test a", "test b")
    ));
    assert!(!malformed);
    assert_eq!(official.len(), 2);
    assert!(cargo_suite_evidence::selector_has_unique_successful_verdict(&official, "a"));
    assert!(cargo_suite_evidence::selector_has_unique_successful_verdict(&official, "b"));
    let temp = tempfile::tempdir().unwrap();
    let diagnostic = temp.path().join("verification-ci-diagnostic.json");
    std::fs::write(&diagnostic, r#"{"schemaVersion":1,"kind":"verification_ci_diagnostic","complete":false,"observedNamedPasses":1}"#).unwrap();
    assert!(
        cockpit_verification::promotion_receipt::validate(&diagnostic, "")
            .unwrap_err()
            .contains("promotion receipt schema is invalid")
    );
}

#[test]
fn real_dispatcher_executes_one_fixed_case_and_keeps_its_receipt_diagnostic() {
    let temp = tempfile::tempdir().unwrap();
    let controller = temp.path().join("controller");
    let candidate = temp.path().join("candidate");
    fs::create_dir(&controller).unwrap();
    fs::create_dir(&candidate).unwrap();
    for root in [&controller, &candidate] {
        git(root, &["init", "-q", "-b", "main"]);
        fs::create_dir(root.join(".cargo")).unwrap();
        fs::write(
            root.join(".cargo/config.toml"),
            "[alias]\ncoverage = [\"llvm-cov\", \"--locked\", \"--no-cfg-coverage\"]\n",
        )
        .unwrap();
    }
    let native = VerificationPlatform::parse(std::env::consts::OS).unwrap();
    let id = match native {
        VerificationPlatform::Linux => "release-linux-predecessor",
        VerificationPlatform::Macos => "release-macos-formula",
        VerificationPlatform::Windows => "release-windows-zip",
    };
    let selected = VERIFICATION_CASES
        .iter()
        .find(|case| case.id == id)
        .unwrap();
    let cockpit_verification::verification_case_catalog::VerificationTarget::Integration(target) =
        selected.target
    else {
        panic!("synthetic case must exercise a production integration selector")
    };
    fs::create_dir(candidate.join("src")).unwrap();
    fs::create_dir(candidate.join("tests")).unwrap();
    fs::write(candidate.join("src/lib.rs"), "").unwrap();
    fs::write(
        candidate.join("Cargo.toml"),
        "[package]\nname = \"cockpit-release\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
    )
    .unwrap();
    fs::write(
        candidate.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"cockpit-release\"\nversion = \"0.0.0\"\n",
    )
    .unwrap();
    let tests = candidate.join(format!("tests/{target}.rs"));
    fs::write(&tests, format!(
        "#[test] fn {}() {{ for key in [\"GITHUB_OUTPUT\", \"GITHUB_ENV\", \"GITHUB_TOKEN\", \"ACTIONS_RUNTIME_TOKEN\", \"GIT_INDEX_FILE\", \"GIT_DIR\", \"GIT_WORK_TREE\"] {{ assert!(std::env::var_os(key).is_none(), \"{{key}}\"); }} }}\n",
        selected.exact,
    )).unwrap();
    for root in [&controller, &candidate] {
        git(root, &["add", "."]);
        git(
            root,
            &[
                "-c",
                "user.name=Verification fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "-qm",
                "fixture",
            ],
        );
    }
    git(
        &candidate,
        &["remote", "add", "origin", "https://github.com/fixture/repo"],
    );
    let head = |root: &Path| git(root, &["rev-parse", "HEAD"]).trim().to_owned();
    let controller_sha = head(&controller);
    let first_candidate = head(&candidate);
    let branch = "refs/remotes/origin/fixture";
    git(&candidate, &["update-ref", branch, &first_candidate]);

    let invoke = |case_dir: &str, candidate_sha: &str| {
        let output_dir = temp.path().join(case_dir);
        fs::create_dir(&output_dir).unwrap();
        let marker = output_dir.join("step-output");
        fs::write(&marker, "").unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_cockpit-verification-dispatch"))
            .arg("execute")
            .env("CONTROLLER_ROOT", &controller)
            .env("CANDIDATE_ROOT", &candidate)
            .env("RUNNER_TEMP", &output_dir)
            .env("GITHUB_OUTPUT", &marker)
            .env("GITHUB_ENV", output_dir.join("disallowed-step-environment"))
            .env("GITHUB_TOKEN", "synthetic-test-token-not-for-child")
            .env(
                "ACTIONS_RUNTIME_TOKEN",
                "synthetic-test-token-not-for-child",
            )
            .env("GITHUB_REPOSITORY", "fixture/repo")
            .env("GITHUB_REPOSITORY_OWNER", "fixture")
            .env("GITHUB_ACTOR", "fixture")
            .env("GITHUB_TRIGGERING_ACTOR", "fixture")
            .env("GITHUB_REF", "refs/heads/main")
            .env(
                "GITHUB_WORKFLOW_REF",
                "fixture/repo/.github/workflows/verification-ci.yml@refs/heads/main",
            )
            .env("GITHUB_EVENT_NAME", "workflow_dispatch")
            .env("GITHUB_RUN_ID", "1")
            .env("GITHUB_RUN_ATTEMPT", "1")
            .env("EXPECTED_WORKFLOW_SHA", &controller_sha)
            .env("REQUEST_SOURCE_SHA", candidate_sha)
            .env("REQUEST_PLATFORM", native.id())
            .env("REQUEST_CASE", id)
            .env("GIT_INDEX_FILE", output_dir.join("wrong-index"))
            .env("GIT_DIR", output_dir.join("wrong-git-dir"))
            .env("GIT_WORK_TREE", output_dir.join("wrong-git-root"))
            .output()
            .unwrap();
        (output, output_dir, fs::read_to_string(marker).unwrap())
    };

    let (good, good_dir, marker) = invoke("good", &first_candidate);
    assert!(
        good.status.success(),
        "stdout={:?}; stderr={:?}",
        String::from_utf8_lossy(&good.stdout),
        String::from_utf8_lossy(&good.stderr)
    );
    assert_eq!(marker, "diagnostic_available=true\n");
    let diagnostic = good_dir.join("verification-ci-diagnostic.json");
    let data: serde_json::Value = serde_json::from_slice(&fs::read(&diagnostic).unwrap()).unwrap();
    assert_eq!(data["kind"], "verification_ci_diagnostic");
    assert_eq!(data["complete"], false);
    assert_eq!(data["sourceSha"], first_candidate);
    assert_eq!(data["candidateBranch"], branch);
    assert_eq!(data["exactTest"], selected.exact);
    assert_eq!(data["observedNamedPasses"], 1);
    assert_eq!(data["filteredOut"], 0);
    assert_eq!(data["exitCode"], 0);
    assert_eq!(data["outcome"], "passed_diagnostic_only");
    assert!(
        data["runtimeTestExecutableSha256"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    assert!(cockpit_verification::promotion_receipt::validate(&diagnostic, "").is_err());
    assert!(
        !fs::read_to_string(diagnostic)
            .unwrap()
            .contains("synthetic-test-token")
    );

    let (wrong, wrong_dir, marker) = invoke("foreign-sha", &"a".repeat(40));
    assert!(!wrong.status.success());
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("checkout_source_not_exact_and_clean"));
    assert!(marker.is_empty() && !wrong_dir.join("verification-ci-diagnostic.json").exists());

    git(&candidate, &["update-ref", "-d", branch]);
    let (unbound, unbound_dir, marker) = invoke("no-same-repo-witness", &first_candidate);
    assert!(!unbound.status.success());
    assert!(
        String::from_utf8_lossy(&unbound.stderr)
            .contains("candidate_not_in_same_repository_branch_history")
    );
    assert!(marker.is_empty() && !unbound_dir.join("verification-ci-diagnostic.json").exists());

    fs::write(&tests, "#[test] fn other_case() {}\n").unwrap();
    git(&candidate, &["add", "."]);
    git(
        &candidate,
        &[
            "-c",
            "user.name=Verification fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "no matching case",
        ],
    );
    let zero_head = head(&candidate);
    git(&candidate, &["update-ref", branch, &zero_head]);
    let (zero, zero_dir, marker) = invoke("zero", &zero_head);
    assert!(!zero.status.success());
    assert_eq!(marker, "diagnostic_available=true\n");
    let zero: serde_json::Value = serde_json::from_slice(
        &fs::read(zero_dir.join("verification-ci-diagnostic.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(zero["exitCode"], 0);
    assert_eq!(zero["observedNamedPasses"], 0);
    assert_eq!(zero["outcome"], "exact_named_evidence_missing");
    assert_eq!(zero["complete"], false);
}
