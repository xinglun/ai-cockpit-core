#[path = "support/manifest_acceptance_reports.rs"]
mod manifest_acceptance_reports;
#[path = "support/manifest_native_diagnostics.rs"]
mod manifest_native_diagnostics;
#[path = "support/manifest_native_timeout.rs"]
mod manifest_native_timeout;

#[path = "support/manifest_native_retry.rs"]
mod manifest_native_retry;

use serde_json::{Value, json};
use std::fs;
use std::process::Command;

#[test]
fn prebuilt_runtime_checks_manifest_source_facts_in_original_order() {
    let fixture = tempfile::tempdir().unwrap();
    let manifest = fixture.path().join("manifest.json");
    let good = json!({
        "schemaVersion": 2,
        "profileOrder": ["light", "standard", "strict"],
        "gates": [
            {"id": "a", "command": ["nonexistent-source-fact-a"], "minimumProfile": "light", "impactInputs": ["**"]},
            {"id": "b", "command": ["nonexistent-source-fact-b"], "minimumProfile": "strict", "impactInputs": ["src/**"]}
        ]
    });
    let run = |source: &Value| {
        let bytes = serde_json::to_vec(source).unwrap();
        fs::write(&manifest, &bytes).unwrap();
        let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args([
                "__repository-gate-inventory",
                "source-assertions",
                "--manifest",
            ])
            .arg(&manifest)
            .env_clear()
            .env("PATH", "")
            .current_dir(fixture.path())
            .output()
            .unwrap();
        assert!(result.stdout.is_empty(), "{result:?}");
        assert_eq!(fs::read(&manifest).unwrap(), bytes);
        assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 1);
        result
    };
    let mut source = good.clone();
    source["schemaVersion"] = json!(999);
    source["profileOrder"] = json!(["strict"]);
    source["gates"][0]["id"] = json!("z");
    source["gates"][1]["id"] = json!("b");
    source["gates"][1]["command"] = source["gates"][0]["command"].clone();
    source["gates"][1]["minimumProfile"] = json!("unknown");
    source["gates"][1]["impactInputs"] = json!([]);
    for (failure, repair) in [
        ("unsupported gate manifest schemaVersion", "/schemaVersion"),
        (
            "manifest profileOrder must be light, standard, strict",
            "/profileOrder",
        ),
        ("gate IDs must be deterministic", "/gates/0/id"),
        ("duplicate gate command", "/gates/1/command"),
        (
            "gate minimumProfile must appear in profileOrder",
            "/gates/1/minimumProfile",
        ),
        (
            "each production gate needs an explicit impact input map",
            "/gates/1/impactInputs",
        ),
    ] {
        let report = run(&source);
        assert_eq!(report.status.code(), Some(1), "{report:?}");
        assert_eq!(String::from_utf8(report.stderr).unwrap().trim(), failure);
        *source.pointer_mut(repair).unwrap() = good.pointer(repair).unwrap().clone();
    }
    let report = run(&source);
    assert!(report.status.success(), "{report:?}");
    assert!(report.stderr.is_empty());
    source["gates"][1]["id"] = json!("a");
    let report = run(&source);
    assert_eq!(report.status.code(), Some(1), "{report:?}");
    assert_eq!(
        String::from_utf8(report.stderr).unwrap().trim(),
        "duplicate gate ID"
    );
}

#[test]
fn prebuilt_runtime_checks_coordination_listing_without_interpreters() {
    let fixture = tempfile::tempdir().unwrap();
    let manifest = fixture.path().join("manifest.json");
    let mut source: Value = serde_json::from_str(include_str!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .unwrap();
    let run = |source: &Value| {
        fs::write(&manifest, serde_json::to_vec(source).unwrap()).unwrap();
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args([
                "__repository-gate-inventory",
                "source-assertions",
                "--coordination-listing",
                "--manifest",
            ])
            .arg(&manifest)
            .env_clear()
            .env("PATH", "")
            .current_dir(fixture.path())
            .output()
            .unwrap()
    };
    let good = run(&source);
    assert!(good.status.success(), "{good:?}");
    let gate = source["gates"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|gate| gate["id"] == "conformance_cross_wi_coordination_processes")
        .unwrap();
    gate["category"] = json!("docs");
    let missing = run(&source);
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert_eq!(
        String::from_utf8(missing.stderr).unwrap().trim(),
        "coordination gate category drifted"
    );
}

#[test]
fn prebuilt_runtime_checks_discovered_manifest_coverage() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let manifest = root.join("manifest.json");
    let mut source: Value = serde_json::from_str(include_str!(
        "../../../tests/ci/repository_gate_manifest.json"
    ))
    .unwrap();
    let nested = root.join("tests/ci/nested");
    fs::create_dir_all(&nested).unwrap();
    fs::write(nested.join("sample_test.sh"), "").unwrap();
    let run = |source: &Value| {
        let bytes = serde_json::to_vec(source).unwrap();
        fs::write(&manifest, &bytes).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__repository-gate-inventory", "coverage", "--repo"])
            .arg(root)
            .arg("--manifest")
            .arg(&manifest)
            .env_clear()
            .env("PATH", "")
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_eq!(fs::read(&manifest).unwrap(), bytes);
        assert_eq!(fs::read(nested.join("sample_test.sh")).unwrap(), b"");
        output
    };
    let script = std::path::Path::new("tests")
        .join("ci")
        .join("nested")
        .join("sample_test.sh");
    let missing = run(&source);
    assert_eq!(missing.status.code(), Some(1), "{missing:?}");
    assert_eq!(
        String::from_utf8(missing.stderr).unwrap().trim(),
        format!("unregistered repository gates: [{:?}]", script.as_os_str())
    );
    source["gates"][0]["covers"] = json!([script]);
    let covered = run(&source);
    assert!(covered.status.success(), "{covered:?}");
    assert!(covered.stderr.is_empty(), "{covered:?}");
}

#[test]
fn prebuilt_runtime_writes_bound_list_report() {
    let fixture = tempfile::tempdir().unwrap();
    let manifest = fixture.path().join("manifest.json");
    let report = fixture.path().join("listed.json");
    let source = include_bytes!("../../../tests/ci/repository_gate_manifest.json");
    let run = |bytes: &[u8]| {
        fs::write(&manifest, bytes).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__repository-gate-inventory", "--manifest"])
            .arg(&manifest)
            .arg("--report")
            .arg(&report)
            .env_clear()
            .env("PATH", "")
            .current_dir(fixture.path())
            .output()
            .unwrap();
        let listed =
            serde_json::from_slice::<Value>(&fs::read(&report).unwrap_or_else(|error| {
                panic!("inventory produced no report: {error}; {output:?}")
            }))
            .unwrap();
        assert_eq!(fs::read(&manifest).unwrap(), bytes);
        (output, listed)
    };

    let mut registration: Value = serde_json::from_slice(source).unwrap();
    let required: Vec<_> = registration["gates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|gate| &gate["id"])
        .collect();
    let (output, listed) = run(source);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(listed["state"], "listed");
    assert!(listed["route"].get("selectedProfile").is_none());
    assert_eq!(listed["route"]["requiredGateIds"], json!(required));
    assert_eq!(
        listed["route"]["manifestDigest"],
        cockpit_core::Digest::sha256_bytes(source).to_string()
    );
    assert_eq!(listed["launchedGateIds"], json!([]));

    let gate = &mut registration["gates"][0];
    gate["dependsOn"] = json!([gate["id"]]);
    let (output, failed) = run(&serde_json::to_vec(&registration).unwrap());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(failed["state"], "failed");
    assert_eq!(
        failed["failureRoots"][0]["code"],
        "gate_runner_preflight_failed"
    );
    assert_eq!(failed["launchedGateIds"], json!([]));
    assert_eq!(failed["gates"], json!([]));
    assert!(
        failed["failureMessage"]
            .as_str()
            .unwrap()
            .contains("acyclic")
    );
}

#[test]
fn current_gate_commands_reject_removed_tier_options() {
    let fixture = manifest_native_retry::Fixture::new(json!([{
        "category":"ci","id":"focus","command":["git","--version"],"impactInputs":["Cargo.toml"]
    }]));
    let root = fixture.path();
    let runtime = env!("CARGO_BIN_EXE_ai-cockpit");
    for command in ["gate-plan", "local-gates"] {
        let help = Command::new(runtime)
            .args([command, "--help"])
            .output()
            .unwrap();
        assert!(help.status.success(), "{help:?}");
        assert!(
            !String::from_utf8_lossy(&help.stdout).contains("--profile"),
            "{command} still advertises retired tier"
        );
        let mut invoke = Command::new(runtime);
        invoke.current_dir(root).args([
            command,
            "--repo",
            ".",
            "--manifest",
            "tests/ci/repository_gate_manifest.json",
            "--profile",
            "strict",
        ]);
        if command == "local-gates" {
            invoke.args([
                "--route-receipt",
                "target/missing-route.json",
                "--impact-receipt",
                "target/missing-impact.json",
                "--report",
                "target/gates.json",
            ]);
        } else {
            invoke.args([
                "--validate-receipt",
                "--receipt",
                "target/missing-route.json",
            ]);
        }
        let output = invoke.output().unwrap();
        assert!(!output.status.success(), "{output:?}");
        assert!(
            [&output.stderr, &output.stdout]
                .into_iter()
                .any(|data| String::from_utf8_lossy(data)
                    .contains("unexpected argument '--profile'")),
            "failed for the wrong reason: {output:?}"
        );
    }
    assert!(!root.join("target/missing-route.json").exists());
}

#[test]
fn production_registration_accepts_only_tier_free_fields_in_the_current_schema() {
    let fixture = tempfile::tempdir().unwrap();
    let manifest = fixture.path().join("manifest.json");
    let source_repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut source: Value = serde_json::from_slice(
        &fs::read(source_repo.join("tests/ci/repository_gate_manifest.json")).unwrap(),
    )
    .unwrap();
    for key in [
        "pathProfiles",
        "profileOrder",
        "releaseOwnedPatterns",
        "stageFloors",
        "unknownProfile",
    ] {
        source.as_object_mut().unwrap().remove(key);
    }
    source["schemaVersion"] = json!(3);
    for gate in source["gates"].as_array_mut().unwrap() {
        gate.as_object_mut().unwrap().remove("minimumProfile");
    }
    let run = |value: &Value| {
        fs::write(&manifest, serde_json::to_vec(value).unwrap()).unwrap();
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args([
                "__repository-gate-inventory",
                "source-assertions",
                "--manifest",
            ])
            .arg(&manifest)
            .arg("--production-registration-repo")
            .arg(&source_repo)
            .env_clear()
            .env("PATH", "")
            .current_dir(fixture.path())
            .output()
            .unwrap()
    };
    let good = run(&source);
    assert!(good.status.success(), "{good:?}");
    for (key, value) in [
        ("pathProfiles", json!({})),
        ("profileOrder", json!([])),
        ("releaseOwnedPatterns", json!([])),
        ("stageFloors", json!({})),
        ("unknownProfile", json!("")),
    ] {
        let mut injected = source.clone();
        injected[key] = value;
        let bad = run(&injected);
        assert_eq!(bad.status.code(), Some(1), "{bad:?}");
        assert!(
            String::from_utf8_lossy(&bad.stderr).contains(key),
            "{bad:?}"
        );
    }
    let mut injected = source.clone();
    injected["gates"][0]["minimumProfile"] = json!("");
    let bad = run(&injected);
    assert_eq!(bad.status.code(), Some(1), "{bad:?}");
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("minimumProfile"),
        "{bad:?}"
    );
    let mut missing = source.clone();
    missing["gates"][0]["impactInputs"] = json!([]);
    let bad = run(&missing);
    assert_eq!(bad.status.code(), Some(1), "{bad:?}");
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("impact input map"),
        "{bad:?}"
    );
}

#[test]
fn prebuilt_runtime_checks_production_registration_without_interpreters() {
    let fixture = tempfile::tempdir().unwrap();
    let manifest = fixture.path().join("manifest.json");
    let source_repo = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let production = fs::read(source_repo.join("tests/ci/repository_gate_manifest.json")).unwrap();
    let run = |repo: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args([
                "__repository-gate-inventory",
                "source-assertions",
                "--manifest",
            ])
            .arg(&manifest)
            .arg("--production-registration-repo")
            .arg(repo)
            .env_clear()
            .env("PATH", "")
            .current_dir(fixture.path())
            .output()
            .unwrap()
    };
    fs::write(&manifest, &production).unwrap();
    let passed = run(&source_repo);
    assert!(passed.status.success(), "{passed:?}");

    for (gate_id, direct_source) in [
        (
            "ci_hci_dependency_cycle_admission",
            "crates/cockpit-repository/tests/collaboration_admission.rs",
        ),
        (
            "ci_hci_registration_head_scope",
            "crates/cockpit-repository/tests/collaboration_admission.rs",
        ),
        (
            "ci_hci_verified_no_change_development",
            "crates/cockpit-cli/tests/native_local_gate_dispatch.rs",
        ),
    ] {
        let mut missing: Value = serde_json::from_slice(&production).unwrap();
        let gate = missing["gates"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|gate| gate["id"] == gate_id)
            .unwrap();
        gate["impactInputs"]
            .as_array_mut()
            .unwrap()
            .retain(|input| input != direct_source);
        fs::write(&manifest, serde_json::to_vec(&missing).unwrap()).unwrap();
        let rejected = run(&source_repo);
        let message = String::from_utf8_lossy(&rejected.stderr);
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        let diagnostic = message
            .lines()
            .find_map(|line| serde_json::from_str::<Value>(line).ok())
            .unwrap_or_else(|| panic!("expected structured edit guidance: {message}"));
        assert_eq!(diagnostic["code"], "gate_test_source_impact_unregistered");
        assert_eq!(
            diagnostic["checkpoint"],
            "before_accepting_production_gate_registration"
        );
        assert_eq!(diagnostic["gateId"], gate_id);
        assert_eq!(diagnostic["rootCause"]["state"], "located");
        assert_eq!(
            diagnostic["rootCause"]["owner"],
            "production gate impact registration"
        );
        assert!(
            diagnostic["authoritySource"]
                .as_str()
                .unwrap()
                .contains(direct_source)
        );
        assert!(
            diagnostic["blockingFact"]
                .as_str()
                .unwrap()
                .contains(direct_source)
        );
        let action = diagnostic["nextAction"].as_str().unwrap();
        assert!(
            action.contains(direct_source)
                && action.contains("impactInputs")
                && action.contains("do not add a catch-all")
        );
        assert_eq!(diagnostic["verificationCommand"][2], "source-assertions");
    }

    let mut bad_target: Value = serde_json::from_slice(&production).unwrap();
    let gate = bad_target["gates"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|gate| gate["id"] == "ci_hci_dependency_cycle_admission")
        .unwrap();
    let target = gate["command"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|argument| *argument == "collaboration_admission")
        .unwrap();
    *target = json!("no_such_admission_target");
    fs::write(&manifest, serde_json::to_vec(&bad_target).unwrap()).unwrap();
    let rejected = run(&source_repo);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    let bad_target: Value = serde_json::from_slice(&rejected.stderr).unwrap();
    assert_eq!(bad_target["code"], "gate_cargo_target_source_unconfirmed");
    assert_eq!(bad_target["rootCause"]["state"], "not_located");
    assert_eq!(bad_target["evidenceCommand"][1], "metadata");

    for (admissible, expected) in [
        (true, "registered command drift: ci_repository_prechecks"),
        (
            false,
            "invalid candidate preflight registration for ci_repository_prechecks",
        ),
    ] {
        let mut drifted: Value = serde_json::from_slice(&production).unwrap();
        let precheck = drifted["gates"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|gate| gate["id"] == "ci_repository_prechecks")
            .unwrap();
        if admissible {
            *precheck["command"]
                .as_array_mut()
                .unwrap()
                .last_mut()
                .unwrap() = json!("fixture-command-drift");
        } else {
            precheck["command"] = json!(["git", "--version"]);
        }
        fs::write(&manifest, serde_json::to_vec(&drifted).unwrap()).unwrap();
        let rejected = run(&source_repo);
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains(expected),
            "expected {expected}: {rejected:?}"
        );
    }

    fs::write(&manifest, &production).unwrap();
    for relative in [
        ".github/workflows/ci.yml",
        "crates/cockpit-cli/src/dispatch/command_schema.rs",
        "crates/cockpit-cli/src/repository_gate_inventory/cli_workflow_legacy_shapes.tsv",
        "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/intake_proofs.rs",
        "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/native_gates.rs",
        "crates/cockpit-cli/examples/coordination_worktree_processes/acceptance.rs",
        "crates/cockpit-cli/examples/coordination_worktree_processes/current_interface_report.rs",
        "crates/cockpit-repository/src/archived_reopen.rs",
        "crates/cockpit-repository/src/lifecycle/finish_reopen_predecessor.rs",
        "tests/ci/development-check/src/main.rs",
    ] {
        let target = fixture.path().join(relative);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::copy(source_repo.join(relative), target).unwrap();
    }
    fn copy_cargo_structure(from: &std::path::Path, to: &std::path::Path) {
        for item in fs::read_dir(from).unwrap() {
            let item = item.unwrap();
            let path = item.path();
            let destination = to.join(item.file_name());
            let kind = item.file_type().unwrap();
            if kind.is_dir() && item.file_name() != "target" {
                fs::create_dir_all(&destination).unwrap();
                copy_cargo_structure(&path, &destination);
            } else if kind.is_file()
                && (item.file_name() == "Cargo.toml"
                    || path.extension().is_some_and(|ext| ext == "rs"))
            {
                fs::copy(&path, &destination).unwrap();
            }
        }
    }
    fs::copy(
        source_repo.join("Cargo.toml"),
        fixture.path().join("Cargo.toml"),
    )
    .unwrap();
    for dir in ["crates", "tests/ci"] {
        let destination = fixture.path().join(dir);
        fs::create_dir_all(&destination).unwrap();
        copy_cargo_structure(&source_repo.join(dir), &destination);
    }
    let workflow = fixture.path().join(".github/workflows/ci.yml");
    let text = fs::read_to_string(&workflow).unwrap().replace("\r\n", "\n");
    let scalar = "    if: always() && github.event_name != 'workflow_dispatch' && (github.event_name != 'pull_request' || !github.event.pull_request.draft || github.event.pull_request.base.ref != 'main')";
    let folded = "    if: >-\n      always() && github.event_name != 'workflow_dispatch' &&\n      (github.event_name != 'pull_request' || !github.event.pull_request.draft || github.event.pull_request.base.ref != 'main')";
    let equivalent = text.replacen(scalar, folded, 1);
    assert!(equivalent != text, "missing Windows aggregate condition");
    fs::write(&workflow, &equivalent).unwrap();
    let accepted = run(fixture.path());
    assert!(accepted.status.success(), "{accepted:?}");
    let obsolete_profile_condition = format!(
        "{scalar} && (needs.route.result != 'success' || needs.route.outputs.profile != 'light')"
    );
    for (source, replacement, reason) in [
        (
            scalar,
            obsolete_profile_condition.as_str(),
            "workflow expression differs at if",
        ),
        (
            "    needs: [route, platform-impact, windows-runtime-suites]",
            "    needs: [route, windows-runtime-suites]",
            "workflow dependencies differ",
        ),
        (
            "windows-check-result'\n",
            "windows-check-result || true'\n",
            "workflow value differs at run",
        ),
        (
            "        id: windows_suite_receipts\n",
            "        id: windows_suite_receipts\n        if: false\n",
            "required acceptance command can be skipped",
        ),
    ] {
        assert_eq!(
            text.matches(source).count(),
            1,
            "workflow mutation anchor must identify one field for: {reason}"
        );
        let changed = text.replacen(source, replacement, 1);
        fs::write(&workflow, &changed).unwrap();
        let rejected = run(fixture.path());
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains(reason),
            "{rejected:?}"
        );
    }

    let changed = text.replace(
        r#"exec "$GITHUB_WORKSPACE/$IMPACT_RUNTIME" __development-impact"#,
        r#"exec "$GITHUB_WORKSPACE/$IMPACT_RUNTIME" --help"#,
    );
    assert!(changed != text, "missing development-impact invocation");
    fs::write(&workflow, changed).unwrap();
    let rejected = run(fixture.path());
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("__development-impact"));

    let (before, quality) = text.split_once("  quality:\n").unwrap();
    let (quality, after) = quality.split_once("\n  windows-runtime-suites:\n").unwrap();
    let changed = quality.replace("fetch-depth: 0", "fetch-depth: 1");
    assert!(changed != quality, "missing quality checkout history");
    fs::write(
        &workflow,
        format!("{before}  quality:\n{changed}\n  windows-runtime-suites:\n{after}"),
    )
    .unwrap();
    let rejected = run(fixture.path());
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr)
            .contains("quality job must retain complete current-repository route history")
    );
}
