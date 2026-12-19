use cockpit_verification::{
    cargo_suite_evidence,
    verification_case_catalog::VerificationPlatform,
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
        "crates/cockpit-cli/src/bin/cockpit-verification-dispatch.rs",
        "crates/cockpit-evidence/src/cargo_suite_evidence.rs",
    ] {
        assert!(gate.matches_impact_input(source), "{source}");
    }
    assert!(!gate.matches_impact_input("crates/cockpit-release/tests/archive.rs"));
    use cockpit_verification::committed_gate_manifest::{
        CommittedGateManifestEntry, REGISTERED_GATE_PATH,
    };
    use cockpit_verification::diagnostic_case_projection::{
        DiagnosticSourceBinding, select_committed_diagnostic_case,
    };
    use cockpit_verification::gate_plan::{
        NativeExecutionHost, REGISTERED_REPOSITORY_GATE_MANIFEST,
    };
    let data = REGISTERED_REPOSITORY_GATE_MANIFEST;
    let left = "1".repeat(40);
    let right = "2".repeat(40);
    let row = format!(
        "100644 blob {left} {}\t{REGISTERED_GATE_PATH}\0",
        data.len()
    );
    let committed = CommittedGateManifestEntry::parse_ls_tree(&row)
        .unwrap()
        .read_bytes(|_, _| Ok(data.to_vec()))
        .unwrap();
    assert!(!manifest.diagnostic_cases.is_empty());
    for case in &manifest.diagnostic_cases {
        let request = case.request();
        let platform = request.platform().as_os();
        let architecture = if platform == "macos" {
            "aarch64"
        } else {
            "x86_64"
        };
        let selection = select_committed_diagnostic_case(
            request,
            &committed,
            &committed,
            DiagnosticSourceBinding {
                controller_commit: &left,
                candidate_commit: &right,
                candidate_tree: &right,
                merge_base: &left,
            },
            NativeExecutionHost::from_target_facts(platform, architecture, platform == "linux"),
        );
        assert!(
            selection.is_ok(),
            "stale canonical diagnostic inventory: {case:?}; {:?}",
            selection.err()
        );
    }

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
        ("      exact:", "      arbitrary_exact:"),
        ("      case:", "      arbitrary_case:"),
        (
            "          REQUEST_EXACT: ${{ inputs.exact }}",
            "          REQUEST_EXACT: ${{ inputs.case }}",
        ),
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
            "run: cargo run --locked --offline -p cockpit-cli --bin cockpit-verification-dispatch -- execute",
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

fn observed_positive_output(
    command: &mut Command,
    case: Option<&str>,
) -> std::io::Result<std::process::Output> {
    let Some(case) = case.filter(|_| cfg!(all(target_os = "linux", target_arch = "aarch64")))
    else {
        return command.output();
    };
    let _ = std::io::Write::write_fmt(
        &mut std::io::stderr().lock(),
        format_args!("COCKPIT_DISPATCH_CHILD_V1:{case}:begin\n"),
    );
    let started = std::time::Instant::now();
    let result = command.output();
    let elapsed_ms = started.elapsed().as_millis().min(u32::MAX as u128) as u32;
    let code = result.as_ref().ok().and_then(|output| output.status.code());
    let category = match &result {
        Ok(output) if code == Some(0) && output.status.success() => "none",
        Ok(output)
            if code == Some(1)
                && output.stderr.as_slice()
                    == b"verification CI refused: native_architecture_unsupported\n" =>
        {
            "unsupported_native_arch"
        }
        Ok(_) => "unknown",
        Err(_) => "output_io",
    };
    let exit = code.map_or_else(|| "-".into(), |code| code.to_string());
    let _ = std::io::Write::write_fmt(
        &mut std::io::stderr().lock(),
        format_args!("COCKPIT_DISPATCH_CHILD_V1:{case}:end:{elapsed_ms}:{exit}:{category}\n"),
    );
    result
}

struct SiblingUnwind {
    scenario: usize,
    stage: &'static str,
}

impl Drop for SiblingUnwind {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = std::io::Write::write_fmt(
                &mut std::io::stderr().lock(),
                format_args!(
                    "COCKPIT_DISPATCH_SIBLING_V1:{}:{}\n",
                    self.scenario, self.stage
                ),
            );
        }
    }
}

#[test]
fn real_dispatcher_requires_owner_main_exact_sha_and_native_case() {
    let temp = tempfile::tempdir().unwrap();
    let fixture = temp.path().join("controller");
    fs::create_dir(&fixture).unwrap();
    git(&fixture, &["init", "-q", "-b", "main"]);
    fs::create_dir_all(fixture.join(".github/workflows")).unwrap();
    fs::write(
        fixture.join(".github/workflows/verification-ci.yml"),
        WORKFLOW,
    )
    .unwrap();
    git(&fixture, &["add", "."]);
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
    let cases = [
        (None, true),
        (Some(("GITHUB_TRIGGERING_ACTOR", "outside")), false),
        (Some(("GITHUB_REF", "refs/heads/other")), false),
        (Some(("REQUEST_SOURCE_SHA", "main")), false),
        (Some(("REQUEST_CASE", "--workspace")), false),
        (Some(("REQUEST_EXACT", "--ignored")), false),
        (Some(("REQUEST_EXACT", "pkg::*")), false),
        (Some(("REQUEST_PLATFORM", "unknown")), false),
    ];
    for (scenario, (overridden, admitted)) in cases.into_iter().enumerate() {
        let mut phase = SiblingUnwind {
            scenario,
            stage: "process_output",
        };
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
            .env("REQUEST_CASE", "fixture_case")
            .env("REQUEST_EXACT", "registered_selector")
            .env(
                "GIT_INDEX_FILE",
                temp.path().join("must-not-name-a-new-index"),
            )
            .env("GIT_DIR", temp.path().join("incorrect-git-dir"))
            .env("GIT_WORK_TREE", temp.path().join("incorrect-git-root"));
        if let Some((key, value)) = overridden {
            cmd.env(key, value);
        }
        let result = observed_positive_output(&mut cmd, admitted.then_some("admit")).unwrap();
        phase.stage = match result.status.code() {
            Some(0) => "status_zero",
            Some(_) => "status_nonzero",
            None => "status_no_code",
        };
        assert_eq!(
            result.status.success(),
            admitted,
            "{overridden:?}: {}",
            String::from_utf8_lossy(&result.stderr)
        );
        if !admitted {
            phase.stage = "refusal_marker";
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
    enum FixtureStage {
        Setup,
        Git,
        Invocation,
        PositiveDispatchStatus,
        PositiveDispatchMarker,
        PositiveReceipt,
        ForeignIdentity,
        UnwitnessedBranch,
        WrongGate,
        RegistrationDrift,
        ZeroSelection,
        Oversize,
    }

    struct FixturePhase(FixtureStage);

    impl Drop for FixturePhase {
        fn drop(&mut self) {
            if std::thread::panicking() {
                let _ = std::io::Write::write_all(&mut std::io::stderr().lock(), self.0.frame());
            }
        }
    }

    impl FixtureStage {
        fn frame(&self) -> &'static [u8] {
            match self {
                Self::Setup => b"COCKPIT_FIXTURE_UNWIND_V1:dispatch:setup\n",
                Self::Git => b"COCKPIT_FIXTURE_UNWIND_V1:dispatch:git\n",
                Self::Invocation => b"COCKPIT_FIXTURE_UNWIND_V1:dispatch:invocation\n",
                Self::PositiveDispatchStatus => {
                    b"COCKPIT_FIXTURE_UNWIND_V1:dispatch:positive_dispatch_status\n"
                }
                Self::PositiveDispatchMarker => {
                    b"COCKPIT_FIXTURE_UNWIND_V1:dispatch:positive_dispatch_marker\n"
                }
                Self::PositiveReceipt => b"COCKPIT_FIXTURE_UNWIND_V1:dispatch:positive_receipt\n",
                Self::ForeignIdentity => b"COCKPIT_FIXTURE_UNWIND_V1:dispatch:foreign_identity\n",
                Self::UnwitnessedBranch => {
                    b"COCKPIT_FIXTURE_UNWIND_V1:dispatch:unwitnessed_branch\n"
                }
                Self::WrongGate => b"COCKPIT_FIXTURE_UNWIND_V1:dispatch:wrong_gate\n",
                Self::RegistrationDrift => {
                    b"COCKPIT_FIXTURE_UNWIND_V1:dispatch:registration_drift\n"
                }
                Self::ZeroSelection => b"COCKPIT_FIXTURE_UNWIND_V1:dispatch:zero_selection\n",
                Self::Oversize => b"COCKPIT_FIXTURE_UNWIND_V1:dispatch:oversize\n",
            }
        }
    }

    let mut fixture_phase = FixturePhase(FixtureStage::Setup);
    let temp = tempfile::tempdir().unwrap();
    let controller = temp.path().join("controller");
    let candidate = temp.path().join("candidate");
    fs::create_dir(&controller).unwrap();
    fs::create_dir(&candidate).unwrap();
    fixture_phase.0 = FixtureStage::Git;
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
    let id = "fixture_committed_exact";
    let target = "diagnostic";
    let write_manifest_with_link = |root: &Path,
                                    exact: Option<&str>,
                                    size: usize,
                                    gate_id: &str,
                                    linked_id: &str| {
        let manifest = root.join("tests/ci/repository_gate_manifest.json");
        let registrations = exact
            .into_iter()
            .map(|name| {
                serde_json::json!({
                    "id": id,
                    "package": "cockpit-release",
                    "nativePlatform": native.id(),
                    "targetKind": "integration_test",
                    "testTarget": target,
                    "exactTest": name,
                    "canonicalGate": linked_id,
                })
            })
            .collect::<Vec<_>>();
        let registry = serde_json::json!({
            "schemaVersion": 3,
            "gates": [{
                "id": gate_id,
                "category": "ci",
                "command": ["cargo", "test", "--locked", "--offline", "-p", "cockpit-release",
                    "--test", target, "--", "--exact", exact.unwrap_or("registered_selector")],
                "impactInputs": ["tests/**"],
                "nativeEvidence": [{"platform": native.id(), "reason": "synthetic native suite"}],
            }],
            "diagnosticCases": registrations,
        });
        fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        let mut bytes = serde_json::to_vec(&registry).unwrap();
        bytes.resize(size, b' ');
        fs::write(&manifest, bytes).unwrap();
    };
    let write_manifest = |root: &Path, exact: Option<&str>, size: usize| {
        write_manifest_with_link(root, exact, size, "ci_fixture", "ci_fixture");
    };
    let commit = |root: &Path, description: &str| {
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
                description,
            ],
        );
        git(root, &["rev-parse", "HEAD"]).trim().to_owned()
    };
    for root in [&controller, &candidate] {
        fs::create_dir_all(root.join(".github/workflows")).unwrap();
        fs::write(root.join(".github/workflows/verification-ci.yml"), WORKFLOW).unwrap();
    }
    let manifest_size = 360_193;
    write_manifest(&controller, Some("registered_selector"), manifest_size);
    let controller_sha = commit(&controller, "trusted controller");
    git(
        &candidate,
        &[
            "-c",
            "protocol.file.allow=always",
            "fetch",
            controller.to_str().unwrap(),
            &controller_sha,
        ],
    );
    git(&candidate, &["reset", "--mixed", "FETCH_HEAD"]);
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
        "registered_selector",
    )).unwrap();
    write_manifest(&candidate, Some("registered_selector"), manifest_size);
    let first_candidate = commit(&candidate, "registered selector before execution");
    git(
        &candidate,
        &["remote", "add", "origin", "https://github.com/fixture/repo"],
    );
    let branch = "refs/remotes/origin/fixture";
    git(&candidate, &["update-ref", branch, &first_candidate]);

    let invoke_case = |case_dir: &str, candidate_sha: &str, requested_id: &str, exact: &str| {
        let output_dir = temp.path().join(case_dir);
        fs::create_dir(&output_dir).unwrap();
        let marker = output_dir.join("step-output");
        fs::write(&marker, "").unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-verification-dispatch"));
        command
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
            .env("REQUEST_CASE", requested_id)
            .env("REQUEST_EXACT", exact)
            .env("GIT_INDEX_FILE", output_dir.join("wrong-index"))
            .env("GIT_DIR", output_dir.join("wrong-git-dir"))
            .env("GIT_WORK_TREE", output_dir.join("wrong-git-root"));
        let output =
            observed_positive_output(&mut command, (case_dir == "good").then_some("execute"))
                .unwrap();
        (output, output_dir, fs::read_to_string(marker).unwrap())
    };

    let invoke = |case_dir: &str, candidate_sha: &str, exact: &str| {
        invoke_case(case_dir, candidate_sha, id, exact)
    };

    fixture_phase.0 = FixtureStage::Invocation;
    let (good, good_dir, marker) = invoke("good", &first_candidate, "registered_selector");
    fixture_phase.0 = FixtureStage::PositiveDispatchStatus;
    assert!(
        good.status.success(),
        "stdout={:?}; stderr={:?}",
        String::from_utf8_lossy(&good.stdout),
        String::from_utf8_lossy(&good.stderr)
    );
    fixture_phase.0 = FixtureStage::PositiveDispatchMarker;
    assert_eq!(marker, "diagnostic_available=true\n");
    fixture_phase.0 = FixtureStage::PositiveReceipt;
    let diagnostic = good_dir.join("verification-ci-diagnostic.json");
    let data: serde_json::Value = serde_json::from_slice(&fs::read(&diagnostic).unwrap()).unwrap();
    assert_eq!(data["kind"], "verification_ci_diagnostic");
    assert_eq!(data["complete"], false);
    assert_eq!(data["sourceSha"], first_candidate);
    assert_eq!(data["candidateBranch"], branch);
    assert_eq!(data["exactTest"], "registered_selector");
    assert!(
        data["selectionDigest"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    assert_eq!(data["manifestBlob"].as_str().unwrap().len(), 40);
    assert_eq!(data["trustedGrantBlob"], data["manifestBlob"]);
    assert_eq!(data["trustedGrantManifestDigest"], data["manifestDigest"]);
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

    fixture_phase.0 = FixtureStage::ForeignIdentity;
    let (wrong, wrong_dir, marker) = invoke("foreign-sha", &"a".repeat(40), "registered_selector");
    assert!(!wrong.status.success());
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("checkout_source_not_exact_and_clean"));
    assert!(marker.is_empty() && !wrong_dir.join("verification-ci-diagnostic.json").exists());

    fixture_phase.0 = FixtureStage::UnwitnessedBranch;
    git(&candidate, &["update-ref", "-d", branch]);
    let (unbound, unbound_dir, marker) = invoke(
        "no-same-repo-witness",
        &first_candidate,
        "registered_selector",
    );
    assert!(!unbound.status.success());
    assert!(
        String::from_utf8_lossy(&unbound.stderr)
            .contains("candidate_not_in_same_repository_branch_history")
    );
    assert!(marker.is_empty() && !unbound_dir.join("verification-ci-diagnostic.json").exists());

    git(&candidate, &["update-ref", branch, &first_candidate]);
    fixture_phase.0 = FixtureStage::WrongGate;
    let (wrong_id, wrong_id_dir, marker) = invoke_case(
        "ordinary-gate-id",
        &first_candidate,
        "ci_fixture",
        "registered_selector",
    );
    assert!(!wrong_id.status.success());
    assert!(
        String::from_utf8_lossy(&wrong_id.stderr)
            .contains("committed_case_not_registered_or_scope_mismatched")
    );
    assert!(
        marker.is_empty()
            && !wrong_id_dir
                .join("verification-ci-diagnostic.json")
                .exists()
    );

    fixture_phase.0 = FixtureStage::RegistrationDrift;
    for (name, linked_id) in [
        ("stale-link", "ci_fixture"),
        ("moved-link", "ci_fixture_renamed"),
    ] {
        write_manifest_with_link(
            &candidate,
            Some("registered_selector"),
            manifest_size,
            "ci_fixture_renamed",
            linked_id,
        );
        let changed = commit(&candidate, name);
        git(&candidate, &["update-ref", branch, &changed]);
        let (refused, path, marker) = invoke(name, &changed, "registered_selector");
        assert!(!refused.status.success(), "{name}");
        assert!(
            String::from_utf8_lossy(&refused.stderr)
                .contains("committed_case_not_registered_or_scope_mismatched"),
            "{name}: {}",
            String::from_utf8_lossy(&refused.stderr)
        );
        assert!(marker.is_empty() && !path.join("verification-ci-diagnostic.json").exists());
    }

    fs::write(&tests, "#[test] fn revised_selector() {}\n").unwrap();
    write_manifest(&candidate, Some("revised_selector"), manifest_size);
    let revised = commit(&candidate, "modify exact registration");
    git(&candidate, &["update-ref", branch, &revised]);
    let (old, old_dir, marker) = invoke("old-selector", &revised, "registered_selector");
    assert!(!old.status.success());
    assert!(
        String::from_utf8_lossy(&old.stderr)
            .contains("committed_case_not_registered_or_scope_mismatched")
    );
    assert!(marker.is_empty() && !old_dir.join("verification-ci-diagnostic.json").exists());
    let (new, new_dir, marker) = invoke("revised-selector", &revised, "revised_selector");
    assert!(
        !new.status.success(),
        "candidate must not authorize revised case"
    );
    assert!(marker.is_empty() && !new_dir.join("verification-ci-diagnostic.json").exists());

    write_manifest(&candidate, None, manifest_size);
    let deleted = commit(&candidate, "delete exact registration");
    git(&candidate, &["update-ref", branch, &deleted]);
    let (gone, gone_dir, marker) = invoke("deleted-selector", &deleted, "registered_selector");
    assert!(!gone.status.success());
    assert!(marker.is_empty() && !gone_dir.join("verification-ci-diagnostic.json").exists());

    write_manifest(&candidate, Some("registered_selector"), manifest_size);
    fixture_phase.0 = FixtureStage::ZeroSelection;
    let zero_head = commit(
        &candidate,
        "restore registration without matching implementation",
    );
    git(&candidate, &["update-ref", branch, &zero_head]);
    let (zero, zero_dir, marker) = invoke("zero", &zero_head, "registered_selector");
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

    write_manifest(&candidate, Some("registered_selector"), 1024 * 1024 + 1);
    fixture_phase.0 = FixtureStage::Oversize;
    let oversize = commit(&candidate, "manifest beyond dedicated capture cap");
    git(&candidate, &["update-ref", branch, &oversize]);
    let (refused, refused_dir, marker) = invoke("oversize", &oversize, "registered_selector");
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("invalid_committed_manifest_size"));
    assert!(marker.is_empty() && !refused_dir.join("verification-ci-diagnostic.json").exists());
}
