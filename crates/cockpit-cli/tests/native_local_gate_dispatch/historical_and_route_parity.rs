use super::*;

#[test]
fn reference_inventory_missing_repository_is_not_corpus_absence() {
    let sandbox = tempfile::tempdir().expect("isolated repository fixture");
    let missing = sandbox.path().join("nonexistent");
    let native = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__reference-inventory", "optional", "--repo"])
        .arg(&missing)
        .output()
        .expect("run native reference inventory");
    assert_eq!(native.status.code(), Some(1), "{native:?}");
    assert!(native.stdout.is_empty(), "{native:?}");
    assert!(
        String::from_utf8_lossy(&native.stderr).contains("reference inventory repository"),
        "{native:?}"
    );
}

#[test]
fn historical_gate_applicability_reports_real_absence_and_rejects_incomplete_corpus() {
    let root = fixture("", "", "Cargo.toml");
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let production: Value = serde_json::from_slice(
        &fs::read(source.join("tests/ci/repository_gate_manifest.json")).unwrap(),
    )
    .unwrap();
    let id = "conformance_reference_file_inventory";
    let mut gate = production["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gate| gate["id"] == id)
        .unwrap()
        .clone();
    gate["dependsOn"] = json!([]);
    gate["impactInputs"] = json!(["**"]);
    let definition = json!({"schemaVersion": production["schemaVersion"], "gates": [gate]});
    fs::write(&manifest, serde_json::to_vec(&definition).unwrap()).unwrap();
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);

    for (label, expected_exit, expected_gate_exit, expected_state) in [
        ("absent", 0, 3, "not_applicable"),
        ("partial", 1, 1, "failed"),
        ("corrupt", 1, 1, "failed"),
    ] {
        let inputs = root.path().join("tests/conformance");
        if label == "partial" {
            fs::create_dir_all(&inputs).unwrap();
            fs::write(
                inputs.join("reference-source.lock"),
                "corrupt fixture lock\n",
            )
            .unwrap();
        }
        if label == "corrupt" {
            fs::write(inputs.join("v1-reference.lock"), "corrupt fixture lock\n").unwrap();
        }
        if label != "absent" {
            git(root.path(), &["add", "-f", "tests/conformance"]);
            git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);
        }
        let (output, _, report) =
            run_rust_local_gates_with_tools(&root, label, "HEAD~1", &manifest, 30, &[], None);
        assert_eq!(
            output.status.code(),
            Some(expected_exit),
            "{output:?} {report}"
        );
        assert_eq!(report["launchedGateIds"], json!([id]));
        let recorded = &report["gates"][0];
        assert_eq!(recorded["command"], definition["gates"][0]["command"]);
        assert_eq!(recorded["exitCode"], expected_gate_exit);
        assert_eq!(recorded["state"], expected_state);
        if label == "absent" {
            assert_eq!(recorded["coverageClaimed"], false);
            assert_eq!(recorded["historicalEvaluation"]["state"], "unavailable");
        } else {
            assert_ne!(recorded["coverageClaimed"], true);
            let diagnostic = fs::read(
                root.path()
                    .join(recorded["diagnosticPath"].as_str().unwrap()),
            )
            .unwrap();
            if label == "partial" {
                let details: Value = serde_json::from_slice(&diagnostic).unwrap();
                assert_eq!(
                    details["missingInputs"],
                    json!(["tests/conformance/v1-reference.lock"])
                );
                assert_eq!(details["coverageClaimed"], false);
            } else {
                assert!(
                    String::from_utf8_lossy(&diagnostic)
                        .contains("No source-comparison coverage is asserted")
                );
            }
        }
        eprintln!(
            "{label}: runner exit {expected_exit}, gate exit {expected_gate_exit}, {expected_state}"
        );
    }
}

#[test]
fn clean_source_reference_inventory_preserves_legacy_outcomes() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let source_manifest: Value = serde_json::from_slice(
        &fs::read(source.join("tests/ci/repository_gate_manifest.json")).expect("source manifest"),
    )
    .expect("source manifest JSON");
    let gate = source_manifest["gates"]
        .as_array()
        .expect("source gates")
        .iter()
        .find(|gate| gate["id"] == "conformance_reference_file_inventory")
        .expect("reference inventory gate");
    assert_eq!(
        gate["command"],
        json!([
            "cargo",
            "run",
            "--locked",
            "--offline",
            "--quiet",
            "-p",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--",
            "__reference-inventory",
            "optional"
        ])
    );

    for (mode, lock_count, unsafe_input) in [
        ("optional", 0, false),
        ("optional", 1, false),
        ("optional", 2, false),
        ("required", 0, false),
        ("required", 1, false),
        ("required", 2, false),
        ("optional", 0, true),
    ] {
        let root = tempfile::tempdir().expect("inventory fixture");
        let conformance = root.path().join("tests/conformance");
        fs::create_dir_all(&conformance).expect("conformance directory");
        let locks = ["reference-source.lock", "v1-reference.lock"];
        for name in locks.into_iter().take(lock_count) {
            fs::write(conformance.join(name), "ordinary test input\n").expect("write lock");
        }
        if unsafe_input {
            fs::create_dir(conformance.join(locks[0])).expect("non-regular corpus input");
        }

        let command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .current_dir(root.path())
            .args(["__reference-inventory", mode])
            .output()
            .expect("native inventory command");
        let unavailable = mode == "optional" && lock_count == 0 && !unsafe_input;
        assert_eq!(
            command.status.code(),
            Some(if unavailable { 3 } else { 1 }),
            "{mode}, {lock_count} locks, unsafe={unsafe_input}: {command:?}"
        );
        if lock_count == 2 {
            assert!(command.stdout.is_empty());
            assert_eq!(
                String::from_utf8(command.stderr).expect("inventory diagnostic UTF-8"),
                concat!(
                    "BLOCKED: the historical external-reference inventory was intentionally omitted from this clean source copy.\n",
                    "No source-comparison coverage is asserted. Configure and review a permitted, non-company reference corpus before re-enabling this gate.\n"
                )
            );
        } else {
            assert!(command.stderr.is_empty());
            let receipt: Value = serde_json::from_slice(&command.stdout).expect("inventory JSON");
            assert_eq!(receipt["coverageClaimed"], false);
            assert_eq!(receipt["mode"], mode);
            assert_eq!(
                receipt["state"],
                if unavailable { "unavailable" } else { "failed" }
            );
            let reason = match (unavailable, unsafe_input) {
                (true, _) => "optional_historical_corpus_not_configured",
                (_, true) => "historical_corpus_unreadable",
                _ => "historical_corpus_required_or_incomplete",
            };
            assert_eq!(receipt["reason"], reason);
            if unsafe_input {
                assert_eq!(
                    receipt["detail"],
                    "unsafe corpus file: tests/conformance/reference-source.lock"
                );
                assert!(receipt.get("missingInputs").is_none());
            } else {
                let missing: Vec<_> = locks
                    .iter()
                    .skip(lock_count)
                    .map(|name| format!("tests/conformance/{name}"))
                    .collect();
                assert_eq!(receipt["missingInputs"], json!(missing));
            }
        }
    }
}

#[test]
fn historical_applicability_shared_public_source_missing_history_reports_match_local_runner() {
    let tasks = [
        "normal-completion",
        "verified-pending-human-decision",
        "scope-exceeded",
        "evidence-expired-or-identity-mismatch",
        "test-weakening-signal",
        "unverified-scope",
        "historical-closed-task",
    ];
    for (mode, configured, expected_state, gate_exit, runner_exit) in [
        ("optional", false, "not_applicable", 3, 0),
        ("required", false, "failed", 1, 1),
        ("optional", true, "not_applicable", 3, 0),
        ("required", true, "failed", 1, 1),
    ] {
        let root = fixture_with_optional_gate("", "", "Cargo.toml", true);
        let config = ".ai/evaluation/cognitive-benefit-cases.json";
        let expected_missing = if configured {
            let config_file = root.path().join(config);
            fs::create_dir_all(config_file.parent().expect("config parent"))
                .expect("isolated case configuration directory");
            let cases = tasks.iter().enumerate().rev().map(|(index, task)| {
                json!({"task": task, "workItemId": format!("WI-SYNTHETIC-{index}")})
            }).collect::<Vec<_>>();
            fs::write(
                config_file,
                json!({"schemaVersion": 1, "cases": cases}).to_string(),
            )
            .expect("write synthetic case selectors");
            git(root.path(), &["add", "-f", config]);
            json!(
                tasks
                    .iter()
                    .enumerate()
                    .flat_map(|(index, _)| {
                        ["outcome", "contract"].map(move |kind| {
                            format!(".ai/work-items/archive/WI-SYNTHETIC-{index}.{kind}.json")
                        })
                    })
                    .collect::<Vec<_>>()
            )
        } else {
            json!([config])
        };
        let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
        let mut definition: Value =
            serde_json::from_slice(&fs::read(&manifest).expect("fixture manifest"))
                .expect("manifest JSON");
        definition["gates"][0]["command"][11] = json!(mode);
        definition["gates"]
            .as_array_mut()
            .expect("gate definitions")
            .truncate(1);
        fs::write(
            &manifest,
            serde_json::to_vec_pretty(&definition).expect("encode manifest"),
        )
        .expect("write fixture manifest");
        git(
            root.path(),
            &["add", "tests/ci/repository_gate_manifest.json"],
        );
        git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);

        let (old, _, old_report) = run_development(&root, "legacy", false, 30);
        let (new, _, new_report) = run_rust_local_gates_with_tools(
            &root,
            "native",
            "HEAD~1",
            &manifest,
            30,
            &["dd", "mkdir", "sleep", "tr"],
            None,
        );
        assert_eq!(old.status.code(), Some(runner_exit), "{old:?}");
        assert_eq!(new.status.code(), old.status.code(), "{new:?}");
        let order = json!(["evaluation_cognitive_benefit"]);
        assert_eq!(old_report["executionOrder"], order);
        assert_eq!(new_report["executionOrder"], order);
        assert_eq!(new_report["launchedGateIds"], order);
        assert_eq!(gate_facts(&new_report), gate_facts(&old_report));
        let old_gate = &old_report["gates"][0];
        let new_gate = &new_report["gates"][0];
        assert_eq!(new_gate["state"], expected_state);
        assert_eq!(new_gate["exitCode"], gate_exit);
        let check_missing = |details: &Value| {
            assert_eq!(details["coverageClaimed"], false);
            assert_eq!(details["missingInputs"], expected_missing);
        };
        if mode == "optional" {
            assert_eq!(new_gate["coverageClaimed"], false);
            assert_eq!(
                new_gate["historicalEvaluation"],
                old_gate["historicalEvaluation"]
            );
            check_missing(&new_gate["historicalEvaluation"]);
        } else {
            let read_diagnostic = |gate: &Value| {
                let path = gate["diagnosticPath"]
                    .as_str()
                    .expect("failure diagnostic path");
                fs::read(root.path().join(path)).expect("read missing-input diagnostic")
            };
            let diagnostic = read_diagnostic(new_gate);
            assert_eq!(diagnostic, read_diagnostic(old_gate));
            let details: Value = serde_json::from_slice(&diagnostic).expect("diagnostic JSON");
            assert_eq!(details["state"], "failed");
            assert_eq!(
                details["reason"],
                "historical_corpus_required_or_incomplete"
            );
            check_missing(&details);
        }
        eprintln!("{mode}: runner exit {runner_exit}, gate exit {gate_exit}, {expected_state}");
    }
}

#[test]
fn historical_applicability_shared_malformed_config_and_partial_corrupt_history_fail_in_both_local_runners()
 {
    let tasks = [
        "normal-completion",
        "verified-pending-human-decision",
        "scope-exceeded",
        "evidence-expired-or-identity-mismatch",
        "test-weakening-signal",
        "unverified-scope",
        "historical-closed-task",
    ];
    for scenario in ["malformed-config", "partial-archive", "symlink-parent"] {
        let root = fixture_with_optional_gate("", "", "Cargo.toml", true);
        let config = ".ai/evaluation/cognitive-benefit-cases.json";
        let config_file = root.path().join(config);
        match scenario {
            "malformed-config" => {
                fs::create_dir_all(config_file.parent().expect("config parent"))
                    .expect("isolated synthetic configuration directory");
                fs::write(&config_file, "not-json\n")
                    .expect("write malformed synthetic configuration");
                git(root.path(), &["add", "-f", config]);
            }
            "partial-archive" => {
                fs::create_dir_all(config_file.parent().expect("config parent"))
                    .expect("isolated synthetic configuration directory");
                let cases = tasks
                    .iter()
                    .enumerate()
                    .map(|(index, task)| {
                        json!({
                            "task": task,
                            "workItemId": format!("WI-SYNTHETIC-GATE-{index}")
                        })
                    })
                    .collect::<Vec<_>>();
                fs::write(
                    &config_file,
                    json!({"schemaVersion": 1, "cases": cases}).to_string(),
                )
                .expect("write synthetic selectors");
                let archive = root
                    .path()
                    .join(".ai/work-items/archive/WI-SYNTHETIC-GATE-0.outcome.json");
                fs::create_dir_all(archive.parent().expect("synthetic archive parent"))
                    .expect("create synthetic archive directory");
                fs::write(&archive, "corrupt synthetic archive\n")
                    .expect("write invalid synthetic archive input");
                git(
                    root.path(),
                    &[
                        "add",
                        "-f",
                        config,
                        ".ai/work-items/archive/WI-SYNTHETIC-GATE-0.outcome.json",
                    ],
                );
            }
            "symlink-parent" => {
                fs::create_dir(root.path().join("outside"))
                    .expect("create empty synthetic directory");
                std::os::unix::fs::symlink(root.path().join("outside"), root.path().join(".ai"))
                    .expect("create synthetic symlink parent");
                git(root.path(), &["add", "-f", ".ai"]);
            }
            _ => unreachable!(),
        }
        let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
        let mut definition: Value =
            serde_json::from_slice(&fs::read(&manifest).expect("fixture manifest"))
                .expect("manifest JSON");
        definition["gates"]
            .as_array_mut()
            .expect("gate definitions")
            .truncate(1);
        definition["gates"][0]["impactInputs"] = json!(["**"]);
        fs::write(
            &manifest,
            serde_json::to_vec_pretty(&definition).expect("encode manifest"),
        )
        .expect("write synthetic gate manifest");
        git(
            root.path(),
            &["add", "tests/ci/repository_gate_manifest.json"],
        );
        git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);

        let (legacy, _, legacy_report) = run_development(&root, "legacy", false, 30);
        let (native, _, native_report) = run_rust_local_gates_with_tools(
            &root,
            "native",
            "HEAD~1",
            &manifest,
            30,
            &["dd", "mkdir", "sleep", "tr"],
            None,
        );
        assert_eq!(legacy.status.code(), Some(1), "{legacy:?}");
        assert_eq!(native.status.code(), legacy.status.code(), "{native:?}");
        assert_eq!(
            legacy_report["executionOrder"],
            json!(["evaluation_cognitive_benefit"])
        );
        assert_eq!(
            native_report["executionOrder"],
            legacy_report["executionOrder"]
        );
        assert_eq!(
            native_report["launchedGateIds"],
            json!(["evaluation_cognitive_benefit"])
        );
        let native_facts = gate_facts(&native_report);
        let legacy_facts = gate_facts(&legacy_report);
        if native_facts != legacy_facts {
            let field = if native_facts.len() != legacy_facts.len() {
                "gateCount"
            } else {
                native_facts
                    .iter()
                    .zip(&legacy_facts)
                    .find_map(|(native, legacy)| {
                        native
                            .as_object()?
                            .keys()
                            .find(|key| native[*key] != legacy[*key])
                    })
                    .map_or("unknownField", String::as_str)
            };
            use std::io::Write;
            let _ = writeln!(
                std::io::stderr().lock(),
                "COCKPIT_CASE_STEP:history_parity:{scenario}/{field}:in:0"
            );
        }
        assert_eq!(native_facts, legacy_facts);
        let legacy_gate = &legacy_report["gates"][0];
        let native_gate = &native_report["gates"][0];
        assert_eq!(native_gate["state"], "failed");
        assert_eq!(native_gate["exitCode"], 1);
        assert_ne!(native_gate["coverageClaimed"], json!(true));
        assert!(native_gate["notApplicableReason"].is_null());
        let read_diagnostic = |gate: &Value| {
            let path = gate["diagnosticPath"]
                .as_str()
                .expect("failure diagnostic path");
            fs::read(root.path().join(path)).expect("read synthetic diagnostic")
        };
        let old_diagnostic = read_diagnostic(legacy_gate);
        let new_diagnostic = read_diagnostic(native_gate);
        assert_eq!(new_diagnostic, old_diagnostic);
        let details: Value = serde_json::from_slice(&new_diagnostic).expect("diagnostic JSON");
        assert_eq!(details["state"], "failed");
        assert_eq!(details["coverageClaimed"], false);
        assert_eq!(
            details["reason"],
            if scenario == "partial-archive" {
                "historical_corpus_required_or_incomplete"
            } else {
                "historical_corpus_unreadable"
            }
        );
        if scenario == "partial-archive" {
            assert_eq!(
                details["missingInputs"]
                    .as_array()
                    .expect("missing archive paths")
                    .len(),
                13
            );
        }
    }
}

#[test]
fn historical_applicability_shared_retains_corpus_and_receipt_boundaries() {
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let root = tempfile::tempdir().expect("isolated historical corpus");
    let config_path = ".ai/evaluation/cognitive-benefit-cases.json";
    let config = root.path().join(config_path);
    let evaluator = |mode: &str| {
        Command::new(binary)
            .args(["__historical-cognitive-benefit", mode, "--repo"])
            .arg(root.path())
            .output()
            .expect("run cognitive benefit evaluator")
    };
    assert!(!config.exists());
    let expected = json!({
        "schemaVersion": 1, "mode": "optional", "evaluation": "cognitive-benefit",
        "state": "unavailable", "reason": "optional_historical_corpus_not_configured",
        "coverageClaimed": false, "missingInputs": [config_path],
    });
    let baseline = evaluator("optional");
    assert_eq!(baseline.status.code(), Some(3));
    assert!(baseline.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&baseline.stdout).unwrap(),
        expected
    );
    let gate = json!({
        "id": "evaluation_cognitive_benefit", "category": "evaluation", "minimumProfile": "light",
        "command": ["cargo", "run", "--locked", "--offline", "--quiet", "-p", "cockpit-cli",
            "--bin", "ai-cockpit", "--", "__historical-cognitive-benefit", "optional"]
    });
    let verify = |gate: &Value, code: i32, reported: &Value, stderr: &str| {
        let mut child = Command::new(binary)
            .args(["__verify-historical-unavailable", "--repo"])
            .arg(root.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start independent historical receipt verification");
        serde_json::to_writer(
            child.stdin.take().unwrap(),
            &json!({"gate":gate,"exitCode":code,"stdout":reported.to_string(),"stderr":stderr}),
        )
        .expect("send captured output");
        let output = child.wait_with_output().expect("verify historical receipt");
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    assert_eq!(
        verify(&gate, 3, &expected, ""),
        json!({
            "state": "not_applicable", "notApplicableReason": "optional_historical_corpus_not_configured",
            "coverageClaimed": false, "historicalEvaluation": expected,
        })
    );
    for (field, value) in [
        ("id", json!("workspace_package_tests")),
        ("command", json!(["echo", "wrong"])),
    ] {
        let mut modified = gate.clone();
        modified[field] = value;
        assert!(verify(&modified, 3, &expected, "").is_null());
    }
    let mut required = gate.clone();
    required["command"][11] = json!("required");
    assert!(verify(&required, 3, &expected, "").is_null());
    for (field, value) in [("coverageClaimed", json!(true)), ("extra", json!(true))] {
        let mut modified = expected.clone();
        modified[field] = value;
        assert!(verify(&gate, 3, &modified, "").is_null());
    }
    assert!(verify(&gate, 3, &json!({"state":"unavailable"}), "").is_null());
    assert!(verify(&gate, 1, &expected, "").is_null());
    assert!(verify(&gate, 3, &expected, "warning").is_null());

    for (id, evaluation, missing) in [
        (
            "conformance_historical_coordination_compatibility",
            "coordination-compatibility",
            &["target/legacy-runtime/release/ai-cockpit"][..],
        ),
        (
            "conformance_evidence_stage_runtime_compatibility",
            "evidence-stage-compatibility",
            &[
                "target/evidence-stage-predecessor/ai-cockpit",
                "target/evidence-stage-predecessor/provenance.json",
            ][..],
        ),
    ] {
        let command = json!({
            "id": id, "category": "conformance", "minimumProfile": "standard",
            "command": ["cargo", "run", "--locked", "--offline", "--quiet", "-p", "cockpit-cli",
                "--bin", "ai-cockpit", "--", "__historical-compatibility", evaluation, "optional"]
        });
        let receipt = json!({
            "schemaVersion": 1, "mode": "optional", "evaluation": evaluation,
            "state": "unavailable", "reason": "optional_historical_corpus_not_configured",
            "coverageClaimed": false, "missingInputs": missing,
        });
        assert_eq!(
            verify(&command, 3, &receipt, ""),
            json!({
                "state": "not_applicable", "notApplicableReason": "optional_historical_corpus_not_configured",
                "coverageClaimed": false, "historicalEvaluation": receipt,
            })
        );
        let present = root.path().join(missing[0]);
        fs::create_dir_all(present.parent().expect("frozen comparison input parent")).unwrap();
        fs::write(present, "synthetic present input").unwrap();
        assert!(verify(&command, 3, &receipt, "").is_null());
    }

    fs::create_dir_all(config.parent().expect("configuration parent"))
        .expect("create isolated case configuration directory");
    let tasks = [
        "normal-completion",
        "verified-pending-human-decision",
        "scope-exceeded",
        "evidence-expired-or-identity-mismatch",
        "test-weakening-signal",
        "unverified-scope",
        "historical-closed-task",
    ];
    for cases in [
        json!([{"task":tasks[0],"workItemId":"WI-SYNTHETIC-0"}]),
        json!(tasks.iter().enumerate().map(|(i,task)| json!({
            "task":task, "workItemId": if i==1 {"../escape".into()} else {format!("WI-SYNTHETIC-{i}")}
        })).collect::<Vec<_>>()),
    ] {
        fs::write(&config, json!({"schemaVersion": 1, "cases": cases}).to_string())
            .expect("write invalid case selectors");
        let output = evaluator("optional");
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let diagnostic: Value = serde_json::from_slice(&output.stdout).expect("rejection JSON");
        assert_eq!(diagnostic["state"], "failed");
        assert_eq!(diagnostic["reason"], "historical_corpus_unreadable");
        assert_eq!(diagnostic["coverageClaimed"], false);
    }

    let cases = tasks
        .iter()
        .enumerate()
        .map(|(i, task)| {
            json!({
                "task":task,"workItemId":format!("WI-SYNTHETIC-{i}")
            })
        })
        .collect::<Vec<_>>();
    fs::write(
        &config,
        json!({"schemaVersion":1,"cases":cases}).to_string(),
    )
    .unwrap();
    let archive = root.path().join(".ai/work-items/archive");
    fs::create_dir_all(&archive).unwrap();
    for i in 0..tasks.len() {
        for kind in ["contract", "outcome"] {
            fs::write(
                archive.join(format!("WI-SYNTHETIC-{i}.{kind}.json")),
                "corrupt fixture",
            )
            .unwrap();
        }
    }
    fs::write(archive.join("WI-SYNTHETIC-0.outcome.json"), "{}").unwrap();
    let strict = root.path().join("target/release/ai-cockpit");
    fs::create_dir_all(strict.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(binary, strict).unwrap();
    let corrupt = evaluator("optional");
    assert_eq!(corrupt.status.code(), Some(1), "{corrupt:?}");
    assert!(corrupt.stdout.is_empty(), "{corrupt:?}");
    assert!(
        String::from_utf8_lossy(&corrupt.stderr)
            .contains("WI-SYNTHETIC-0.outcome.json is not an OutcomeV2/task report pair"),
        "{corrupt:?}"
    );
    assert!(verify(&gate, 3, &expected, "").is_null());
}

#[test]
fn historical_applicability_shared_native_cli_rejects_invalid_arguments_before_io() {
    for arguments in [
        &["__historical-cognitive-benefit"][..],
        &[
            "__historical-compatibility",
            "coordination-compatibility",
            "optional",
        ][..],
        &["__historical-cognitive-benefit", "ordinary-invalid-mode"][..],
        &[
            "__historical-cognitive-benefit",
            "optional",
            "--ordinary-invalid-option",
        ][..],
    ] {
        let repo = tempfile::tempdir().expect("empty parser fixture");
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(arguments)
            .args(["--repo"])
            .arg(repo.path())
            .output()
            .expect("launch historical evaluation argument parser");
        assert_eq!(output.status.code(), Some(2), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(repo.path().read_dir().unwrap().next().is_none());
    }
}

#[test]
fn local_and_hosted_development_preserve_optional_gate_and_dependency_results() {
    let root = fixture_with_optional_gate(
        "printf 'unused\\n'",
        "printf 'dependent must not launch\\n'",
        "Cargo.toml",
        true,
    );
    let (hosted_output, hosted_result, hosted_report) = run_development(&root, "hosted", false, 30);
    let hosted_receipts = gate_receipts(&root, "hosted", &hosted_report);
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let (native_output, native_result, native_report) =
        run_rust_local_gates(&root, "native", "HEAD~1", &manifest, 30, None);
    let native_receipts = gate_receipts(&root, "native", &native_report);
    assert_native_capture_storage(&root, true);
    assert!(!hosted_output.status.success());
    assert!(!native_output.status.success());
    assert_eq!(native_output.status.code(), hosted_output.status.code());
    assert_eq!(native_output.stderr, hosted_output.stderr);
    let native_stdout = last_json_line(&native_output.stdout);
    let hosted_stdout: Value =
        serde_json::from_slice(&hosted_output.stdout).expect("hosted summary JSON");
    assert_eq!(
        without_gate_report_path(native_stdout),
        without_gate_report_path(native_result.clone())
    );
    assert_eq!(native_result["passed"], hosted_result["passed"]);
    assert_eq!(native_result["passed"], false);
    assert_eq!(
        native_result["impactMode"],
        hosted_report["route"]["impactMode"]
    );
    assert_eq!(
        native_result["selectedGateIds"],
        hosted_report["executionOrder"]
    );
    assert!(native_result["diagnostic"].as_str().is_some());
    assert_eq!(hosted_stdout["passed"], native_result["passed"]);
    assert_eq!(
        without_gate_report_path(native_report.clone()),
        without_gate_report_path(hosted_report.clone())
    );
    assert_eq!(native_report["state"], hosted_report["state"]);
    assert_eq!(gate_facts(&native_report), gate_facts(&hosted_report));
    assert_eq!(native_report["gates"][0]["state"], "not_applicable");
    assert_eq!(native_report["gates"][0]["coverageClaimed"], false);
    assert_eq!(native_report["gates"][1]["state"], "blocked");
    assert_eq!(
        native_report["gates"][1]["blockedBy"][0],
        "evaluation_cognitive_benefit"
    );
    assert_eq!(
        without_route_digest_values(native_receipts),
        without_route_digest_values(hosted_receipts)
    );
}

#[test]
fn local_and_hosted_development_preserve_timeout_and_cleanup() {
    let (root, _fixture_tools, _) = native_dispatch_fixture(
        &["supervised-worker-empty-marker", "2000"],
        &["output", "dependent must not launch", "0"],
        "Cargo.toml",
    );
    let (hosted_output, _, hosted_report) = run_development(&root, "hosted", false, 1);
    let hosted_receipts = gate_receipts(&root, "hosted", &hosted_report);
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let (native_output, native_result, native_report) =
        run_rust_local_gates(&root, "native", "HEAD~1", &manifest, 1, None);
    let native_receipts = gate_receipts(&root, "native", &native_report);
    assert_native_capture_storage(&root, true);
    assert!(!hosted_output.status.success());
    assert!(!native_output.status.success());
    assert_eq!(native_output.status.code(), hosted_output.status.code());
    assert_eq!(native_output.stderr, hosted_output.stderr);
    assert_eq!(
        without_gate_report_path(last_json_line(&native_output.stdout)),
        without_gate_report_path(native_result.clone())
    );
    assert_eq!(native_result["passed"], false);
    assert_eq!(native_result["gateReportState"], "failed");
    assert!(native_result["diagnostic"].as_str().is_some());
    assert_eq!(
        without_gate_report_path(native_report.clone()),
        without_gate_report_path(hosted_report.clone())
    );
    assert_eq!(hosted_report["state"], "failed");
    assert_eq!(hosted_report["gates"][0]["timedOut"], true);
    assert_eq!(hosted_report["gates"][0]["failureCode"], "gate_timeout");
    assert_eq!(hosted_report["gates"][1]["state"], "blocked");
    assert_eq!(gate_facts(&native_report), gate_facts(&hosted_report));
    assert_eq!(
        without_route_digest_values(native_receipts),
        without_route_digest_values(hosted_receipts)
    );
    if let Some(relative) = hosted_report["gates"][0]["diagnosticPath"].as_str() {
        assert_eq!(
            fs::read(root.path().join(relative)).expect("hosted timeout diagnostic"),
            fs::read(
                root.path().join(
                    native_report["gates"][0]["diagnosticPath"]
                        .as_str()
                        .expect("native timeout diagnostic path"),
                ),
            )
            .expect("native timeout diagnostic")
        );
    }
    std::thread::sleep(std::time::Duration::from_millis(2200));
    assert!(!root.path().join("target/gate-too-late").exists());
}

#[test]
fn native_local_subsecond_timeout_blocks_dependents_and_cleans_up() {
    let (root, _fixture_tools, _) = native_dispatch_fixture(
        &["subsecond-worker"],
        &[
            "write",
            "target/dependent-started",
            "dependent must not launch",
        ],
        "Cargo.toml",
    );
    let tools = local_gate_tool_path(&root, &[]);
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let route = root.path().join("target/subsecond-route.json");
    let impact = root.path().join("target/subsecond-impact.json");
    let planned = Command::new(binary)
        .args(["gate-plan", "--repo"])
        .arg(root.path())
        .arg("--manifest")
        .arg(&manifest)
        .args(["--base", "HEAD~1", "--stage", "pre_ci", "--receipt"])
        .arg(&route)
        .output()
        .unwrap();
    assert!(planned.status.success(), "{planned:?}");
    let selected = Command::new(binary)
        .args(["impact-plan", "--repo"])
        .arg(root.path())
        .arg("--manifest")
        .arg(&manifest)
        .arg("--route-receipt")
        .arg(&route)
        .arg("--receipt")
        .arg(&impact)
        .output()
        .unwrap();
    assert!(selected.status.success(), "{selected:?}");
    for (label, seconds, expected) in [
        ("short", "0.25", 1),
        ("long", "2", 0),
        ("out-of-range", "901", 2),
    ] {
        let report_path = format!("target/{label}/gates.json");
        let output = Command::new(binary)
            .args(["local-gates", "--repo"])
            .arg(root.path())
            .arg("--manifest")
            .arg(&manifest)
            .arg("--route-receipt")
            .arg(&route)
            .arg("--impact-receipt")
            .arg(&impact)
            .args(["--timeout-seconds", seconds, "--report", &report_path])
            .args(["--result", &format!("target/{label}-result.json")])
            .env("PATH", &tools)
            .env_remove("GITHUB_ACTIONS")
            .current_dir(root.path())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(expected), "{output:?}");
        if expected == 2 {
            assert!(String::from_utf8_lossy(&output.stderr).contains("at most 900 seconds"));
            assert!(!root.path().join(&report_path).exists());
            continue;
        }
        let report = fs::read(root.path().join(&report_path))
            .unwrap_or_else(|error| panic!("missing {label} gate report: {error}; {output:?}"));
        let report: Value = serde_json::from_slice(&report).unwrap();
        assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
        if expected == 1 {
            assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
            assert_eq!(report["gates"][0]["timedOut"], true);
            assert_eq!(
                report["gates"][0]["failureCode"],
                "gate_timeout",
                "{label}: local-gate status={:?}, gate exit={:?}, timed out={:?}, cleanup uncertain={:?}",
                output.status.code(),
                report["gates"][0]["exitCode"].as_i64(),
                report["gates"][0]["timedOut"].as_bool(),
                report["gates"][0]["cleanupUncertain"].as_bool()
            );
            assert_eq!(report["gates"][0]["state"], "failed");
            assert_eq!(report["gates"][1]["state"], "blocked");
            let receipts = gate_receipts(&root, label, &report);
            assert_eq!(receipts[0]["state"], "failed");
            assert_eq!(receipts[0]["gateId"], "gate_a");
            assert_eq!(receipts[0]["exitCode"], report["gates"][0]["exitCode"]);
            assert_eq!(
                receipts[0]["route"]["receiptDigest"],
                report["route"]["receiptDigest"]
            );
            std::thread::sleep(std::time::Duration::from_secs(1));
            assert!(!root.path().join("target/gate-too-late").exists());
            assert!(!root.path().join("target/dependent-started").exists());
            assert_native_capture_storage(&root, true);
        } else {
            assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
            assert_eq!(report["gates"][0]["state"], "passed");
            assert_eq!(report["gates"][1]["state"], "passed");
            assert!(root.path().join("target/gate-too-late").exists());
            assert!(root.path().join("target/dependent-started").exists());
        }
    }
}

struct FixtureProcessOutput {
    stdout: fs::File,
    stderr: fs::File,
}

impl FixtureProcessOutput {
    fn capture(command: &mut Command) -> Self {
        let stdout = tempfile::tempfile().expect("fixture stdout");
        let stderr = tempfile::tempfile().expect("fixture stderr");
        command
            .stdout(Stdio::from(
                stdout.try_clone().expect("clone fixture stdout"),
            ))
            .stderr(Stdio::from(
                stderr.try_clone().expect("clone fixture stderr"),
            ));
        Self { stdout, stderr }
    }

    fn finish(mut self, status: std::process::ExitStatus) -> Output {
        use std::io::{Read, Seek, SeekFrom};
        let read = |file: &mut fs::File| {
            file.seek(SeekFrom::Start(0))
                .expect("rewind fixture output");
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).expect("read fixture output");
            bytes
        };
        Output {
            status,
            stdout: read(&mut self.stdout),
            stderr: read(&mut self.stderr),
        }
    }
}

#[test]
fn development_impact_relay_preserves_interruption_and_cleanup() {
    let (_fixture_tools, executable) = native_dispatch_executable();
    let mut reports = Vec::new();
    for direct in [false, true] {
        let label = if direct {
            "development-cancel"
        } else {
            "local-gates-cancel"
        };
        let root = fixture_with_gate_commands(
            native_dispatch_command(&executable, &["supervised-worker-empty-marker", "30000"]),
            native_dispatch_command(&executable, &["output", "dependent must not launch", "0"]),
            "Cargo.toml",
            false,
        );
        let output_dir = root.path().join("target").join(label);
        fs::create_dir_all(&output_dir).expect("runner output directory");
        let route = output_dir.join("route.json");
        let impact = output_dir.join("impact.json");
        let report_path = output_dir.join("gates.json");
        let binary = env!("CARGO_BIN_EXE_ai-cockpit");
        let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
        let tool_path = local_gate_tool_path(&root, &[]);
        let mut command = Command::new(binary);
        command.current_dir(root.path()).env("PATH", tool_path);
        if direct {
            command
                .args(["__development-impact", "--repo"])
                .arg(root.path())
                .args(["--manifest"])
                .arg(&manifest)
                .args(["--base", "HEAD~1", "--binary", binary, "--output-dir"])
                .arg(&output_dir)
                .arg("--result")
                .arg(output_dir.join("result.json"))
                .args(["--gate-timeout-seconds", "60"]);
        } else {
            let route_status = Command::new(binary)
                .args(["gate-plan", "--repo"])
                .arg(root.path())
                .args(["--manifest"])
                .arg(&manifest)
                .args(["--base", "HEAD~1", "--stage", "pre_ci", "--receipt"])
                .arg(&route)
                .output()
                .expect("create local route receipt");
            assert!(route_status.status.success(), "{route_status:?}");
            let impact_status = Command::new(binary)
                .args(["impact-plan", "--repo"])
                .arg(root.path())
                .args(["--manifest"])
                .arg(&manifest)
                .args(["--route-receipt"])
                .arg(&route)
                .args(["--receipt"])
                .arg(&impact)
                .output()
                .expect("create local impact receipt");
            assert!(impact_status.status.success(), "{impact_status:?}");
            command
                .args(["local-gates", "--repo"])
                .arg(root.path())
                .arg("--manifest")
                .arg(&manifest)
                .arg("--route-receipt")
                .arg(&route)
                .arg("--impact-receipt")
                .arg(&impact)
                .arg("--report")
                .arg(&report_path)
                .args(["--timeout-seconds", "60"]);
        }
        command.process_group(0);
        let capture = FixtureProcessOutput::capture(&mut command);
        let mut child = command
            .spawn()
            .expect("start cancellable development route");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !root.path().join("target/gate-started").exists() {
            if std::time::Instant::now() >= deadline {
                let _ = child.kill();
                panic!("gate did not start before cancellation deadline");
            }
            if let Some(status) = child.try_wait().expect("poll development route") {
                panic!("development route exited before gate started: {status}");
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let group = format!("-{}", child.id());
        let owner = child.id().to_string();
        let interrupted = Command::new("/bin/kill")
            .args(["-INT", "--", owner.as_str()])
            .status()
            .expect("signal isolated gate owner");
        assert!(interrupted.success(), "interrupt gate owner: {interrupted}");
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || sender.send(child.wait()).expect("send exit"));
        let output = match receiver.recv_timeout(std::time::Duration::from_secs(15)) {
            Ok(result) => capture.finish(result.expect("wait for cancelled route")),
            Err(error) => {
                let _ = Command::new("/bin/kill")
                    .args(["-KILL", "--", group.as_str()])
                    .status();
                panic!("cancelled route did not finish: {error}");
            }
        };
        assert_eq!(output.status.code(), Some(130), "{output:?}");
        if direct {
            let result: Value =
                serde_json::from_slice(&fs::read(output_dir.join("result.json")).unwrap()).unwrap();
            assert_eq!(result["gateReportState"], "interrupted");
            assert_eq!(result["passed"], false);
        }
        let report: Value =
            serde_json::from_slice(&fs::read(&report_path).expect("interrupted gate report"))
                .expect("interrupted gate report JSON");
        assert_eq!(report["state"], "interrupted");
        assert_eq!(report["gates"][0]["state"], "interrupted");
        assert_eq!(report["gates"][0]["exitCode"], 130);
        assert_native_capture_storage(&root, true);
        reports.push(report);
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(!root.path().join("target/gate-too-late").exists());
    }
    assert_eq!(reports[0]["state"], reports[1]["state"]);
    assert_eq!(
        without_route_digest_values(reports[0].clone()),
        without_route_digest_values(reports[1].clone())
    );
    assert_eq!(reports[0]["executionOrder"], reports[1]["executionOrder"]);
    assert_eq!(reports[0]["launchedGateIds"], reports[1]["launchedGateIds"]);
    assert_eq!(gate_facts(&reports[0]), gate_facts(&reports[1]));
}

#[test]
fn native_development_entry_dispatches_without_python_and_preserves_failure() {
    for (args, expected, gate_exit) in [
        (&["--version"][..], 0, 0),
        (
            &["rev-parse", "--verify", "refs/heads/absent-fixture"][..],
            1,
            128,
        ),
    ] {
        let root = fixture("exit 99", "exit 99", "Cargo.toml");
        let path = root.path().join("tests/ci/repository_gate_manifest.json");
        let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let first_command: Vec<_> = std::iter::once("git").chain(args.iter().copied()).collect();
        manifest["gates"][0]["command"] = json!(first_command);
        manifest["gates"][1]["command"] = json!(["git", "rev-parse", "HEAD"]);
        fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        git(root.path(), &["add", "."]);
        git(
            root.path(),
            &["commit", "-qm", "use interpreter-free fixture commands"],
        );
        let (local, _, local_report) =
            run_rust_local_gates_with_tools(&root, "local", "HEAD~1", &path, 30, &[], None);
        let tools = local_gate_tool_path(&root, &[]);
        let (output, result, report) = run_development_with_path(
            &root,
            "native",
            DevelopmentMode::Default,
            None,
            Some(&tools),
        );
        assert_eq!(
            local.status.code(),
            Some(expected),
            "{local:?} {local_report}"
        );
        assert_eq!(output.status.code(), Some(expected), "{output:?} {result}");
        assert_eq!(report["route"]["impactMode"], "full");
        assert_eq!(report["gates"][0]["exitCode"], gate_exit);
        assert_eq!(gate_facts(&report), gate_facts(&local_report));
        assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
        assert_eq!(report["executionOrder"], local_report["executionOrder"]);
        assert_eq!(report["launchedGateIds"], local_report["launchedGateIds"]);
        if expected == 0 {
            assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
        } else {
            assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
            assert_eq!(report["gates"][1]["state"], "blocked");
            assert_eq!(report["gates"][1]["blockedBy"], json!(["gate_a"]));
        }
        assert_eq!(
            without_route_digest_values(gate_receipts(&root, "native", &report)),
            without_route_digest_values(gate_receipts(&root, "local", &local_report))
        );
        if expected == 0 {
            fs::write(
                root.path().join("first-party-policy-fixture.sh"),
                "#!/bin/sh\nexit 0\n",
            )
            .unwrap();
            git(root.path(), &["add", "."]);
            git(
                root.path(),
                &["commit", "-qm", "add forbidden fixture source"],
            );
            let (rejected, result, report) = run_development_with_path(
                &root,
                "guard",
                DevelopmentMode::Default,
                Some(30),
                Some(&tools),
            );
            assert_eq!(rejected.status.code(), Some(1), "{rejected:?} {result}");
            assert_eq!(report["failurePhase"], "preflight");
            assert_eq!(report["launchedGateIds"], json!([]));
            assert!(
                result["diagnostic"]
                    .as_str()
                    .unwrap()
                    .contains("first-party-policy-fixture.sh"),
                "{result}"
            );
        }
    }
}

#[test]
fn development_default_route_projects_warning_failure_and_blocked_gate_results() {
    let (root, _fixture_tools, _) = native_dispatch_fixture(
        &["output", "warning: synthetic marker", "0"],
        &["write", "target/dependent-started", "dependentn"],
        "Cargo.toml",
    );
    let tools = local_gate_tool_path(&root, &[]);
    let (output, result, report) = run_development_with_path(
        &root,
        "default-warning",
        DevelopmentMode::Default,
        Some(30),
        Some(&tools),
    );

    assert_eq!(output.status.code(), Some(1), "{output:?} {result}");
    assert_eq!(result["passed"], false, "{result}");
    assert_eq!(result["gateReportState"], "failed", "{result}");
    assert_eq!(result["selectedGateIds"], json!(["gate_a", "gate_b"]));
    assert_eq!(report["state"], "failed", "{report}");
    assert_eq!(report["gates"][0]["state"], "failed", "{report}");
    assert_eq!(
        report["gates"][0]["failureCode"],
        "quality_gate_failed:gate_a"
    );
    assert_eq!(report["gates"][1]["state"], "blocked", "{report}");
    assert_eq!(report["gates"][1]["blockedBy"], json!(["gate_a"]));
    assert!(!root.path().join("target/dependent-started").exists());
}

#[test]
fn development_default_route_projects_unavailable_command_and_blocked_gate_results() {
    let root = fixture(
        "exit 0",
        "printf dependent\\n > target/dependent-started",
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut definition: Value =
        serde_json::from_slice(&fs::read(&manifest).expect("manifest")).expect("manifest JSON");
    definition["gates"][0]["command"] = json!(["./missing-fixture-executable"]);
    fs::write(
        &manifest,
        serde_json::to_vec_pretty(&definition).expect("manifest JSON"),
    )
    .expect("write missing-command manifest");
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);
    let tools = local_gate_tool_path(&root, &[]);

    let (output, result, report) = run_development_with_path(
        &root,
        "default-launch-failure",
        DevelopmentMode::Default,
        Some(30),
        Some(&tools),
    );

    assert_eq!(output.status.code(), Some(1), "{output:?} {result}");
    assert_eq!(result["passed"], false, "{result}");
    assert_eq!(result["gateReportState"], "failed", "{result}");
    assert_eq!(result["selectedGateIds"], json!(["gate_a", "gate_b"]));
    assert_eq!(report["state"], "failed", "{report}");
    assert_eq!(
        report["gates"][0]["failureCode"],
        "gate_launch_failed:gate_a"
    );
    assert_eq!(
        report["gates"][0]["launchError"],
        "gate command could not be started"
    );
    assert_eq!(report["gates"][1]["state"], "blocked", "{report}");
    assert_eq!(report["gates"][1]["blockedBy"], json!(["gate_a"]));
    assert!(!root.path().join("target/dependent-started").exists());
}

#[test]
fn development_default_route_keeps_optional_historical_unavailable_nonfatal() {
    let root = fixture_with_optional_gate("", "", "Cargo.toml", true);
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut definition: Value =
        serde_json::from_slice(&fs::read(&manifest).expect("manifest")).expect("manifest JSON");
    definition["gates"]
        .as_array_mut()
        .expect("gates")
        .truncate(1);
    fs::write(
        &manifest,
        serde_json::to_vec_pretty(&definition).expect("manifest JSON"),
    )
    .expect("write one-gate manifest");
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);
    let tools = root.path().join("target/local-tools");

    let (output, result, report) = run_development_with_path(
        &root,
        "default-unavailable",
        DevelopmentMode::Default,
        Some(30),
        Some(&tools),
    );

    assert_eq!(output.status.code(), Some(0), "{output:?} {result}");
    assert_eq!(result["passed"], true, "{result}");
    assert_eq!(result["gateReportState"], "passed", "{result}");
    assert_eq!(report["gates"][0]["id"], "evaluation_cognitive_benefit");
    assert_eq!(report["gates"][0]["state"], "not_applicable", "{report}");
    assert_eq!(
        report["gates"][0]["historicalEvaluation"]["state"],
        "unavailable"
    );
    assert_eq!(report["gates"][0]["coverageClaimed"], false);
}

#[test]
fn development_incremental_dispatch_keeps_selection_boundaries() {
    for (scenario, expected) in [
        ("subset", 0),
        ("blocked", 1),
        ("all", 0),
        ("all-failed", 1),
        ("old-tier-ignored", 0),
        ("empty", 1),
    ] {
        let root = incremental_fixture("exit 99", "exit 99");
        let path = root.path().join("tests/ci/repository_gate_manifest.json");
        let mut manifest: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        manifest["gates"][0]["command"] = if matches!(scenario, "blocked" | "all-failed") {
            json!(["git", "rev-parse", "--verify", "refs/heads/absent-fixture"])
        } else {
            json!(["git", "--version"])
        };
        manifest["gates"][1]["command"] = json!(["git", "rev-parse", "HEAD"]);
        manifest["gates"][1]["impactInputs"] = json!(["tests/fixtures/**"]);
        if !matches!(scenario, "all" | "all-failed") {
            manifest["gates"].as_array_mut().unwrap().push(json!({
                "category": "ci",
                "command": ["git", "status", "--short"],
                "dependsOn": [],
                "id": "unselected",
                "minimumProfile": "light",
                "impactInputs": ["other/**"]
            }));
        }
        if scenario == "old-tier-ignored" {
            for gate in manifest["gates"].as_array_mut().unwrap() {
                gate["minimumProfile"] = json!("strict");
            }
        }
        if scenario == "empty" {
            manifest["gates"] = json!([]);
        }
        fs::write(&path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        git(root.path(), &["add", "."]);
        git(root.path(), &["commit", "-qm", "declare fixture gates"]);
        fs::write(
            root.path().join("tests/fixtures/change.txt"),
            "second change\n",
        )
        .unwrap();
        git(root.path(), &["add", "."]);
        git(
            root.path(),
            &["commit", "-qm", "change only a mapped input"],
        );

        let tools = local_gate_tool_path(&root, &[]);
        let (native, result, report) = run_development_with_path(
            &root,
            "native",
            DevelopmentMode::Default,
            Some(30),
            Some(tools.as_path()),
        );
        if native.status.code() != Some(expected) {
            let diagnostic = report["gates"][0]["diagnosticPath"]
                .as_str()
                .and_then(|relative| fs::read_to_string(root.path().join(relative)).ok())
                .unwrap_or_default();
            panic!("{scenario}: {native:?} {result}; gate diagnostic: {diagnostic}");
        }
        if scenario == "empty" {
            assert!(report.is_null());
            assert!(
                result["diagnostic"]
                    .as_str()
                    .unwrap()
                    .contains("gates must not be empty"),
                "{result}"
            );
            continue;
        }

        let run = root.path().join("target/native");
        let route_path = run.join("route.json");
        let impact_path = run.join("impact.json");
        let (replayed, _, replayed_report) = run_rust_local_gates_with_tools(
            &root,
            "replay",
            "HEAD~1",
            &path,
            30,
            &[],
            Some((&route_path, &impact_path)),
        );
        assert_eq!(
            replayed.status.code(),
            Some(expected),
            "{replayed:?} {replayed_report}"
        );
        assert_eq!(report["route"]["impactMode"], "incremental");
        assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
        assert_eq!(gate_facts(&report), gate_facts(&replayed_report));
        assert_eq!(report["route"], replayed_report["route"]);
        assert_eq!(
            gate_receipts(&root, "native", &report),
            gate_receipts(&root, "replay", &replayed_report)
        );
        if matches!(scenario, "blocked" | "all-failed") {
            assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
            assert_eq!(report["gates"][1]["state"], "blocked");
        } else {
            assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
        }
        assert!(run.join("native-gate-summary.json").is_file());
        let route: Value = serde_json::from_slice(&fs::read(&route_path).unwrap()).unwrap();
        let impact: Value = serde_json::from_slice(&fs::read(&impact_path).unwrap()).unwrap();
        assert_eq!(impact["mode"], "incremental");
        assert_eq!(
            report["route"]["requiredGateIds"],
            impact["selectedGateIds"]
        );
        let registered = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .map(|gate| gate["id"].clone())
            .collect::<Vec<_>>();
        assert_eq!(report["route"]["fullRequiredGateIds"], json!(registered));
        if scenario == "old-tier-ignored" {
            assert_eq!(route["requiredGateIds"], json!([]));
            assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
        }
        assert_eq!(
            report["state"],
            if expected == 0 { "partial" } else { "failed" }
        );
        let receipts = gate_receipts(&root, "native", &report);
        for (gate, receipt) in report["gates"]
            .as_array()
            .unwrap()
            .iter()
            .zip(receipts.as_array().unwrap())
        {
            assert_eq!(receipt["route"], report["route"]);
            assert_eq!(receipt["route"]["receiptDigest"], route["receiptDigest"]);
            assert_eq!(
                receipt["route"]["impactReceiptDigest"],
                impact["receiptDigest"]
            );
            assert_eq!(receipt["command"], gate["command"]);
            assert_eq!(receipt["state"], gate["state"]);
        }
        if scenario == "all-failed" {
            let actual = &report["gates"][0];
            let expected = &replayed_report["gates"][0];
            for key in ["diagnosticDigest", "diagnosticTruncated"] {
                assert_eq!(actual[key], expected[key], "{key}");
            }
            let diagnostic_bytes = |gate: &Value| {
                fs::read(root.path().join(gate["diagnosticPath"].as_str().unwrap())).unwrap()
            };
            assert_eq!(diagnostic_bytes(actual), diagnostic_bytes(expected));
            assert!(!diagnostic_bytes(actual).is_empty());
        }
        if scenario == "all" {
            let (hosted, _, hosted_report) =
                run_development_with_path(&root, "hosted", DevelopmentMode::Hosted, None, None);
            assert!(hosted.status.success(), "{hosted:?}");
            assert!(
                root.path()
                    .join("target/hosted/native-gate-summary.json")
                    .is_file()
            );
            assert_eq!(gate_facts(&hosted_report), gate_facts(&replayed_report));
            assert_eq!(hosted_report["route"]["impactMode"], "incremental");
            assert_eq!(impact["selectedGateIds"], route["requiredGateIds"]);
            let mut mismatched = impact;
            mismatched["executionOrder"] = json!(["gate_b", "gate_a"]);
            fs::write(&impact_path, serde_json::to_vec(&mismatched).unwrap()).unwrap();
            let (direct, _, rejected) = run_rust_local_gates(
                &root,
                "rejected-all",
                "HEAD~1",
                &path,
                30,
                Some((&run.join("route.json"), &impact_path)),
            );
            assert_eq!(direct.status.code(), Some(1), "{direct:?} {rejected}");
            assert_eq!(rejected["launchedGateIds"], json!([]));
            assert_eq!(rejected["failurePhase"], "preflight");
            assert_eq!(rejected["gates"], json!([]));
            assert!(
                rejected["failureRoots"][0]["detail"]
                    .as_str()
                    .unwrap()
                    .contains("validate development impact failed: impact receipt does not match current repository facts"),
                "{rejected}"
            );
        }
    }
}

#[test]
fn rust_local_entry_runs_gates_without_python_on_path() {
    let (full, _full_fixture_tools, _) = native_dispatch_fixture(
        &["streams", "direct-a-out", "direct-a-err", "0"],
        &["streams", "direct-b-out", "direct-b-err", "0"],
        "Cargo.toml",
    );
    let (incremental, _incremental_fixture_tools, _) = native_dispatch_fixture(
        &["output", "direct-a-out", "0"],
        &["output", "unused-dependent-gate", "0"],
        "seed.txt",
    );
    configure_incremental_fixture(&incremental);
    for (root, label, expected_mode, base) in [
        (full, "full", "full", "HEAD~1"),
        (incremental, "incremental", "incremental", "HEAD~1"),
    ] {
        let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
        let tools = local_gate_tool_path(&root, &["dd", "mkdir", "sleep", "tr"]);
        let (development, development_result, development_report) = run_development_with_path(
            &root,
            "development",
            DevelopmentMode::Default,
            Some(30),
            Some(&tools),
        );
        let development_receipts = gate_receipts(&root, "development", &development_report);
        let (output, summary, report) =
            run_rust_local_gates(&root, "direct", base, &manifest, 30, None);
        let direct_receipts = gate_receipts(&root, "direct", &report);
        assert!(
            output.status.success(),
            "local-gates stdout: {}; stderr: {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(development.status.success(), "{development:?}");
        assert_eq!(summary["passed"], true);
        assert_eq!(summary["impactMode"], expected_mode);
        assert_eq!(
            summary["impactMode"],
            development_report["route"]["impactMode"]
        );
        assert_eq!(
            summary["selectedGateIds"],
            development_result["selectedGateIds"]
        );
        assert_eq!(report["state"], development_report["state"]);
        assert_eq!(
            report["executionOrder"],
            development_report["executionOrder"]
        );
        assert_eq!(
            report["launchedGateIds"],
            development_report["launchedGateIds"]
        );
        assert_eq!(gate_facts(&report), gate_facts(&development_report));
        assert_eq!(
            without_route_digest_values(direct_receipts),
            without_route_digest_values(development_receipts)
        );
        let names = fs::read_dir(tools)
            .expect("minimal local PATH")
            .map(|entry| entry.expect("local tool entry").file_name())
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(
            names,
            ["dd", "git", "mkdir", "sleep", "tr"]
                .into_iter()
                .map(Into::into)
                .collect()
        );
        assert!(!String::from_utf8_lossy(&output.stderr).contains("python"));
        if label == "incremental" {
            assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
        } else {
            assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
            assert!(String::from_utf8_lossy(&output.stdout).contains("direct-a-out"));
            assert!(String::from_utf8_lossy(&output.stderr).contains("direct-a-err"));
        }
    }
}

#[test]
fn local_gate_report_rejects_a_checkout_that_advanced_since_its_expected_head() {
    let root = fixture("exit 99", "exit 99", "Cargo.toml");
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["gates"][0]["command"] = json!(["git", "--version"]);
    manifest["gates"][1]["command"] = json!(["git", "rev-parse", "HEAD"]);
    fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "use local Git commands"]);

    let revision = |reference: &str| {
        let output = Command::new("git")
            .args(["rev-parse", reference])
            .current_dir(root.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let expected_head = revision("HEAD");
    let base = revision("HEAD~1");
    let tools = local_gate_tool_path(&root, &[]);
    let run = |label: &str| {
        let report = format!("target/{label}/gates.json");
        let summary = format!("target/{label}/result.json");
        let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["local-gates", "--repo"])
            .arg(root.path())
            .arg("--manifest")
            .arg(&manifest_path)
            .args(["--base", &base, "--expected-head", &expected_head])
            .args([
                "--report",
                &report,
                "--result",
                &summary,
                "--timeout-seconds",
                "30",
            ])
            .env("PATH", &tools)
            .current_dir(root.path())
            .output()
            .unwrap();
        let read = |relative: &str| -> Value {
            serde_json::from_slice(&fs::read(root.path().join(relative)).unwrap()).unwrap()
        };
        (output, read(&report), read(&summary))
    };

    let (passed, report, summary) = run("current-head");
    assert_eq!(passed.status.code(), Some(0), "{passed:?} {summary}");
    assert_eq!(report["state"], "passed");
    assert_eq!(summary["coverage"], "development_partial");
    assert_eq!(summary["complete"], false);
    assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
    assert_eq!(summary["headRevision"], expected_head);
    assert_eq!(summary["passed"], true);

    fs::write(root.path().join("Cargo.toml"), "# next fixture revision\n").unwrap();
    git(root.path(), &["add", "Cargo.toml"]);
    git(root.path(), &["commit", "-qm", "advance fixture checkout"]);
    let current_head = revision("HEAD");
    assert_ne!(current_head, expected_head);

    let (rejected, report, summary) = run("stale-head");
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?} {summary}");
    assert_eq!(summary["headRevision"], current_head);
    assert_eq!(summary["passed"], false);
    assert_eq!(
        summary["diagnostic"],
        "local gate checkout does not match the requested HEAD"
    );
    assert_eq!(report["state"], "failed");
    assert_eq!(report["failurePhase"], "preflight");
    assert_eq!(report["launchedGateIds"], json!([]));
    assert_eq!(report["gates"], json!([]));
}

#[test]
fn rust_local_entry_matches_development_warning_and_failure_results_without_python() {
    for (first, gate_exit) in [
        (["output", "warning: synthetic marker", "0"], 1),
        (["output", "synthetic failure", "7"], 7),
    ] {
        let (root, _tools, _) = native_dispatch_fixture(
            &first,
            &["output", "dependent must not run", "0"],
            "Cargo.toml",
        );
        let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
        let tools = local_gate_tool_path(&root, &["dd", "mkdir", "sleep", "tr"]);
        let (development_output, development_summary, development_report) =
            run_development_with_path(
                &root,
                "development",
                DevelopmentMode::Default,
                Some(30),
                Some(&tools),
            );
        let development_receipts = gate_receipts(&root, "development", &development_report);
        let (output, summary, report) =
            run_rust_local_gates(&root, "direct", "HEAD~1", &manifest, 30, None);
        let direct_receipts = gate_receipts(&root, "direct", &report);
        assert_eq!(
            development_output.status.code(),
            Some(1),
            "{development_output:?}"
        );
        assert_eq!(
            output.status.code(),
            development_output.status.code(),
            "{output:?}"
        );
        assert_eq!(development_summary["passed"], false);
        assert_eq!(summary["passed"], false);
        assert_eq!(
            summary["impactMode"],
            development_report["route"]["impactMode"]
        );
        assert_eq!(summary["impactMode"], "full");
        assert_eq!(report["state"], development_report["state"]);
        assert_eq!(report["state"], "failed");
        assert_eq!(
            report["executionOrder"],
            development_report["executionOrder"]
        );
        assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
        assert_eq!(
            report["launchedGateIds"],
            development_report["launchedGateIds"]
        );
        assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
        assert_eq!(gate_facts(&report), gate_facts(&development_report));
        assert_eq!(
            without_route_digest_values(direct_receipts),
            without_route_digest_values(development_receipts)
        );
        assert_eq!(report["gates"][0]["state"], "failed");
        assert_eq!(report["gates"][0]["exitCode"], gate_exit);
        assert_eq!(
            report["gates"][0]["failureCode"],
            "quality_gate_failed:gate_a"
        );
        assert_eq!(report["gates"][1]["state"], "blocked");
        assert_eq!(report["gates"][1]["blockedBy"], json!(["gate_a"]));
        assert!(!tools.join("python3").exists());
        if gate_exit == 1 {
            assert!(String::from_utf8_lossy(&output.stdout).contains("warning: synthetic marker"));
        }
    }
}

#[test]
fn rust_local_entry_orders_dependencies_before_listed_dependents() {
    let (root, _tools, _) = native_dispatch_fixture(
        &["exit", "1"],
        &["marker", "target/dependent-started", "99"],
        "docs/change.md",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut source: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let gates = source["gates"].as_array_mut().unwrap();
    gates[0]["id"] = json!("fixture_b_failure");
    gates[1]["id"] = json!("fixture_a_dependent");
    gates[1]["dependsOn"] = json!(["fixture_b_failure"]);
    gates.swap(0, 1);
    fs::write(&manifest, serde_json::to_vec(&source).unwrap()).unwrap();
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);

    let (output, _, report) =
        run_rust_local_gates(&root, "dependency-order", "HEAD~1", &manifest, 30, None);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(report["state"], "failed");
    assert_eq!(
        report["executionOrder"],
        json!(["fixture_b_failure", "fixture_a_dependent"])
    );
    assert_eq!(report["launchedGateIds"], json!(["fixture_b_failure"]));
    assert_eq!(report["gates"][0]["id"], "fixture_b_failure");
    assert_eq!(report["gates"][0]["state"], "failed");
    assert_eq!(report["gates"][1]["id"], "fixture_a_dependent");
    assert_eq!(report["gates"][1]["state"], "blocked");
    assert_eq!(
        report["gates"][1]["blockedBy"],
        json!(["fixture_b_failure"])
    );
    assert_eq!(report["gates"][1]["failureCode"], "prerequisite_failed");
    assert!(!root.path().join("target/dependent-started").exists());
}

#[test]
fn rust_local_entry_escalates_profile_for_failed_prerequisite() {
    let (root, _tools, _) = native_dispatch_fixture(
        &["exit", "7"],
        &["marker", "target/dependent-started", "0"],
        "crates/change",
    );
    let baseline = root.path().join("tests/ci/repository_gate_manifest.json");
    let manifest = root.path().join("target/escalation-input.json");
    let mut source: Value = serde_json::from_slice(&fs::read(baseline).unwrap()).unwrap();
    source["unknownProfile"] = json!("standard");
    source["gates"][0]["minimumProfile"] = json!("strict");
    source["gates"][1]["minimumProfile"] = json!("standard");
    fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    fs::write(&manifest, serde_json::to_vec(&source).unwrap()).unwrap();

    let path = local_gate_tool_path(&root, &["dd", "mkdir", "sleep", "tr"]);
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["local-gates", "--repo"])
        .arg(root.path())
        .arg("--manifest")
        .arg(&manifest)
        .args([
            "--base",
            "HEAD~1",
            "--stage",
            "pre_ci",
            "--report",
            "target/escalation/gates.json",
            "--timeout-seconds",
            "30",
        ])
        .env("PATH", path)
        .current_dir(root.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let report: Value = serde_json::from_slice(
        &fs::read(root.path().join("target/escalation/gates.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(report["state"], "failed");
    assert_eq!(report["route"]["selectedProfile"], "strict", "{report}");
    assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
    assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
    assert_eq!(report["gates"][0]["id"], "gate_a");
    assert_eq!(report["gates"][0]["state"], "failed");
    assert_eq!(report["gates"][1]["id"], "gate_b");
    assert_eq!(report["gates"][1]["state"], "blocked");
    assert_eq!(report["gates"][1]["blockedBy"], json!(["gate_a"]));
    assert!(!root.path().join("target/dependent-started").exists());
}

#[test]
fn rust_local_entry_reports_missing_executable_and_blocks_its_dependent() {
    let (root, _tools, _) = native_dispatch_fixture(
        &["exit", "0"],
        &["marker", "target/dependent-started", "0"],
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut source: Value = serde_json::from_slice(&fs::read(&manifest).expect("fixture manifest"))
        .expect("valid JSON");
    source["gates"][0]["command"] = json!(["./missing-fixture-executable"]);
    fs::write(
        &manifest,
        serde_json::to_vec(&source).expect("encode manifest"),
    )
    .expect("write manifest with missing executable");
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);
    let (output, summary, report) = run_rust_local_gates_with_tools(
        &root,
        "launch-failure",
        "HEAD~1",
        &manifest,
        30,
        &[],
        None,
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(summary["passed"], false, "{summary}");
    assert_eq!(report["state"], "failed", "{report}");
    assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
    let failed = &report["gates"][0];
    assert_eq!(failed["state"], "failed", "{failed}");
    assert_eq!(failed["failureCode"], "gate_launch_failed:gate_a");
    assert_eq!(failed["launchError"], "gate command could not be started");
    assert_eq!(failed["exitCode"], Value::Null);
    let blocked = &report["gates"][1];
    assert_eq!(blocked["state"], "blocked", "{blocked}");
    assert_eq!(blocked["blockedBy"], json!(["gate_a"]));
    assert!(!root.path().join("target/dependent-started").exists());
    let roots = report["failureRoots"].as_array().expect("failure roots");
    assert_eq!(roots.len(), 1, "{report}");
    assert_eq!(roots[0]["code"], failed["failureCode"]);
    assert!(!root.path().join("target/local-tools/python3").exists());
}

#[test]
fn rust_local_entry_bounds_diagnostics_and_deduplicates_shared_failure_roots() {
    use sha2::{Digest, Sha256};

    let (root, _tools, executable) = native_dispatch_fixture(
        &["failure", "7", "alpha"],
        &["marker", "target/dependent-started", "0"],
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut source: Value = serde_json::from_slice(&fs::read(&manifest).expect("fixture manifest"))
        .expect("valid JSON");
    let mut independent = source["gates"][0].clone();
    independent["id"] = json!("gate_c");
    independent["command"] = native_dispatch_command(&executable, &["failure", "9", "beta"]);
    source["gates"]
        .as_array_mut()
        .expect("registered gates")
        .push(independent);
    fs::write(
        &manifest,
        serde_json::to_vec(&source).expect("encode manifest"),
    )
    .expect("write independent failure fixture");
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);

    let (output, summary, report) = run_rust_local_gates_with_tools(
        &root,
        "shared-failure",
        "HEAD~1",
        &manifest,
        30,
        &[],
        None,
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(summary["passed"], false, "{summary}");
    assert_eq!(report["state"], "failed", "{report}");
    assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_c"]));
    let first = &report["gates"][0];
    let dependent = &report["gates"][1];
    let second = &report["gates"][2];
    assert_eq!(first["exitCode"], 7);
    assert_eq!(second["exitCode"], 9);
    assert_eq!(first["state"], "failed");
    assert_eq!(second["state"], "failed");
    assert_eq!(dependent["state"], "blocked");
    assert_eq!(dependent["blockedBy"], json!(["gate_a"]));
    assert!(!root.path().join("target/dependent-started").exists());
    assert_eq!(first["diagnostic"], json!({"field": "state"}));
    assert_eq!(first["diagnosticTruncated"], true);
    assert_eq!(second["diagnosticTruncated"], false);
    for (gate, marker) in [(first, "alpha"), (second, "beta")] {
        assert_eq!(gate["failureCode"], "lifecycle_transition_stale");
        let path = gate["diagnosticPath"].as_str().expect("diagnostic path");
        let bytes = fs::read(root.path().join(path)).expect("persisted diagnostics");
        assert!(String::from_utf8_lossy(&bytes).contains(marker));
        assert_eq!(
            gate["diagnosticDigest"],
            format!("sha256:{:x}", Sha256::digest(&bytes))
        );
    }
    let first_log = fs::read_to_string(
        root.path().join(
            first["diagnosticPath"]
                .as_str()
                .expect("first diagnostic path"),
        ),
    )
    .expect("bounded diagnostic text");
    assert!(first_log.contains("\n[diagnostic truncated]\n"));
    assert!(first_log.contains("end-of-alpha"));
    assert_ne!(first["diagnosticPath"], second["diagnosticPath"]);
    assert_ne!(first["diagnosticDigest"], second["diagnosticDigest"]);
    let roots = report["failureRoots"].as_array().expect("failure roots");
    assert_eq!(roots.len(), 1, "{report}");
    assert_eq!(roots[0]["code"], "lifecycle_transition_stale");
    assert_eq!(roots[0]["gateId"], "gate_a");
    assert_eq!(roots[0]["diagnosticPath"], first["diagnosticPath"]);
    assert!(!root.path().join("target/local-tools/python3").exists());
}

#[cfg(target_os = "linux")]
#[test]
fn legacy_manifest_runner_reruns_gates_and_keeps_promotion_receipt() {
    for promotion in [false, true] {
        let (root, _tools, executable) = native_dispatch_fixture(
            &["append", "target/resume-attempts", "run"],
            &[
                "append-and-check",
                "target/resume-repair-attempts",
                "run",
                "target/resume-ready",
            ],
            "Cargo.toml",
        );
        let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
        let mut manifest: Value =
            serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
        let gates = manifest["gates"].as_array_mut().unwrap();
        let helper = tempfile::tempdir().expect("promotion fixture directory");
        let (first, rest) = if promotion {
            fs::create_dir_all(root.path().join(".ai")).unwrap();
            fs::write(root.path().join(".ai/project.json"), "{}").unwrap();
            gates[0]["id"] = json!("docs_closed_work_item_promotion");
            gates[1]["id"] = json!("docs_acceptance");
            gates[1]["dependsOn"] = json!(["docs_closed_work_item_promotion"]);
            let consumer = native_fixture::compile_with_json(
                helper.path(),
                "promotion-consumer",
                include_str!("../support/promotion_receipt_fixture.rs"),
            );
            gates[1]["command"] = json!([
                consumer,
                "target/merge-fixture/repository-gate-receipts/docs_closed_work_item_promotion.json",
                "target/resume-ready"
            ]);
            gates.swap(0, 1);
            ("docs_closed_work_item_promotion", vec!["docs_acceptance"])
        } else {
            gates.push(json!({
                "id": "gate_c", "category": "ci", "minimumProfile": "light",
                "impactInputs": ["fixtures/**"], "dependsOn": ["gate_b"],
                "command": native_dispatch_command(&executable, &["append", "target/resume-dependent-attempts", "run"])
            }));
            ("gate_a", vec!["gate_b", "gate_c"])
        };
        fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
        git(
            root.path(),
            &["add", "tests/ci/repository_gate_manifest.json"],
        );
        git(root.path(), &["commit", "--amend", "--no-edit", "-q"]);
        let stage = if promotion { "merge" } else { "pull_request" };
        let route = source_merge_route(root.path(), stage);
        let directory = route.parent().unwrap();
        let first_path = directory.join("first.json");
        let next_path = directory.join("next.json");
        let run = |report_path: &std::path::Path, retired_option: bool| {
            let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
            command
                .args(["__repository-gate-execute", "--hosted-session", "--repo"])
                .arg(root.path())
                .arg("--manifest")
                .arg(&manifest_path)
                .arg("--route-receipt")
                .arg(&route)
                .arg("--report")
                .arg(report_path)
                .env_remove("AI_COCKPIT_VERIFICATION_REPOSITORY")
                .env_remove("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
                .env_remove("AI_COCKPIT_VERIFICATION_RECEIPT")
                .current_dir(root.path());
            if retired_option {
                command.arg("--resume-report").arg(&first_path);
            }
            command.output().unwrap()
        };
        let read_report = |report_path: &std::path::Path, output: &std::process::Output| {
            let report: Value = serde_json::from_slice(
                &fs::read(report_path).unwrap_or_else(|error| panic!("{error}: {output:?}")),
            )
            .unwrap();
            report
        };

        let output = run(&first_path, false);
        let failed = read_report(&first_path, &output);
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(failed["state"], "failed");
        assert_eq!(failed["gates"][0]["state"], "passed");
        assert_eq!(failed["gates"][1]["state"], "failed");
        if !promotion {
            assert_eq!(failed["gates"][2]["state"], "blocked");
        }
        let attempts = root.path().join("target/resume-attempts");
        assert_eq!(fs::read(&attempts).unwrap(), b"run\n");
        fs::write(root.path().join("target/resume-ready"), b"ready").unwrap();

        let rejected = run(&next_path, true);
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        assert!(String::from_utf8_lossy(&rejected.stderr).contains("--resume-report"));
        assert!(!next_path.exists());
        assert_eq!(fs::read(&attempts).unwrap(), b"run\n");

        let output = run(&next_path, false);
        let resumed = read_report(&next_path, &output);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(resumed["state"], "passed");
        assert_eq!(resumed["reusedGateIds"], json!([]));
        assert_eq!(
            resumed["launchedGateIds"],
            json!(std::iter::once(first).chain(rest).collect::<Vec<_>>())
        );
        assert_eq!(
            resumed["route"]["receiptDigest"],
            failed["route"]["receiptDigest"]
        );
        assert_eq!(fs::read(&attempts).unwrap(), b"run\nrun\n");

        if !promotion {
            let repair_attempts = root.path().join("target/resume-repair-attempts");
            let dependent_attempts = root.path().join("target/resume-dependent-attempts");
            let ready = root.path().join("target/resume-ready");
            assert_eq!(fs::read(&repair_attempts).unwrap(), b"run\nrun\n");
            assert_eq!(fs::read(&dependent_attempts).unwrap(), b"run\n");
            for marker in [&attempts, &repair_attempts, &dependent_attempts, &ready] {
                fs::remove_file(marker).unwrap();
            }

            let (output, _, native_failed) =
                run_rust_local_gates(&root, "native-first", "HEAD~1", &manifest_path, 30, None);
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            assert_eq!(native_failed["state"], failed["state"]);
            assert_eq!(
                native_failed["launchedGateIds"], failed["launchedGateIds"],
                "{native_failed}"
            );
            assert_eq!(native_failed["reusedGateIds"], json!([]));
            for index in 0..3 {
                assert_eq!(
                    native_failed["gates"][index]["state"],
                    failed["gates"][index]["state"]
                );
            }
            assert_eq!(fs::read(&attempts).unwrap(), b"run\n");
            assert_eq!(fs::read(&repair_attempts).unwrap(), b"run\n");
            assert!(!dependent_attempts.exists());
            fs::write(&ready, b"ready").unwrap();

            let (output, summary, native_passed) =
                run_rust_local_gates(&root, "native-retry", "HEAD~1", &manifest_path, 30, None);
            assert_eq!(output.status.code(), Some(0), "{output:?}");
            assert_eq!(summary["passed"], true);
            assert_eq!(native_passed["state"], resumed["state"]);
            assert_eq!(
                native_passed["launchedGateIds"],
                json!(["gate_a", "gate_b", "gate_c"])
            );
            assert_eq!(native_passed["reusedGateIds"], json!([]));
            assert_eq!(
                native_passed["route"]["receiptDigest"],
                native_failed["route"]["receiptDigest"]
            );
            for index in 0..3 {
                assert_eq!(
                    native_passed["gates"][index]["state"],
                    resumed["gates"][index]["state"]
                );
            }
            assert_eq!(fs::read(attempts).unwrap(), b"run\nrun\n");
            assert_eq!(fs::read(repair_attempts).unwrap(), b"run\nrun\n");
            assert_eq!(fs::read(dependent_attempts).unwrap(), b"run\n");
        }
    }
}

#[test]
fn rust_local_entry_reruns_ordinary_gates_after_a_local_failure() {
    let (root, _tools, _) = native_dispatch_fixture(
        &[
            "append-and-check",
            "target/gate-attempts",
            "attempt",
            "target/local-repair-ready",
        ],
        &["write", "target/local-dependent-ran", "ran"],
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let (first, _, failed) =
        run_rust_local_gates(&root, "first-attempt", "HEAD~1", &manifest, 30, None);
    assert_eq!(first.status.code(), Some(1), "{first:?}");
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["launchedGateIds"], json!(["gate_a"]));
    assert_eq!(failed["reusedGateIds"], json!([]));
    assert_eq!(failed["gates"][1]["state"], "blocked");
    assert!(!root.path().join("target/local-dependent-ran").exists());

    fs::write(root.path().join("target/local-repair-ready"), b"ready").unwrap();
    let (second, _, passed) =
        run_rust_local_gates(&root, "next-attempt", "HEAD~1", &manifest, 30, None);
    assert_eq!(second.status.code(), Some(0), "{second:?}");
    assert_eq!(passed["state"], "passed");
    assert_eq!(passed["launchedGateIds"], json!(["gate_a", "gate_b"]));
    assert_eq!(passed["reusedGateIds"], json!([]));
    assert_eq!(
        passed["route"]["receiptDigest"],
        failed["route"]["receiptDigest"]
    );
    assert_eq!(
        fs::read(root.path().join("target/gate-attempts")).unwrap(),
        b"attempt\nattempt\n"
    );
    assert!(root.path().join("target/local-dependent-ran").is_file());
}

#[test]
fn rust_local_entry_rejects_missing_route_receipt_before_launch() {
    let root = fixture(
        "printf 'unexpected launch\\n'; printf launched > target/gate-started",
        "printf 'dependent must not run\\n'",
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let route = root.path().join("target/missing-route.json");
    let impact = root.path().join("target/missing-impact.json");
    let (output, summary, report) = run_rust_local_gates(
        &root,
        "missing",
        "HEAD~1",
        &manifest,
        30,
        Some((&route, &impact)),
    );
    assert!(!output.status.success());
    assert_eq!(summary["passed"], false);
    assert_eq!(report["state"], "failed");
    assert_eq!(report["failurePhase"], "preflight");
    assert_eq!(report["launchedGateIds"], json!([]));
    assert!(
        report["gates"]
            .as_array()
            .expect("preflight gate list")
            .is_empty()
    );
    assert!(!root.path().join("target/gate-started").exists());
}

#[test]
fn rust_local_entry_preserves_source_only_documentation_skip() {
    let (root, _fixture_tools, _) = source_only_documentation_fixture();
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let tools = local_gate_tool_path(&root, &["dd", "mkdir", "sleep", "tr"]);
    let (development, development_result, development_report) = run_development_with_path(
        &root,
        "development",
        DevelopmentMode::Default,
        Some(30),
        Some(&tools),
    );
    let (output, summary, report) =
        run_rust_local_gates(&root, "direct", "HEAD~1", &manifest, 30, None);
    assert!(
        development.status.success(),
        "development exit {:?}; stdout: {}; stderr: {}; result: {}; report: {}",
        development.status.code(),
        String::from_utf8_lossy(&development.stdout),
        String::from_utf8_lossy(&development.stderr),
        development_result,
        development_report
    );
    assert!(
        output.status.success(),
        "direct exit {:?}; stdout: {}; stderr: {}; summary: {}; report: {}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
        serde_json::to_string_pretty(&summary).unwrap_or_default(),
        serde_json::to_string_pretty(&report).unwrap_or_default()
    );
    assert_eq!(summary["impactMode"], "full");
    assert_eq!(report["state"], development_report["state"]);
    assert_eq!(gate_facts(&report), gate_facts(&development_report));
    assert_eq!(report["gates"][0]["state"], "not_applicable");
    assert_eq!(
        report["gates"][0]["notApplicableReason"],
        "unattached_source_no_terminal_records"
    );
    assert_eq!(report["gates"][1]["state"], "passed");
    assert_eq!(report["launchedGateIds"], json!(["docs_acceptance"]));
    assert!(String::from_utf8_lossy(&output.stdout).contains("docs acceptance ran"));
}

#[test]
fn rust_local_entry_cancels_gate_process_group_without_python() {
    assert_local_gate_interruption("-INT");
}

#[test]
fn rust_local_entry_reports_sigterm_interruption_without_python() {
    assert_local_gate_interruption("-TERM");
}

fn assert_local_gate_interruption(signal: &str) {
    let (root, _tools, _) = native_dispatch_fixture(
        &["supervised-worker", "30000"],
        &["output", "dependent must not run", "0"],
        "Cargo.toml",
    );
    let tool_path = local_gate_tool_path(&root, &[]);
    let report_path = root.path().join("target/direct-cancel/gates.json");
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    command
        .args(["local-gates", "--repo"])
        .arg(root.path())
        .args(["--manifest"])
        .arg(&manifest)
        .args(["--base", "HEAD~1", "--report"])
        .arg("target/direct-cancel/gates.json")
        .arg("--result")
        .arg("target/direct-cancel/result.json")
        .args(["--timeout-seconds", "60"])
        .env("PATH", &tool_path)
        .current_dir(root.path())
        .process_group(0);
    let capture = FixtureProcessOutput::capture(&mut command);
    let mut child = command.spawn().expect("start direct Rust local route");
    let group = format!("-{}", child.id());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while !root.path().join("target/gate-started").exists() {
        if std::time::Instant::now() >= deadline {
            let _ = Command::new("/bin/kill")
                .args(["-KILL", "--", group.as_str()])
                .status();
            panic!("direct Rust gate did not start before the cancellation deadline");
        }
        if let Some(status) = child.try_wait().expect("poll direct local route") {
            panic!("direct Rust route exited before gate start: {status}");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let interrupted = Command::new("/bin/kill")
        .args([signal, "--", group.as_str()])
        .status()
        .expect("interrupt direct local route");
    assert!(interrupted.success());
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || sender.send(child.wait()).expect("send route exit"));
    let output = match receiver.recv_timeout(std::time::Duration::from_secs(15)) {
        Ok(result) => capture.finish(result.expect("wait for direct cancellation")),
        Err(error) => {
            let _ = Command::new("/bin/kill")
                .args(["-KILL", "--", group.as_str()])
                .status();
            panic!("direct Rust cancellation did not complete: {error}");
        }
    };
    assert_eq!(output.status.code(), Some(130), "{output:?}");
    assert!(!String::from_utf8_lossy(&output.stderr).contains("python"));
    let report: Value =
        serde_json::from_slice(&fs::read(report_path).expect("direct interrupted gate report"))
            .expect("interrupted gate report JSON");
    assert_eq!(report["state"], "interrupted");
    assert_eq!(report["gates"][0]["state"], "interrupted");
    assert_eq!(report["gates"][0]["exitCode"], 130);
    let diagnostic = report["gates"][0]["diagnosticPath"]
        .as_str()
        .and_then(|path| fs::read_to_string(root.path().join(path)).ok())
        .unwrap_or_default();
    if report["gates"][0]["failureCode"] != "gate_interrupted" {
        let result = fs::read_dir(root.path().join("target/repository-gate-captures"))
            .ok()
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| read_interruption_fixture_tail(&entry.path().join("native-result.json")))
            .collect::<Vec<_>>();
        let executor = diagnostic
            .lines()
            .find_map(|line| line.strip_prefix("Retained executor log: "))
            .map(std::path::Path::new)
            .filter(|path| {
                path.starts_with(root.path())
                    || path.starts_with(root.path().canonicalize().unwrap())
            })
            .map(read_interruption_fixture_tail);
        panic!(
            "{signal}: {report}; {diagnostic}; native results: {result:?}; executor: {executor:?}"
        );
    }
    assert_eq!(report["launchedGateIds"], json!(["gate_a"]));
    assert_native_capture_storage(&root, true);
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!root.path().join("target/gate-too-late").exists());
}

fn read_interruption_fixture_tail(path: &std::path::Path) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let read = || -> std::io::Result<String> {
        let mut file = fs::File::open(path)?;
        let len = file.metadata()?.len();
        file.seek(SeekFrom::Start(len.saturating_sub(8192)))?;
        let mut bytes = Vec::new();
        file.take(8192).read_to_end(&mut bytes)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    read().unwrap_or_else(|error| format!("{}: {error}", path.display()))
}

#[test]
fn rust_local_entry_never_promotes_shell_fixture_data_to_a_gate() {
    let root = fixture(
        "/usr/bin/touch target/gate-started",
        "/usr/bin/touch target/dependent-gate-started",
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut spec: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    let data_path = "tests/fixtures/synthetic-legacy-gate.sh";
    fs::create_dir_all(root.path().join("tests/fixtures")).unwrap();
    fs::write(
        root.path().join(data_path),
        "#!/bin/sh\n/usr/bin/touch target/gate-started\n",
    )
    .unwrap();
    spec["gates"][0]["command"] = json!([data_path]);
    fs::write(&manifest, serde_json::to_vec_pretty(&spec).unwrap()).unwrap();
    git(root.path(), &["add", "tests"]);
    git(
        root.path(),
        &["commit", "-qm", "register synthetic fixture data as a gate"],
    );
    let (output, summary, report) = run_rust_local_gates_with_tools(
        &root,
        "retired-shell-route",
        "HEAD~1",
        &manifest,
        30,
        &["bash"],
        None,
    );
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(summary["passed"], false);
    assert!(
        summary["diagnostic"]
            .as_str()
            .unwrap()
            .contains("retired shell gate entry"),
        "{summary}"
    );
    assert_eq!(report["failurePhase"], "preflight");
    assert_eq!(report["launchedGateIds"], json!([]));
    assert!(!root.path().join("target/gate-started").exists());
    assert!(!root.path().join("target/dependent-gate-started").exists());
}

#[test]
fn rust_local_entry_rejects_new_first_party_script_before_gate_launch() {
    let root = fixture(
        "/usr/bin/touch target/gate-started",
        "/usr/bin/touch target/dependent-gate-started",
        "Cargo.toml",
    );
    fs::write(
        root.path().join("tests/ci/new_helper.sh"),
        "#!/bin/sh\nprintf synthetic\n",
    )
    .expect("new synthetic script");
    git(root.path(), &["add", "tests/ci/new_helper.sh"]);
    git(
        root.path(),
        &["commit", "-qm", "add prohibited synthetic script"],
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let (output, summary, report) =
        run_rust_local_gates(&root, "script-policy", "HEAD~2", &manifest, 30, None);
    assert!(!output.status.success());
    assert_eq!(summary["passed"], false);
    assert!(
        summary["diagnostic"]
            .as_str()
            .unwrap()
            .contains("tests/ci/new_helper.sh")
    );
    assert_eq!(report["state"], "failed");
    assert_eq!(report["failurePhase"], "preflight");
    assert_eq!(report["launchedGateIds"], json!([]));
    assert!(!root.path().join("target/gate-started").exists());
    assert!(!root.path().join("target/dependent-gate-started").exists());

    git(root.path(), &["rm", "tests/ci/new_helper.sh"]);
    fs::write(
        root.path().join("retained.rs"),
        "fn retained() {} // inherited\n",
    )
    .unwrap();
    git(root.path(), &["add", "retained.rs"]);
    git(root.path(), &["commit", "-qm", "add retained Rust source"]);
    let (output, summary, report) =
        run_rust_local_gates(&root, "comment-policy", "HEAD", &manifest, 30, None);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(summary["passed"], false);
    assert!(
        summary["diagnostic"]
            .as_str()
            .unwrap()
            .contains("retained.rs:1")
    );
    assert_eq!(report["state"], "failed");
    assert_eq!(report["failurePhase"], "preflight");
    assert_eq!(report["launchedGateIds"], json!([]));
    assert!(!root.path().join("target/gate-started").exists());
    assert!(!root.path().join("target/dependent-gate-started").exists());
}

#[test]
fn registered_source_policy_allows_documentation_and_declarative_files() {
    let (allowed, _fixture_tools, _) = native_dispatch_fixture(
        &["touch", "target/gate-started"],
        &["touch", "target/dependent-gate-started"],
        "seed.txt",
    );
    fs::create_dir_all(allowed.path().join("docs")).unwrap();
    fs::write(allowed.path().join("docs/example.md"), "document\n").unwrap();
    fs::write(allowed.path().join("tests/ci/settings.json"), "{}\n").unwrap();
    fs::write(
        allowed.path().join("literal.rs"),
        r##"const URL: &str = "https://example.invalid";
const MARKERS: &str = r#"// literal /* literal */"#;
"##,
    )
    .unwrap();
    fs::create_dir_all(allowed.path().join("config")).unwrap();
    fs::write(
        allowed.path().join("config/settings.toml"),
        "enabled = true\n",
    )
    .unwrap();
    git(allowed.path(), &["add", "."]);
    git(
        allowed.path(),
        &["commit", "-qm", "add allowed source data"],
    );
    #[cfg(target_os = "linux")]
    let (output, report) = run_hosted_gate_runner(&allowed, "allowed", "HEAD~2");
    #[cfg(not(target_os = "linux"))]
    let (output, _, report) = run_rust_local_gates_with_tools(
        &allowed,
        "allowed",
        "HEAD~2",
        &allowed
            .path()
            .join("tests/ci/repository_gate_manifest.json"),
        30,
        &[],
        None,
    );
    assert!(
        output.status.success(),
        "hosted runner stdout: {}; stderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(report["state"], "passed");
    assert_eq!(report["executionOrder"], json!(["gate_a", "gate_b"]));
    assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
    for gate in report["gates"].as_array().unwrap() {
        assert_eq!(gate["state"], "passed");
        assert_eq!(gate["exitCode"], 0);
    }
    assert!(allowed.path().join("target/gate-started").exists());
    assert!(
        allowed
            .path()
            .join("target/dependent-gate-started")
            .exists()
    );
}

#[test]
fn registered_source_policy_rejects_ordinary_script_additions_before_launch() {
    for (label, files, base, rejected_path) in [
        (
            "new-script",
            vec![("tests/ci/new_helper.py", b"print('fixture')\n".as_slice())],
            "HEAD~2",
            "tests/ci/new_helper.py",
        ),
        (
            "restored-script",
            vec![(
                "tests/release/version_consistency.sh",
                b"#!/bin/sh\nprintf fixture\n".as_slice(),
            )],
            "HEAD~2",
            "tests/release/version_consistency.sh",
        ),
        (
            "inherited-rust-comment",
            vec![("retained.rs", b"fn retained() {} // inherited\n".as_slice())],
            "HEAD",
            "retained.rs:1",
        ),
    ] {
        let root = fixture(
            "mkdir -p target && touch target/gate-started",
            "mkdir -p target && touch target/dependent-gate-started",
            "seed.txt",
        );
        for (path, bytes) in files {
            let destination = root.path().join(path);
            fs::create_dir_all(destination.parent().unwrap()).unwrap();
            fs::write(destination, bytes).unwrap();
            git(root.path(), &["add", path]);
        }
        git(root.path(), &["commit", "-qm", "add source policy fixture"]);
        #[cfg(target_os = "linux")]
        let (output, report, failure_code, diagnostic) = {
            let (output, report) = run_hosted_gate_runner(&root, label, base);
            let diagnostic = report["failureMessage"].clone();
            (output, report, "rust_only_source_policy_failed", diagnostic)
        };
        #[cfg(not(target_os = "linux"))]
        let (output, report, failure_code, diagnostic) = {
            let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
            let (output, summary, report) = run_rust_local_gates_with_tools(
                &root,
                label,
                base,
                &manifest,
                30,
                &["mkdir", "touch"],
                None,
            );
            (
                output,
                report,
                "gate_runner_preflight_failed",
                summary["diagnostic"].clone(),
            )
        };
        assert_eq!(output.status.code(), Some(1), "{label}: {output:?}");
        assert_eq!(report["state"], "failed", "{label}");
        assert_eq!(report["failurePhase"], "preflight", "{label}");
        assert_eq!(report["failureRoots"][0]["code"], failure_code);
        assert!(
            diagnostic.as_str().unwrap().contains(rejected_path),
            "{diagnostic}"
        );
        assert_eq!(report["launchedGateIds"], json!([]));
        assert!(!root.path().join("target/gate-started").exists());
        assert!(!root.path().join("target/dependent-gate-started").exists());

        #[cfg(target_os = "linux")]
        if label == "inherited-rust-comment" {
            let (release, report) =
                run_hosted_gate_runner_for_stage(&root, "release-comment-policy", base, "release");
            assert_eq!(release.status.code(), Some(1), "{release:?}");
            assert_eq!(
                report["failureRoots"][0]["code"],
                "rust_only_source_policy_failed"
            );
            assert!(
                report["failureMessage"]
                    .as_str()
                    .unwrap()
                    .contains(rejected_path)
            );
            assert_eq!(report["launchedGateIds"], json!([]));
        }
    }
}

#[test]
fn registered_source_policy_observes_candidate_metadata_without_dispatch() {
    let (files, rejected_path) = (
        vec![
            (
                "tests/ci/script-policy-allowlist.json",
                br#"{"allowed":["tests/ci/new_helper.sh"]}"#.as_slice(),
            ),
            (
                "tests/ci/new_helper.sh",
                b"#!/bin/sh\nprintf fixture\n".as_slice(),
            ),
        ],
        "tests/ci/new_helper.sh",
    );
    let root = fixture(
        "mkdir -p target && touch target/gate-started",
        "mkdir -p target && touch target/dependent-gate-started",
        "seed.txt",
    );
    for (path, bytes) in files {
        let destination = root.path().join(path);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::write(destination, bytes).unwrap();
        git(root.path(), &["add", path]);
    }
    git(
        root.path(),
        &["commit", "-qm", "add prohibited first-party script"],
    );
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__first-party-script-policy", "--repo"])
        .arg(root.path())
        .args(["--base", "HEAD~2", "--head", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains(rejected_path));
    assert!(!root.path().join("target/gate-started").exists());
    assert!(!root.path().join("target/dependent-gate-started").exists());
}

#[test]
fn exact_clean_no_change_development_does_not_launch_gates() {
    let root = fixture(
        "printf launched > target/gate-started",
        "true",
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let (output, summary, report) =
        run_rust_local_gates(&root, "verified-no-change", "HEAD", &manifest, 30, None);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(summary["gateReportState"], "not_applicable");
    assert_eq!(summary["passed"], false);
    assert_eq!(summary["complete"], false);
    assert_eq!(report["notApplicableReason"], "verified_no_change");
    let handoff = &report["impactHandoff"];
    let omissions = handoff["omittedGates"].as_array().unwrap();
    assert!(!omissions.is_empty());
    assert!(
        omissions
            .iter()
            .all(|gate| gate["reason"] == "verified_no_change")
    );
    assert_eq!(summary["omittedGates"], handoff["omittedGates"]);
    assert!(report["route"].get("omittedGates").is_none());
    assert_eq!(report["launchedGateIds"], json!([]));
    assert_eq!(report["gates"], json!([]));
    assert!(!root.path().join("target/gate-started").exists());

    let mut development = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    clear_governance_hosted_context(&mut development);
    local_test_environment::isolate(&mut development);
    let output = development
        .args(["__development-impact", "--repo"])
        .arg(root.path())
        .args(["--base", "HEAD", "--manifest"])
        .arg(&manifest)
        .args(["--binary", env!("CARGO_BIN_EXE_ai-cockpit"), "--output-dir"])
        .arg(root.path().join("target/verified-development"))
        .arg("--result")
        .arg(root.path().join("target/verified-development-result.json"))
        .current_dir(root.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let development: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(development["gateReportState"], "not_applicable");
    assert_eq!(development["noTestsNeeded"], true);
    assert_eq!(development["coverageClaimed"], false);
    assert_eq!(development["passed"], false);
    assert!(!root.path().join("target/gate-started").exists());

    let dirty = root.path().join("not-committed.txt");
    fs::write(&dirty, "uncommitted input").unwrap();
    let (output, summary, _) =
        run_rust_local_gates(&root, "dirty-not-no-change", "HEAD", &manifest, 30, None);
    assert_eq!(output.status.code(), Some(1));
    assert_ne!(summary["noTestsNeeded"], true);
    assert!(!root.path().join("target/gate-started").exists());
    fs::remove_file(dirty).unwrap();

    let action = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["local-gates", "--repo"])
        .arg(root.path())
        .arg("--manifest")
        .arg(&manifest)
        .args([
            "--base",
            "HEAD",
            "--final-candidate",
            "--report",
            "target/final-candidate.json",
        ])
        .current_dir(root.path())
        .output()
        .unwrap();
    assert!(action.status.success(), "{action:?}");
    let final_report: Value =
        serde_json::from_slice(&fs::read(root.path().join("target/final-candidate.json")).unwrap())
            .unwrap();
    assert_eq!(final_report["launchedGateIds"], json!(["gate_a", "gate_b"]));
    assert!(root.path().join("target/gate-started").exists());
}

#[test]
fn missing_impact_reports_the_validated_local_route_without_launching() {
    let root = fixture(
        "printf launched > target/gate-started",
        "true",
        "Cargo.toml",
    );
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let route_path = root.path().join("target/route.json");
    let plan = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["gate-plan", "--repo"])
        .arg(root.path())
        .arg("--manifest")
        .arg(&manifest)
        .args(["--base", "HEAD~1", "--stage", "pre_ci", "--receipt"])
        .arg(&route_path)
        .output()
        .expect("plan ordinary route");
    assert!(
        plan.status.success(),
        "{}",
        String::from_utf8_lossy(&plan.stderr)
    );
    let route: Value = serde_json::from_slice(&plan.stdout).expect("planned route");
    let impact = root.path().join("target/absent-impact.json");
    let (output, summary, report) = run_rust_local_gates(
        &root,
        "missing-impact",
        "HEAD~1",
        &manifest,
        30,
        Some((&route_path, &impact)),
    );
    let detail = format!(
        "read impact receipt: {}",
        std::fs::metadata(&impact).unwrap_err()
    );
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(summary["passed"], false);
    assert_eq!(
        report,
        json!({
            "schemaVersion": 2, "state": "failed", "failurePhase": "preflight",
            "failureMessage": detail,
            "failureRoots": [{"code":"gate_runner_preflight_failed","gateId":"preflight","stage":"preflight","remediation":"repair the route, manifest, Contract, or bound evidence before rerunning"}],
            "launchedGateIds": [], "gates": [],
            "route": {"manifestDigest":route["manifestDigest"],"receiptDigest":route["receiptDigest"],"requiredGateIds":route["requiredGateIds"],"executionOrder":route["executionOrder"],"selectedProfile":route["selectedProfile"]}
        })
    );
    assert!(!root.path().join("target/gate-started").exists());
}

#[path = "../common/coverage/two_packages.rs"]
mod development_packages;

#[test]
fn hosted_draft_full_workspace_covers_all_shards_and_rejects_failed_shard() {
    let root = workspace_package_fixture("assert_eq!(2 + 2, 4);");
    let repository = root.path();
    development_packages::create(repository);
    git(repository, &["add", "."]);
    git(
        repository,
        &["commit", "-qm", "bind the complete workspace fixture"],
    );
    let read = |relative: &str| -> Value {
        serde_json::from_slice(&fs::read(repository.join(relative)).unwrap()).unwrap()
    };
    let (output, result, _) = run_development_with_path(
        &root,
        "draft-shards",
        DevelopmentMode::HostedDraft,
        Some(120),
        None,
    );
    assert!(output.status.success(), "{output:?}: {result}");
    assert_eq!(result["impactMode"], "full");
    assert_eq!(result["complete"], false);
    let timings =
        fs::read_to_string(repository.join("target/draft-shards/gate-timings.jsonl")).unwrap();
    let timing: Value = serde_json::from_str(timings.trim()).unwrap();
    assert_eq!(timing["gateId"], "workspace_package_tests");
    assert_eq!(timing["state"], "passed");
    assert_eq!(timing["headRevision"], result["headRevision"]);
    assert_eq!(timing["routeReceiptDigest"], result["routeReceiptDigest"]);
    assert!(timing["elapsedMs"].as_u64().is_some());
    let combined = read("target/draft-shards/workspace-shards.json");
    assert_eq!(combined["state"], "passed");
    assert_eq!(combined["complete"], false);
    assert_eq!(combined["headRevision"], result["headRevision"]);
    assert_eq!(
        combined["impactReceiptDigest"],
        result["impactReceiptDigest"]
    );
    let shards = combined["shards"].as_array().unwrap();
    assert_eq!(shards.len(), 2);
    assert_eq!(shards[0]["packages"], json!(["alpha"]));
    assert_eq!(shards[1]["packages"], json!(["beta"]));
    for (index, package) in ["alpha", "beta"].into_iter().enumerate() {
        let report = read(&format!("target/draft-shards/workspace-shard-{index}.json"));
        let groups = report["groups"].as_array().unwrap();
        assert!(!groups.is_empty());
        assert!(
            groups
                .iter()
                .all(|group| group["package"] == package && group["state"] == "passed")
        );
        assert_eq!(report["groupTimeoutSeconds"], 900);
        assert_eq!(report["timing"]["schedule"], "independent");
    }

    fs::write(
        repository.join("beta/src/lib.rs"),
        "#[test] fn failure() { panic!(\"fixture fails\"); }",
    )
    .unwrap();
    git(repository, &["add", "beta/src/lib.rs"]);
    git(
        repository,
        &[
            "commit",
            "-qm",
            "introduce a fixture failure in the second shard",
        ],
    );
    let (output, result, _) = run_development_with_path(
        &root,
        "draft-shard-failure",
        DevelopmentMode::HostedDraft,
        Some(120),
        None,
    );
    assert!(!output.status.success(), "{output:?}: {result}");
    assert_eq!(result["passed"], false);
    assert!(
        !repository
            .join("target/draft-shard-failure/workspace-shards.json")
            .exists()
    );
    assert_eq!(
        read("target/draft-shard-failure/workspace-shard-0.json")["state"],
        "passed"
    );
    assert_eq!(
        read("target/draft-shard-failure/workspace-shard-1.json")["state"],
        "failed"
    );
}

#[test]
fn development_package_route_uses_rust_for_subset_and_unmapped_full_inventory() {
    let root = workspace_package_fixture("assert_eq!(2 + 2, 4);");
    development_packages::create(root.path());
    fs::create_dir(root.path().join("crates")).expect("workspace member directory");
    for name in ["alpha", "beta"] {
        fs::rename(
            root.path().join(name),
            root.path().join("crates").join(name),
        )
        .expect("move fixture package to classified workspace source");
    }
    fs::write(
        root.path().join("Cargo.toml"),
        "[workspace]\nresolver = \"2\"\nmembers = [\"crates/alpha\", \"crates/beta\"]\n",
    )
    .expect("workspace with classified members");
    let lock = Command::new("cargo")
        .args(["generate-lockfile", "--offline"])
        .current_dir(root.path())
        .output()
        .expect("generate local fixture lockfile");
    assert!(lock.status.success(), "{lock:?}");
    let manifest = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut gate_plan: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    gate_plan["pathProfiles"]["standard"] = json!(["crates/**", "README.md"]);
    fs::write(&manifest, serde_json::to_vec_pretty(&gate_plan).unwrap()).unwrap();
    git(root.path(), &["add", "."]);
    git(root.path(), &["commit", "-qm", "two package fixture"]);

    for (path, label, impact_mode) in [
        ("crates/alpha/src/lib.rs", "subset", "incremental"),
        ("README.md", "unmapped", "incremental"),
        ("seed.txt", "full", "full"),
    ] {
        let is_subset = label == "subset";
        let changed = root.path().join(path);
        let mut content = if is_subset {
            fs::read_to_string(&changed).expect("existing fixture member source")
        } else {
            String::new()
        };
        content.push('\n');
        fs::write(&changed, content).expect("write committed fixture edit");
        git(root.path(), &["add", path]);
        git(root.path(), &["commit", "-qm", "development fixture edit"]);
        let full_receipt = root.path().join("target/workspace-package-coverage.json");
        if full_receipt.exists() {
            fs::remove_file(full_receipt).expect("clear previous successful full run");
        }

        let (output, result, gates) = run_development(&root, label, true, 120);
        assert!(
            output.status.success(),
            "{result}: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(result["impactMode"], impact_mode, "{label}: {result}");
        assert_eq!(result["coverage"], "development_partial");
        assert_eq!(result["complete"], false);
        assert!(
            root.path()
                .join("target")
                .join(label)
                .join("native-gate-summary.json")
                .is_file()
        );
        assert_eq!(
            result["selectedGateIds"],
            json!(["workspace_package_tests"])
        );
        assert_eq!(gates["launchedGateIds"], json!(["workspace_package_tests"]));
        let relative = if is_subset {
            assert!(result["packagePlan"].is_string(), "{result}");
            "target/subset/package-report.json"
        } else {
            assert!(result["packagePlan"].is_null(), "{result}");
            "target/workspace-package-coverage.json"
        };
        let routed_manifest: Value = serde_json::from_slice(
            &fs::read(
                root.path()
                    .join("target")
                    .join(label)
                    .join("package-manifest.json"),
            )
            .expect("rewritten development manifest"),
        )
        .expect("package route manifest JSON");
        let route = routed_manifest["gates"][0]["command"].as_array().unwrap();
        assert_eq!(route[0], env!("CARGO_BIN_EXE_ai-cockpit"));
        assert_eq!(route[1], "__workspace-package-tests");
        assert_eq!(route[2], "--repo");
        assert_eq!(
            route[3],
            root.path().canonicalize().unwrap().display().to_string()
        );
        assert_eq!(route.iter().any(|part| part == "--plan"), is_subset);
        let report: Value = serde_json::from_slice(
            &fs::read(root.path().join(relative)).expect("native workspace package receipt"),
        )
        .expect("package receipt JSON");
        if is_subset {
            assert_eq!(report["state"], "partial");
            assert_eq!(report["planned"], json!(["alpha"]));
            assert_eq!(report["executed"], json!(["alpha"]));
            assert_eq!(report["omitted"], json!(["beta"]));
            assert_eq!(report["complete"], false);
            assert_eq!(
                report["impactReceiptDigest"],
                gates["route"]["impactReceiptDigest"]
            );
            assert_eq!(
                gates["gates"][0]["command"],
                routed_manifest["gates"][0]["command"]
            );
            assert_eq!(gates["gates"][0]["exitCode"], 0);
            let receipts = gate_receipts(&root, label, &gates);
            assert_eq!(receipts[0]["route"], gates["route"]);
            assert_eq!(receipts[0]["command"], gates["gates"][0]["command"]);
        } else {
            assert_eq!(report["state"], "passed");
            assert_eq!(report["planned"], json!(["alpha", "beta"]));
            assert_eq!(report["executed"], json!(["alpha", "beta"]));
        }
    }
    let mut gate_plan: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    gate_plan["gates"].as_array_mut().unwrap().push(json!({
        "category": "ci",
        "command": ["/bin/sh", "-c", "printf 'unexpected' > target/subset-dependent-ran"],
        "dependsOn": ["workspace_package_tests"],
        "id": "z_package_consumer",
        "minimumProfile": "light",
        "impactInputs": ["crates/**"]
    }));
    fs::write(&manifest, serde_json::to_vec_pretty(&gate_plan).unwrap()).unwrap();
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(
        root.path(),
        &["commit", "-qm", "declare subset fixture dependency"],
    );
    let alpha = root.path().join("crates/alpha/src/lib.rs");
    let mut source = fs::read_to_string(&alpha).unwrap();
    source.push_str("\n#[cfg(test)] #[test] fn fixture_failure() { assert_eq!(2 + 2, 5); }\n");
    fs::write(alpha, source).unwrap();
    git(root.path(), &["add", "crates/alpha/src/lib.rs"]);
    git(
        root.path(),
        &["commit", "-qm", "fail selected fixture package"],
    );
    let (output, result, gates) = run_development(&root, "subset-failed", true, 120);
    assert_eq!(output.status.code(), Some(1), "{output:?} {result}");
    assert_eq!(result["passed"], false);
    assert_eq!(gates["state"], "failed");
    assert_eq!(
        gates["executionOrder"],
        json!(["workspace_package_tests", "z_package_consumer"])
    );
    assert_eq!(gates["launchedGateIds"], json!(["workspace_package_tests"]));
    assert_eq!(gates["gates"][0]["state"], "failed");
    assert_eq!(gates["gates"][0]["exitCode"], 1);
    assert_eq!(gates["gates"][1]["state"], "blocked");
    assert_eq!(
        gates["gates"][1]["blockedBy"],
        json!(["workspace_package_tests"])
    );
    assert!(!root.path().join("target/subset-dependent-ran").exists());
    let failure: Value = serde_json::from_slice(
        &fs::read(root.path().join("target/subset-failed/package-report.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(failure["state"], "failed");
    assert_eq!(failure["planned"], json!(["alpha"]));
    assert_eq!(failure["omitted"], json!(["beta"]));
    assert_eq!(failure["executed"], json!([]));
    assert_eq!(
        failure["impactReceiptDigest"],
        gates["route"]["impactReceiptDigest"]
    );
    assert!(
        failure["diagnostic"]
            .as_str()
            .unwrap()
            .contains("canonical selected package coverage failed")
    );

    let forbidden = "crates/alpha/first-party-policy-fixture.sh";
    fs::write(root.path().join(forbidden), "#!/bin/sh\nexit 0\n").unwrap();
    git(root.path(), &["add", forbidden]);
    git(
        root.path(),
        &["commit", "-qm", "new first-party script fixture"],
    );
    let (output, result, report) = run_development(&root, "policy-rejected", false, 120);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let diagnostic = result["diagnostic"].as_str().unwrap();
    assert!(
        diagnostic.contains("new first-party Python or shell script detected")
            && diagnostic.contains(forbidden),
        "{diagnostic}"
    );
    assert_eq!(report["state"], "failed");
    assert_eq!(report["failurePhase"], "preflight");
    assert_eq!(
        report["failureRoots"][0]["code"],
        "gate_runner_preflight_failed"
    );
    assert_eq!(report["launchedGateIds"], json!([]));
    assert!(
        !root
            .path()
            .join("target/policy-rejected/package-report.json")
            .exists(),
        "{result}"
    );
}

pub(super) fn source_merge_route(root: &std::path::Path, stage: &str) -> std::path::PathBuf {
    let route = root.join("target/merge-fixture/route.json");
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    clear_governance_hosted_context(&mut command);
    local_test_environment::isolate(&mut command);
    let result = command
        .args(["gate-plan", "--repo"])
        .arg(root)
        .args([
            "--manifest",
            "tests/ci/repository_gate_manifest.json",
            "--base",
            "HEAD~1",
            "--head",
            "HEAD",
            "--stage",
            stage,
            "--receipt",
        ])
        .arg(&route)
        .current_dir(root)
        .output()
        .expect("plan a fixture route through the ordinary Runtime");
    assert!(result.status.success(), "{result:?}");
    route
}

fn run_source_merge(root: &tempfile::TempDir, route: &std::path::Path) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    clear_governance_hosted_context(&mut command);
    local_test_environment::isolate(&mut command);
    command
        .args(["local-gates", "--repo"])
        .arg(root.path())
        .args([
            "--stage",
            "merge",
            "--manifest",
            "tests/ci/repository_gate_manifest.json",
            "--route-receipt",
        ])
        .arg(route)
        .args([
            "--report",
            "target/native-merge/report.json",
            "--timeout-seconds",
            "30",
        ])
        .current_dir(root.path())
        .env("PATH", local_gate_tool_path(root, &[]))
        .output()
        .expect("run source-only merge with no Python on PATH")
}

#[test]
fn source_merge_dispatch_binds_order_dependencies_and_route_receipts() {
    let (root, _fixture_tools, executable) = source_only_documentation_fixture();
    let repo = root.path();
    let manifest = repo.join("tests/ci/repository_gate_manifest.json");
    let mut document: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    document["gates"][1]["dependsOn"] = json!(["ci_repository_prechecks"]);
    document["gates"].as_array_mut().unwrap().push(json!({
        "id":"ci_repository_prechecks", "category":"ci", "minimumProfile":"light",
        "command": native_dispatch_command(&executable, &["exit", "8"])
    }));
    document["gates"].as_array_mut().unwrap().push(json!({
        "id":"gate_after_failed_precheck", "category":"ci", "minimumProfile":"light",
        "dependsOn":["ci_repository_prechecks"],
        "command": native_dispatch_command(&executable, &["exit", "99"])
    }));
    document["gates"]
        .as_array_mut()
        .unwrap()
        .sort_by(|a, b| a["id"].as_str().cmp(&b["id"].as_str()));
    fs::write(&manifest, serde_json::to_vec(&document).unwrap()).unwrap();
    git(repo, &["add", "tests/ci/repository_gate_manifest.json"]);
    git(
        repo,
        &["commit", "-qm", "observe prerequisite failure in merge"],
    );
    let route = source_merge_route(repo, "merge");
    let plan: Value = serde_json::from_slice(&fs::read(&route).unwrap()).unwrap();
    let native = run_source_merge(&root, &route);
    assert_eq!(native.status.code(), Some(1), "{native:?}");
    let report: Value =
        serde_json::from_slice(&fs::read(repo.join("target/native-merge/report.json")).unwrap())
            .unwrap();
    assert_eq!(report["state"], "failed");
    assert_eq!(report["executionOrder"], plan["executionOrder"], "{report}");
    for field in [
        "manifestDigest",
        "receiptDigest",
        "selectedProfile",
        "requiredGateIds",
        "executionOrder",
    ] {
        assert_eq!(report["route"][field], plan[field], "{field}");
    }
    assert_eq!(
        report["launchedGateIds"],
        json!(["ci_repository_prechecks", "docs_acceptance"])
    );
    for (id, state, exit_code) in [
        ("ci_repository_prechecks", "failed", json!(8)),
        (
            "docs_closed_work_item_promotion",
            "not_applicable",
            Value::Null,
        ),
        ("docs_acceptance", "passed", json!(0)),
        ("gate_after_failed_precheck", "blocked", Value::Null),
    ] {
        let gate = report["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == id)
            .unwrap_or_else(|| panic!("missing gate {id} in {report}"));
        assert_eq!(gate["state"], state, "{id}");
        assert_eq!(
            gate.get("exitCode").unwrap_or(&Value::Null),
            &exit_code,
            "{id}"
        );
        if state == "blocked" {
            assert_eq!(gate["blockedBy"], json!(["ci_repository_prechecks"]));
            assert_eq!(gate["failureCode"], "prerequisite_failed");
        }
        if state == "not_applicable" {
            assert_eq!(
                gate["notApplicableReason"],
                "unattached_source_no_terminal_records"
            );
        }
    }
    let receipts = gate_receipts(&root, "native-merge", &report);
    for (receipt, gate) in receipts
        .as_array()
        .unwrap()
        .iter()
        .zip(report["gates"].as_array().unwrap())
    {
        assert_eq!(receipt["route"], report["route"]);
        assert_eq!(receipt["gateId"], gate["id"]);
        assert_eq!(receipt["state"], gate["state"]);
        assert_eq!(receipt["command"], gate["command"]);
        assert_eq!(receipt["exitCode"], gate["exitCode"]);
    }
}

#[test]
fn source_merge_rejects_a_development_plan_and_partial_governance() {
    let (root, _fixture_tools, _) = source_only_documentation_fixture();
    let development = source_merge_route(root.path(), "task");
    let rejected = run_source_merge(&root, &development);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stdout).contains("merge route receipt"),
        "{rejected:?}"
    );
    fs::create_dir(root.path().join(".ai")).unwrap();
    fs::write(root.path().join(".ai/project.json"), b"{}").unwrap();
    git(root.path(), &["add", ".ai/project.json"]);
    git(
        root.path(),
        &[
            "commit",
            "-qm",
            "unrecognized governance is not source-only",
        ],
    );
    let merge = source_merge_route(root.path(), "merge");
    let rejected = run_source_merge(&root, &merge);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stdout).contains("unattached source"),
        "{rejected:?}"
    );
    assert!(
        !root
            .path()
            .join("target/native-merge/repository-gate-receipts")
            .exists()
    );
}

#[test]
fn source_merge_refuses_a_checkout_with_runtime_archived_work() {
    let (root, _fixture_tools, _) = source_only_documentation_fixture();
    let repo = root.path();
    let item = "WI-893000-merge-archive-fixture";
    let run = |verb: &str, args: &[&str]| {
        let output = Command::new(crate::stable_fixture_cli::path())
            .args([verb, "--repo"])
            .arg(repo)
            .args(args)
            .current_dir(repo)
            .output()
            .expect("run normal archive lifecycle");
        assert!(output.status.success(), "{verb}: {output:?}");
    };
    run("attach", &[]);
    run(
        "start",
        &[
            "--deliverable",
            "repository_work",
            "--id",
            item,
            "--intent",
            "exercise merge admission with archived local work",
            "--goal",
            "reject archived checkouts before gates run",
            "--scope",
            ".ai/**",
            "--authority",
            "authorized",
        ],
    );
    let contract = format!(".ai/work-items/active/{item}.contract.json");
    run("preflight", &["--contract", &contract]);
    run("checkpoint", &["--id", item]);
    run("verify", &["--work-item", item, "--command", "true"]);
    run("finish", &["--id", item]);
    run("archive", &["--id", item]);

    let archive = repo.join(format!(".ai/work-items/archive/{item}.archive.json"));
    let before = fs::read(&archive).expect("Runtime-generated archive");
    let outcome: Value = serde_json::from_slice(&before).expect("archive JSON");
    assert_eq!(outcome["state"], "archived");
    assert_eq!(outcome["workItemId"], item);
    assert!(
        !repo
            .join(format!(".ai/decisions/{item}.close.json"))
            .exists()
    );
    git(repo, &["add", "--", ".ai"]);
    git(repo, &["commit", "-qm", "record fixture archive"]);

    let route = source_merge_route(repo, "merge");
    let rejected = run_source_merge(&root, &route);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    let diagnostic = String::from_utf8_lossy(&rejected.stdout);
    assert!(
        diagnostic.contains("local merge requires an unattached source checkout"),
        "{rejected:?}"
    );
    assert!(
        !repo
            .join("target/native-merge/repository-gate-receipts")
            .exists()
    );
    assert_eq!(fs::read(archive).unwrap(), before);
    eprintln!("archived checkout merge exited 1 before gate receipts: {diagnostic}");
}

#[test]
fn task_dispatch_preserves_the_development_receipt_binding() {
    let (root, _fixture_tools, _) = native_dispatch_fixture(
        &["output", "task first", "0"],
        &["output", "task second", "0"],
        "fixtures/change.txt",
    );
    let repo = root.path();
    let route = source_merge_route(repo, "task");
    let impact = repo.join("target/merge-fixture/impact.json");
    let runtime = env!("CARGO_BIN_EXE_ai-cockpit");
    let missing_impact = Command::new(runtime)
        .args(["local-gates", "--repo"])
        .arg(repo)
        .args([
            "--stage",
            "task",
            "--manifest",
            "tests/ci/repository_gate_manifest.json",
            "--route-receipt",
        ])
        .arg(&route)
        .current_dir(repo)
        .output()
        .unwrap();
    assert_eq!(missing_impact.status.code(), Some(2), "{missing_impact:?}");
    let planned = Command::new(runtime)
        .args(["impact-plan", "--repo"])
        .arg(repo)
        .args([
            "--manifest",
            "tests/ci/repository_gate_manifest.json",
            "--route-receipt",
        ])
        .arg(&route)
        .arg("--receipt")
        .arg(&impact)
        .arg("--final-candidate")
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(planned.status.success(), "{planned:?}");
    let output = Command::new(runtime)
        .args(["local-gates", "--repo"])
        .arg(repo)
        .args([
            "--stage",
            "task",
            "--manifest",
            "tests/ci/repository_gate_manifest.json",
            "--route-receipt",
        ])
        .arg(route)
        .arg("--impact-receipt")
        .arg(&impact)
        .args([
            "--final-candidate",
            "--report",
            "target/task/report.json",
            "--timeout-seconds",
            "30",
        ])
        .env("PATH", local_gate_tool_path(&root, &[]))
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let read = |file: &std::path::Path| -> Value {
        serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
    };
    let report = read(&repo.join("target/task/report.json"));
    let impact = read(&impact);
    assert_eq!(
        report["route"]["impactReceiptDigest"],
        impact["receiptDigest"]
    );
    assert_eq!(report["executionOrder"], impact["executionOrder"]);
    assert_eq!(report["launchedGateIds"], json!(["gate_a", "gate_b"]));
    assert_eq!(report["state"], "passed");
}

#[test]
fn light_reference_gate_uses_its_selected_runtime_not_the_caller_override() {
    let fixture_tool = tempfile::tempdir().unwrap();
    let probe = native_fixture::compile(
        fixture_tool.path(),
        "reference-runtime-probe",
        r#"use std::{env, fs};
fn main() {
    let expected = env::args_os().nth(1).expect("current Runtime path");
    let actual = env::var_os("AI_COCKPIT_INTERFACE_DESCRIPTION_BIN").expect("bound reference Runtime");
    assert_eq!(fs::canonicalize(actual).unwrap(), fs::canonicalize(expected).unwrap());
}"#,
    );
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let root = fixture_with_gate_commands(
        native_dispatch_command(&probe, &[binary]),
        native_dispatch_command(&probe, &[binary]),
        "docs/seed.md",
        false,
    );
    let manifest_path = root.path().join("tests/ci/repository_gate_manifest.json");
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["gates"] = json!([{
        "category": "docs",
        "command": native_dispatch_command(&probe, &[binary]),
        "dependsOn": [],
        "id": cockpit_verification::gate_plan::INTERFACE_REFERENCE_GENERATION_GATE_ID,
        "minimumProfile": "light",
        "impactInputs": ["**"]
    }]);
    fs::write(&manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    git(
        root.path(),
        &["add", "tests/ci/repository_gate_manifest.json"],
    );
    git(
        root.path(),
        &["commit", "-qm", "register light reference gate fixture"],
    );
    fs::write(
        root.path().join("docs/seed.md"),
        "changed reference input\n",
    )
    .unwrap();
    git(root.path(), &["add", "docs/seed.md"]);
    git(
        root.path(),
        &["commit", "-qm", "change only reference input"],
    );
    let tools = local_gate_tool_path(&root, &[]);
    let output = Command::new(binary)
        .args(["local-gates", "--repo"])
        .arg(root.path())
        .arg("--manifest")
        .arg(&manifest_path)
        .args([
            "--base",
            "HEAD~1",
            "--report",
            "target/references/gates.json",
            "--result",
            "target/references/result.json",
            "--timeout-seconds",
            "60",
        ])
        .env("PATH", tools)
        .env(
            cockpit_cli::INTERFACE_REFERENCE_BINARY_ENV,
            root.path().join("wrong-runtime"),
        )
        .current_dir(root.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(
        &fs::read(root.path().join("target/references/gates.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        report["gates"][0]["id"],
        cockpit_verification::gate_plan::INTERFACE_REFERENCE_GENERATION_GATE_ID
    );
    assert_eq!(report["route"]["selectedProfile"], "light");
    assert_eq!(report["gates"][0]["state"], "passed");
}

#[test]
fn unconfirmed_development_driver_cancellation_preserves_original_receipt() {
    use rustix::process::{Pid, Signal, kill_process};
    use std::time::{Duration, Instant};

    let root = fixture_with_gate_commands(json!(["true"]), json!(["false"]), "Cargo.toml", false);
    let output = root.path().join("target/development-pending");
    fs::create_dir_all(&output).unwrap();
    let (_tools, delegate) = native_dispatch_executable();
    let old = output.join("gates.json");
    fs::write(&old, b"original receipt").unwrap();
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let result = output.join("result.json");
    let mut child = Command::new(binary)
        .current_dir(root.path())
        .env("COCKPIT_DEV_TEST_RUNTIME", binary)
        .env("COCKPIT_DEV_TEST_MODE", "unconfirmed-driver")
        .args(["__development-impact", "--repo"])
        .arg(root.path())
        .args(["--base", "HEAD~1", "--manifest"])
        .arg(root.path().join("tests/ci/repository_gate_manifest.json"))
        .arg("--binary")
        .arg(&delegate)
        .arg("--output-dir")
        .arg(&output)
        .arg("--result")
        .arg(&result)
        .args(["--gate-timeout-seconds", "30"])
        .spawn()
        .unwrap();
    let launch_deadline = Instant::now() + Duration::from_secs(15);
    while !output.join("driver-started").exists() {
        assert!(child.try_wait().unwrap().is_none(), "driver did not start");
        assert!(
            Instant::now() < launch_deadline,
            "driver did not start before fixture cutoff"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    let cancelled = Instant::now();
    let owner = Pid::from_raw(i32::try_from(child.id()).unwrap()).unwrap();
    kill_process(owner, Signal::INT).unwrap();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(
            cancelled.elapsed() < Duration::from_secs(7),
            "owner cancellation did not return within grace"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(1));
    let result: Value = serde_json::from_slice(&fs::read(result).unwrap()).unwrap();
    assert_eq!(result["gateReportState"], "pending");
    assert_eq!(result["coverageClaimed"], false);
    assert_eq!(result["passed"], false);
    assert_eq!(
        result["failureRoots"][0]["code"],
        "development_owner_observation_pending"
    );
    assert_eq!(fs::read(old).unwrap(), b"original receipt");
    while !output.join("driver-settled").exists() {
        assert!(
            cancelled.elapsed() < Duration::from_secs(15),
            "fixture driver did not settle"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn development_planning_stall_is_bounded_without_replacing_gate_receipts() {
    use std::time::{Duration, Instant};

    let checkout = tempfile::tempdir().unwrap();
    let root = checkout.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    git(
        &root,
        &["config", "user.name", "Isolated Development Fixture"],
    );
    git(
        &root,
        &[
            "config",
            "user.email",
            "development-fixture@example.invalid",
        ],
    );
    git(&root, &["config", "commit.gpgsign", "false"]);
    fs::write(root.join(".gitignore"), "target/\n").unwrap();
    fs::write(root.join("manifest.json"), "{}").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-qm", "first"]);
    let output_dir = root.join("target/development");
    fs::create_dir_all(&output_dir).unwrap();
    let report = output_dir.join("gates.json");
    fs::write(&report, b"original gate receipt").unwrap();
    let (_tools, stalled) = native_dispatch_executable();

    let result = output_dir.join("result.json");
    let started = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .env("COCKPIT_DEV_TEST_MODE", "stalled-planning")
        .args(["__development-impact", "--repo"])
        .arg(&root)
        .args(["--base", "HEAD", "--manifest"])
        .arg(root.join("manifest.json"))
        .arg("--binary")
        .arg(&stalled)
        .arg("--output-dir")
        .arg(&output_dir)
        .arg("--result")
        .arg(&result)
        .args(["--gate-timeout-seconds", "3"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(output_dir.join("planner-started").exists());
    assert!(!output_dir.join("impact.json").exists());
    assert_eq!(fs::read(report).unwrap(), b"original gate receipt");
    let report: Value = serde_json::from_slice(&fs::read(result).unwrap()).unwrap();
    assert_eq!(report["passed"], false);
    assert_ne!(report["coverageClaimed"], true);
    assert!(
        report["diagnostic"].as_str().unwrap().contains("planning"),
        "{report}"
    );
}
