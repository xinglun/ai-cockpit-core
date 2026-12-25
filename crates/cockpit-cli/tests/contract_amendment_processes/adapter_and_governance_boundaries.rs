use super::*;

#[test]
fn amend_help_exposes_typed_request_and_preserves_legacy_adapter() {
    let output = run_cli(&["work-item", "amend", "--help"]);
    assert_success(&output, "work-item amend --help");
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("--request"), "typed request missing: {help}");
    assert!(help.contains("--input"), "legacy input missing: {help}");
    assert!(help.contains("--reason"), "legacy reason missing: {help}");
}

#[test]
fn typed_cli_and_mcp_share_receipt_and_read_history_without_writes() {
    let root = repository();
    let request = typed_request(root.path());
    let request_value = serde_json::to_value(&request).expect("request JSON");
    let request_directory = tempfile::tempdir().expect("request directory");
    let request_path = request_directory.path().join("typed-amendment.json");
    fs::write(
        &request_path,
        serde_json::to_vec_pretty(&request_value).expect("serialize request"),
    )
    .expect("write request");

    let cli = run_cli(&[
        "work-item",
        "amend",
        "--repo",
        root.path().to_str().expect("repository path"),
        "--id",
        WORK_ITEM_ID,
        "--request",
        request_path.to_str().expect("request path"),
    ]);
    assert_success(&cli, "typed CLI amendment");
    let mut cli_receipt: Value = serde_json::from_slice(&cli.stdout).expect("CLI receipt");
    cli_receipt
        .as_object_mut()
        .expect("CLI receipt object")
        .remove("nextAction");

    let runtime = candidate_runtime();
    let mcp = mcp_call(
        root.path(),
        &runtime,
        "work_item_amend",
        json!({"workItemId":WORK_ITEM_ID,"request":request_value}),
    );
    assert_eq!(
        mcp.pointer("/result/isError"),
        Some(&Value::Bool(false)),
        "{mcp}"
    );
    assert_eq!(mcp.pointer("/result/structuredContent"), Some(&cli_receipt));

    let legacy_input_path = request_directory.path().join("legacy-additive.json");
    fs::write(
        &legacy_input_path,
        br#"{"scopeAppend":["src/legacy-adapter.rs"]}"#,
    )
    .expect("legacy additive input");
    let legacy = run_cli(&[
        "work-item",
        "amend",
        "--repo",
        root.path().to_str().expect("repository path"),
        "--id",
        WORK_ITEM_ID,
        "--input",
        legacy_input_path.to_str().expect("legacy input path"),
        "--reason",
        "Retain compatibility for existing additive callers.",
    ]);
    assert_success(&legacy, "legacy additive CLI amendment");

    let mut invalid_request = request_value.clone();
    invalid_request["unrecognized"] = json!(true);
    let invalid = mcp_call(
        root.path(),
        &runtime,
        "work_item_amend",
        json!({"workItemId":WORK_ITEM_ID,"request":invalid_request}),
    );
    assert_eq!(invalid.pointer("/result/isError"), Some(&Value::Bool(true)));
    assert!(
        invalid["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("unknown field"),
        "{invalid}"
    );

    let stale = ContractAmendmentRequest {
        change_id: "plan-change-stale".into(),
        ..request.clone()
    };
    let stale_value = serde_json::to_value(&stale).expect("stale request JSON");
    let contract_path = root
        .path()
        .join(".ai/work-items/active")
        .join(format!("{WORK_ITEM_ID}.contract.json"));
    let before_conflict = fs::read(&contract_path).expect("Contract before conflict");
    let conflict = mcp_call(
        root.path(),
        &runtime,
        "work_item_amend",
        json!({"workItemId":WORK_ITEM_ID,"request":stale_value}),
    );
    assert_eq!(
        conflict.pointer("/result/isError"),
        Some(&Value::Bool(true))
    );
    assert!(
        conflict["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("contract_digest_conflict"),
        "{conflict}"
    );
    assert_eq!(
        fs::read(&contract_path).expect("Contract after conflict"),
        before_conflict
    );

    let history_before = amendment_history_bytes(root.path());
    let cli_history = run_cli(&[
        "work-item",
        "amendments",
        "--repo",
        root.path().to_str().expect("repository path"),
        "--id",
        WORK_ITEM_ID,
    ]);
    assert_success(&cli_history, "read CLI amendment history");
    let cli_history: Value = serde_json::from_slice(&cli_history.stdout).expect("CLI history");
    assert_eq!(cli_history.as_array().map(Vec::len), Some(2));
    let mcp_history = mcp_call(
        root.path(),
        &runtime,
        "work_item_amendments",
        json!({"workItemId":WORK_ITEM_ID}),
    );
    assert_eq!(
        mcp_history.pointer("/result/structuredContent"),
        Some(&cli_history)
    );
    assert_eq!(amendment_history_bytes(root.path()), history_before);

    let legacy = RuntimeContext {
        runtime_version: "0.2.113".into(),
        protocol_version: PROTOCOL_VERSION,
        runtime_digest: "sha256:c85632062eb5ef8f8b39f6154b765c9e2543fe6b7ca3f54e107a59c174843686"
            .parse()
            .expect("installed predecessor digest"),
    };
    let unsupported = mcp_call(
        root.path(),
        &legacy,
        "work_item_environment_drift",
        json!({"action":"check","workItemId":WORK_ITEM_ID,"generation":1}),
    );
    assert_eq!(
        unsupported.pointer("/result/isError"),
        Some(&Value::Bool(true))
    );
    assert!(
        unsupported["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .contains("unsupported_runtime_capability"),
        "{unsupported}"
    );
}

#[test]
fn formal_verification_is_a_work_item_decision_independent_of_project_language() {
    let mut guidance = Vec::new();
    for source in [
        ("main.rs", "fn main() {}"),
        ("main.py", "print('ordinary project')"),
        ("lib.rs", include_str!("../../../cockpit-core/src/lib.rs")),
    ] {
        let root = repository_with_source(Some(source));
        let inspect = || {
            let out = retained_cli(root.path(), &["work-item", "inspect", "--id", WORK_ITEM_ID]);
            assert_success(&out, "inspect formal verification guidance");
            serde_json::from_slice::<Value>(&out.stdout).expect("inspection JSON")
        };
        let projection = |document: &Value, collection: &str, key: &str| {
            document["implementationApproach"][collection]
                .as_array()
                .expect("traceable projection")
                .iter()
                .find(|entry| entry["key"] == key)
                .map(|entry| entry["value"].clone())
        };
        let before = inspect();
        assert!(projection(&before, "facts", "formalVerification").is_none());
        let review = projection(&before, "derivations", "formalVerificationReview")
            .expect("review before facts are declared");
        let prompt = review.as_str().expect("review text");
        for topic in [
            "invariant",
            "practical consequence",
            "ordinary tests",
            "clarify",
        ] {
            assert!(prompt.contains(topic), "{prompt}");
        }
        fs::write(root.path().join("README.md"), "Display wording only.\n")
            .expect("display change");
        let display = inspect();
        assert!(projection(&display, "facts", "formalVerification").is_none());
        assert_eq!(
            projection(&display, "derivations", "formalVerificationReview"),
            Some(review.clone())
        );
        let mut project_guidance = vec![review.clone()];
        for (change_id, operation, plan) in [
            (
                "recommend-proof",
                ContractAmendmentOperation::Set,
                json!({"recommendation": "One reservation per seat. A duplicate charges twice. Ordinary tests miss concurrent reservation orderings."}),
            ),
            (
                "enable-proof",
                ContractAmendmentOperation::Replace,
                json!({"recommendation": "One reservation per seat. A duplicate charges twice. Ordinary tests miss concurrent reservation orderings.", "decision": "enabled"}),
            ),
            (
                "disable-proof",
                ContractAmendmentOperation::Replace,
                json!({"recommendation": "One reservation per seat. A duplicate charges twice. Ordinary tests miss concurrent reservation orderings.", "decision": "disabled"}),
            ),
        ] {
            let mut request = typed_request(root.path());
            request.change_id = change_id.into();
            request.changes = vec![ContractAmendmentChange {
                path: "/formalVerification".into(),
                operation,
                value: Some(plan.clone()),
            }];
            let file = tempfile::NamedTempFile::new().expect("amendment request");
            fs::write(
                file.path(),
                serde_json::to_vec(&request).expect("request JSON"),
            )
            .expect("write request");
            let out = retained_cli(
                root.path(),
                &[
                    "work-item",
                    "amend",
                    "--id",
                    WORK_ITEM_ID,
                    "--request",
                    file.path().to_str().expect("request path"),
                ],
            );
            assert_success(&out, "existing Work Item amendment");
            let inspected = inspect();
            assert_eq!(
                projection(&inspected, "facts", "formalVerification"),
                Some(plan)
            );
            assert_eq!(
                projection(&inspected, "derivations", "formalVerificationReview"),
                (change_id == "recommend-proof").then(|| review.clone()),
            );
            project_guidance.push(
                projection(&inspected, "derivations", "formalVerificationGuidance")
                    .expect("guidance"),
            );
        }
        assert_ne!(project_guidance[1], project_guidance[2]);
        assert_ne!(project_guidance[2], project_guidance[3]);
        guidance.push(project_guidance);
    }
    assert!(guidance.windows(2).all(|pair| pair[0] == pair[1]));
}

#[cfg(unix)]
#[test]
fn explicitly_selected_verifier_executes_and_records_evidence_in_a_non_rust_repository() {
    for (contents, expected_exit) in [("one reservation\n", 0), ("duplicate reservation\n", 1)] {
        let root = initialized_repository(Some(("reservations.txt", contents)));
        let repo = root.path();
        fs::write(repo.join("expected.txt"), "one reservation\n").unwrap();
        git(repo, &["add", "."]);
        git(
            repo,
            &[
                "commit",
                "-qm",
                "record attached repository and expected reservation baseline",
            ],
        );
        start_fixture_work_item(repo, vec!["cmp reservations.txt expected.txt".into()]);

        let mut request = typed_request(repo);
        request.change_id = "enable-project-verifier".into();
        request.changes = vec![ContractAmendmentChange {
            path: "/formalVerification".into(),
            operation: ContractAmendmentOperation::Set,
            value: Some(json!({
                "recommendation": "Check the reservation invariant using the project-declared verifier.",
                "decision": "enabled"
            })),
        }];
        let input = tempfile::NamedTempFile::new().unwrap();
        fs::write(input.path(), serde_json::to_vec(&request).unwrap()).unwrap();
        assert_success(
            &retained_cli(
                repo,
                &[
                    "work-item",
                    "amend",
                    "--id",
                    WORK_ITEM_ID,
                    "--request",
                    input.path().to_str().unwrap(),
                ],
            ),
            "record optional verification decision",
        );
        let contract = format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json");
        let preflight = retained_cli(repo, &["preflight", "--contract", &contract]);
        assert_success(&preflight, "preflight verifier fixture");
        assert_ne!(
            retained_document(repo, "summary")["preflightState"],
            "red",
            "{}",
            String::from_utf8_lossy(&preflight.stdout),
        );
        assert_success(
            &retained_cli(repo, &["checkpoint", "--id", WORK_ITEM_ID]),
            "checkpoint verifier fixture",
        );
        assert!(!repo.join("Cargo.toml").exists());

        let verified = retained_cli(repo, &["verify", "--work-item", WORK_ITEM_ID, "--fresh"]);
        let display = String::from_utf8_lossy(&verified.stdout);
        assert_eq!(verified.status.code(), Some(expected_exit), "{verified:?}");
        assert!(display.contains("cmp"), "{verified:?}");
        let outcome = retained_cli(
            repo,
            &["work-item", "outcome", "--id", WORK_ITEM_ID, "--json"],
        );
        assert_success(&outcome, "read recorded verification evidence");
        let outcome: Value = serde_json::from_slice(&outcome.stdout).unwrap();
        if expected_exit == 0 {
            assert_eq!(outcome["state"], "verified", "{outcome}");
        } else {
            assert_ne!(outcome["state"], "verified", "{outcome}");
        }
        assert!(
            outcome["evidenceRefs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| {
                    entry
                        .as_str()
                        .is_some_and(|path| path.contains("verification"))
                }),
            "{outcome}"
        );
    }
}

#[test]
fn inspect_accepts_null_optional_concurrency_boundary_after_amendment() {
    let root = repository();
    let request = serde_json::to_vec_pretty(&typed_request(root.path()))
        .expect("serialize amendment request");
    let request_file = tempfile::NamedTempFile::new().expect("amendment request file");
    fs::write(request_file.path(), request).expect("write amendment request");

    let amended = run_cli(&[
        "work-item",
        "amend",
        "--repo",
        root.path().to_str().expect("repository path"),
        "--id",
        WORK_ITEM_ID,
        "--request",
        request_file.path().to_str().expect("request path"),
    ]);
    assert_success(&amended, "amend Work Item before inspect");

    let contract_path = root
        .path()
        .join(".ai/work-items/active")
        .join(format!("{WORK_ITEM_ID}.contract.json"));
    let contract: Value = serde_json::from_slice(&fs::read(contract_path).expect("read Contract"))
        .expect("Contract JSON");
    assert_eq!(contract["concurrencyBoundary"], Value::Null);

    let inspected = run_cli(&[
        "work-item",
        "inspect",
        "--repo",
        root.path().to_str().expect("repository path"),
        "--id",
        WORK_ITEM_ID,
    ]);
    assert_success(&inspected, "inspect amended Contract with null boundary");
}

fn assert_sensitive_amendment_blocks_cli_verification_before_command_spawn(retry_pending: bool) {
    let root = repository();
    let repository_path = root.path().to_str().expect("repository path");
    let contract_relative = format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json");

    let initial_preflight = run_cli(&[
        "preflight",
        "--repo",
        repository_path,
        "--contract",
        &contract_relative,
    ]);
    assert_success(&initial_preflight, "initial preflight");
    let checkpoint = run_cli(&[
        "checkpoint",
        "--repo",
        repository_path,
        "--id",
        WORK_ITEM_ID,
    ]);
    assert_success(&checkpoint, "checkpoint before amendment");

    let contract_path = root.path().join(&contract_relative);
    if retry_pending {
        let summary_path = root
            .path()
            .join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json"));
        let predecessor_contract: Value =
            serde_json::from_slice(&fs::read(&contract_path).expect("read Contract"))
                .expect("Contract JSON");
        let predecessor_summary: Value =
            serde_json::from_slice(&fs::read(&summary_path).expect("read Summary"))
                .expect("Summary JSON");
        let runtime = candidate_runtime();
        let retry = json!({
            "schemaVersion": 1,
            "decisionId": "work-item-recovery",
            "decision": "retry",
            "workItemId": WORK_ITEM_ID,
            "repositoryId": repository_id(root.path()).to_string(),
            "predecessorWorkItemId": WORK_ITEM_ID,
            "predecessorContractDigest": cockpit_protocol::digest_json(&predecessor_contract).expect("Contract digest"),
            "predecessorSummaryDigest": cockpit_protocol::digest_json(&predecessor_summary).expect("Summary digest"),
            "runtimeVersion": runtime.runtime_version,
            "runtimeDigest": runtime.runtime_digest,
            "actor": "human:fixture",
            "authoritySource": "test fixture",
            "reason": "retry a stale verification attempt",
            "decidedAt": "2026-10-03T00:00:00Z",
            "resumeCondition": "run replacement verification"
        });
        record_recovery_decision(root.path(), WORK_ITEM_ID, &retry, &runtime)
            .expect("bind retry decision through Runtime");
    }
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).expect("read Contract"))
        .expect("Contract JSON");
    let request = ContractAmendmentRequest {
        development_review: None,
        schema_version: CONTRACT_AMENDMENT_SCHEMA_VERSION,
        change_id: "sensitive-scope-change".into(),
        expected_contract_digest: cockpit_protocol::digest_json(&contract)
            .expect("Contract digest"),
        reason: "scope expansion requires human policy review before verification".into(),
        changes: vec![ContractAmendmentChange {
            path: "/scope".into(),
            operation: ContractAmendmentOperation::Replace,
            value: Some(json!(["README.md", "src/**"])),
        }],
    };
    let request_file = tempfile::NamedTempFile::new().expect("amendment request file");
    fs::write(
        request_file.path(),
        serde_json::to_vec_pretty(&request).expect("serialize amendment request"),
    )
    .expect("write amendment request");
    let amended = run_cli(&[
        "work-item",
        "amend",
        "--repo",
        repository_path,
        "--id",
        WORK_ITEM_ID,
        "--request",
        request_file.path().to_str().expect("request path"),
    ]);
    assert_success(&amended, "record sensitive amendment");

    if retry_pending {
        let status = run_cli(&[
            "work-item",
            "status",
            "--repo",
            repository_path,
            "--id",
            WORK_ITEM_ID,
            "--json",
        ]);
        assert_success(&status, "status before retry amendment review preflight");
        let status: Value = serde_json::from_slice(&status.stdout).expect("status JSON");
        assert!(
            status["safeActions"]
                .as_array()
                .expect("safe actions")
                .iter()
                .any(|action| action == "run_preflight"),
            "a pending retry and sensitive amendment must admit request-generating preflight: {status}"
        );
    }

    let preflight = run_cli(&[
        "preflight",
        "--repo",
        repository_path,
        "--contract",
        &contract_relative,
    ]);
    assert_success(
        &preflight,
        "Runtime-bound preflight should produce a pending amendment review request",
    );
    let preflight: Value = serde_json::from_slice(&preflight.stdout).expect("preflight JSON");
    let current_contract: Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("read amended Contract"))
            .expect("amended Contract JSON");
    let current_contract_digest =
        cockpit_protocol::digest_json(&current_contract).expect("amended Contract digest");
    assert_eq!(preflight["reviewState"], "needs_human_confirmation");
    assert_eq!(
        preflight["humanDecisionRequest"]["decisionId"],
        "contract-preflight-review"
    );
    assert_eq!(
        preflight["humanDecisionRequest"]["status"],
        "needs_human_confirmation"
    );
    assert_eq!(
        preflight["humanDecisionRequest"]["recommendedOption"],
        "confirm_review"
    );
    assert_eq!(preflight["actionAdmission"]["workItemId"], WORK_ITEM_ID);
    assert_eq!(
        preflight["actionAdmission"]["repositoryId"],
        current_contract["repositoryId"]
    );
    assert_eq!(
        preflight["actionAdmission"]["sourceDigests"]["contract"],
        current_contract_digest.as_str()
    );
    assert_eq!(
        preflight["actionAdmission"]["sourceDigests"]["repositorySnapshot"],
        preflight["actionAdmission"]["snapshotDigest"]
    );
    assert!(
        preflight["actionAdmission"]["snapshotDigest"]
            .as_str()
            .is_some_and(|digest| digest.starts_with("sha256:")),
        "request should be returned with a current repository snapshot binding"
    );
    let status = run_cli(&[
        "work-item",
        "status",
        "--repo",
        repository_path,
        "--id",
        WORK_ITEM_ID,
        "--json",
    ]);
    assert_success(&status, "status after refreshed preflight");
    let status: Value = serde_json::from_slice(&status.stdout).expect("status JSON");
    assert_eq!(status["humanDecisionRequired"], true);
    assert_eq!(status["humanDecisions"], json!([]));
    if retry_pending {
        let summary: Value = serde_json::from_slice(
            &fs::read(
                root.path()
                    .join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json")),
            )
            .expect("read Summary"),
        )
        .expect("Summary JSON");
        assert_eq!(summary["recoveryRetryPending"], true);

        let current_receipt = json!({
            "schemaVersion": 1,
            "decisionId": "contract-preflight-review",
            "decision": "confirm_review",
            "workItemId": WORK_ITEM_ID,
            "repositoryId": repository_id(root.path()),
            "contractDigest": current_contract_digest,
            "preflightDecisionDigest": summary["preflightDecisionDigest"],
            "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"],
            "recordedAt": "2026-10-03T00:00:00Z",
            "recordedBy": "human:test-fixture",
            "reason": "fixture only; no human decision is recorded"
        });
        assert_eq!(
            current_receipt["repositorySnapshotDigest"],
            preflight["actionAdmission"]["snapshotDigest"]
        );
        let previous_contract_digest =
            cockpit_protocol::digest_json(&contract).expect("pre-amendment Contract digest");
        for (field, wrong_digest, expected_diagnostic) in [
            (
                "repositoryId",
                Digest::sha256_bytes(b"foreign repository").to_string(),
                "repository identity mismatch",
            ),
            (
                "contractDigest",
                previous_contract_digest.to_string(),
                "Contract digest mismatch",
            ),
            (
                "repositorySnapshotDigest",
                Digest::sha256_bytes(b"stale snapshot").to_string(),
                "snapshot digest mismatch",
            ),
        ] {
            let mut invalid_receipt = current_receipt.clone();
            invalid_receipt[field] = Value::String(wrong_digest);
            let summary_before = fs::read(
                root.path()
                    .join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json")),
            )
            .expect("Summary before rejected decision");
            let error = record_work_item_governance_controls_with_runtime(
                root.path(),
                WORK_ITEM_ID,
                &json!({"decisionEvidence": invalid_receipt}),
                &candidate_runtime(),
            )
            .expect_err("foreign or stale review evidence must be rejected");
            assert!(
                error.to_string().contains(expected_diagnostic),
                "{field} should fail for its identity mismatch: {error}"
            );
            assert_eq!(
                fs::read(
                    root.path()
                        .join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json")),
                )
                .expect("Summary after rejected decision"),
                summary_before,
                "{field} rejection must not record a human decision"
            );
        }
        assert!(
            !root
                .path()
                .join(format!(
                    ".ai/decisions/{WORK_ITEM_ID}.preflight-review.json"
                ))
                .exists(),
            "invalid review evidence must not create a decision receipt"
        );
    }
    assert!(
        !status["safeActions"]
            .as_array()
            .expect("safe actions")
            .iter()
            .any(|action| action == "run_verification")
    );

    let marker = root.path().join("verification-command-started");
    let mut verify_args = vec![
        "verify".to_owned(),
        "--repo".to_owned(),
        repository_path.to_owned(),
        "--work-item".to_owned(),
        WORK_ITEM_ID.to_owned(),
        "--command".to_owned(),
    ];
    #[cfg(unix)]
    {
        verify_args.push("sh".into());
        verify_args.push("--args=-c".into());
        verify_args.push(format!("--args=printf started > '{}'", marker.display()));
    }
    #[cfg(windows)]
    {
        verify_args.push("cmd".into());
        verify_args.push("--args=/C".into());
        verify_args.push(format!("--args=echo started > \"{}\"", marker.display()));
    }
    let verify_args = verify_args.iter().map(String::as_str).collect::<Vec<_>>();
    let verify = run_cli(&verify_args);
    assert!(
        !verify.status.success(),
        "unreviewed amendment must reject verify"
    );
    let diagnostic = format!(
        "{}{}",
        String::from_utf8_lossy(&verify.stdout),
        String::from_utf8_lossy(&verify.stderr)
    );
    assert!(
        diagnostic.contains("contract_amendment_policy_review_required"),
        "expected the amendment review gate to reject verification, got: {diagnostic}"
    );
    assert!(
        !marker.exists(),
        "verification command must not start before amendment review"
    );
}

#[test]
fn sensitive_amendment_blocks_cli_verification_before_command_spawn() {
    assert_sensitive_amendment_blocks_cli_verification_before_command_spawn(false);
}

#[test]
fn retry_pending_amendment_admits_bound_review_request_without_verification_spawn() {
    assert_sensitive_amendment_blocks_cli_verification_before_command_spawn(true);
}

fn assert_mixed_pre_amendment_review_binding_is_rejected(use_mcp: bool) {
    let root = repository();
    let repository_path = root.path().to_str().expect("repository path");
    let contract_relative = format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json");
    let contract_path = root.path().join(&contract_relative);
    let summary_path = root
        .path()
        .join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json"));
    let initial = run_cli(&[
        "preflight",
        "--repo",
        repository_path,
        "--contract",
        &contract_relative,
    ]);
    assert_success(&initial, "initial preflight before mixed-binding fixture");
    let checkpoint = run_cli(&[
        "checkpoint",
        "--repo",
        repository_path,
        "--id",
        WORK_ITEM_ID,
    ]);
    assert_success(&checkpoint, "checkpoint before mixed-binding fixture");
    let old_summary: Value = serde_json::from_slice(&fs::read(&summary_path).expect("old Summary"))
        .expect("old Summary JSON");
    let old_contract: Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("old Contract"))
            .expect("old Contract JSON");
    let runtime = candidate_runtime();
    let request = ContractAmendmentRequest {
        development_review: None,
        schema_version: CONTRACT_AMENDMENT_SCHEMA_VERSION,
        change_id: "mixed-binding-sensitive-amendment".into(),
        expected_contract_digest: cockpit_protocol::digest_json(&old_contract)
            .expect("old Contract digest"),
        reason: "isolated regression: invalidate old preflight before any new review".into(),
        changes: vec![ContractAmendmentChange {
            path: "/scope".into(),
            operation: ContractAmendmentOperation::Replace,
            value: Some(json!(["README.md", "src/**"])),
        }],
    };
    let amended = mcp_call(
        root.path(),
        &runtime,
        "work_item_amend",
        json!({"workItemId": WORK_ITEM_ID, "request": request}),
    );
    assert_eq!(
        amended.pointer("/result/isError"),
        Some(&json!(false)),
        "{amended}"
    );
    let new_contract_bytes = fs::read(&contract_path).expect("new Contract");
    let new_contract: Value =
        serde_json::from_slice(&new_contract_bytes).expect("new Contract JSON");
    let summary_before = fs::read(&summary_path).expect("invalidated Summary");
    let invalidated: Value =
        serde_json::from_slice(&summary_before).expect("invalidated Summary JSON");
    assert_eq!(invalidated["preflightState"], "not_run");
    assert_eq!(
        invalidated["preflightContractDigest"],
        old_summary["preflightContractDigest"]
    );
    assert_eq!(
        invalidated["preflightDecisionDigest"],
        old_summary["preflightDecisionDigest"]
    );
    let history_before = amendment_history_bytes(root.path());
    let controls = json!({"decisionEvidence": {
        "schemaVersion": 1,
        "decisionId": "contract-preflight-review",
        "decision": "confirm_review",
        "workItemId": WORK_ITEM_ID,
        "repositoryId": repository_id(root.path()),
        "contractDigest": cockpit_protocol::digest_json(&new_contract).expect("new Contract digest"),
        "preflightDecisionDigest": old_summary["preflightDecisionDigest"],
        "repositorySnapshotDigest": old_summary["preflightRepositorySnapshotDigest"],
        "recordedAt": "2026-10-16T00:00:00Z",
        "recordedBy": "human:isolated-automated-test-fixture",
        "reason": "negative automated fixture only; not an actual human approval"
    }});
    if use_mcp {
        let response = mcp_call(
            root.path(),
            &runtime,
            "work_item_controls",
            json!({"workItemId": WORK_ITEM_ID, "controls": controls}),
        );
        assert_eq!(
            response.pointer("/result/isError"),
            Some(&json!(true)),
            "MCP must reject a new Contract mixed with pre-amendment preflight fields: {response}"
        );
    } else {
        let input = tempfile::NamedTempFile::new().expect("controls input");
        fs::write(
            input.path(),
            serde_json::to_vec(&controls).expect("controls JSON"),
        )
        .expect("write controls input");
        let response = run_cli(&[
            "work-item",
            "controls",
            "--repo",
            repository_path,
            "--id",
            WORK_ITEM_ID,
            "--input",
            input.path().to_str().expect("controls path"),
        ]);
        assert!(
            !response.status.success(),
            "CLI must reject a new Contract mixed with pre-amendment preflight fields; stdout={} stderr={}",
            String::from_utf8_lossy(&response.stdout),
            String::from_utf8_lossy(&response.stderr)
        );
    }
    assert_eq!(
        fs::read(&summary_path).expect("Summary after rejection"),
        summary_before
    );
    assert_eq!(
        fs::read(&contract_path).expect("Contract after rejection"),
        new_contract_bytes
    );
    assert_eq!(amendment_history_bytes(root.path()), history_before);
    assert!(
        !root
            .path()
            .join(format!(
                ".ai/decisions/{WORK_ITEM_ID}.preflight-review.json"
            ))
            .exists(),
        "rejected mixed binding must not publish a decision receipt"
    );
}

#[test]
fn mixed_current_contract_and_pre_amendment_preflight_receipt_is_rejected_by_cli() {
    assert_mixed_pre_amendment_review_binding_is_rejected(false);
}

#[test]
fn mixed_current_contract_and_pre_amendment_preflight_receipt_is_rejected_by_mcp() {
    assert_mixed_pre_amendment_review_binding_is_rejected(true);
}

fn assert_recorded_preflight_review_boundary(
    state: Option<&str>,
    current_contract: bool,
    use_mcp: bool,
    accepted: bool,
) {
    let root = repository();
    let repo = root.path().to_str().expect("repository path");
    let contract_relative = format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json");
    let contract_path = root.path().join(&contract_relative);
    let summary_path = root
        .path()
        .join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json"));
    assert_success(
        &run_cli(&[
            "preflight",
            "--repo",
            repo,
            "--contract",
            &contract_relative,
        ]),
        "record fixture preflight",
    );
    let contract_bytes = fs::read(&contract_path).expect("Contract bytes");
    let contract: Value = serde_json::from_slice(&contract_bytes).expect("Contract JSON");
    let mut summary: Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    if let Some(state) = state {
        summary["preflightState"] = json!(state);
    } else {
        summary
            .as_object_mut()
            .expect("Summary object")
            .remove("preflightState");
    }
    if !current_contract {
        summary["preflightContractDigest"] = json!(Digest::sha256_bytes(b"older Contract"));
    }
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&summary).expect("fixture Summary"),
    )
    .expect("write isolated fixture");
    let before = fs::read(&summary_path).expect("Summary before record");
    let controls = json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": WORK_ITEM_ID, "repositoryId": repository_id(root.path()),
        "contractDigest": cockpit_protocol::digest_json(&contract).expect("Contract digest"),
        "preflightDecisionDigest": summary["preflightDecisionDigest"],
        "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"],
        "recordedAt": "2026-10-16T00:00:00Z", "recordedBy": "human:isolated-test-fixture",
        "reason": "automated boundary fixture; no real human approval"
    }});
    if use_mcp {
        let response = mcp_call(
            root.path(),
            &candidate_runtime(),
            "work_item_controls",
            json!({"workItemId":WORK_ITEM_ID,"controls":controls}),
        );
        assert_eq!(
            response.pointer("/result/isError"),
            Some(&json!(!accepted)),
            "state={state:?}, current_contract={current_contract}: {response}"
        );
    } else {
        let input = tempfile::NamedTempFile::new().expect("controls input");
        fs::write(
            input.path(),
            serde_json::to_vec(&controls).expect("controls JSON"),
        )
        .expect("controls input bytes");
        let response = run_cli(&[
            "work-item",
            "controls",
            "--repo",
            repo,
            "--id",
            WORK_ITEM_ID,
            "--input",
            input.path().to_str().expect("input path"),
        ]);
        assert_eq!(
            response.status.success(),
            accepted,
            "state={state:?}, current_contract={current_contract}: {}{}",
            String::from_utf8_lossy(&response.stdout),
            String::from_utf8_lossy(&response.stderr)
        );
    }
    let receipt_path = root.path().join(format!(
        ".ai/decisions/{WORK_ITEM_ID}.preflight-review.json"
    ));
    assert_eq!(
        fs::read(&contract_path).expect("unchanged Contract"),
        contract_bytes
    );
    if !accepted {
        assert_eq!(
            fs::read(&summary_path).expect("Summary after rejection"),
            before
        );
        assert!(
            !receipt_path.exists(),
            "rejection must not publish a receipt"
        );
    } else {
        let receipt = fs::read(&receipt_path).expect("actual fixture receipt");
        fs::write(
            root.path().join("README.md"),
            "changed source requires fresh execution, same Contract review remains valid\n",
        )
        .expect("source change");
        let status = run_cli(&[
            "work-item",
            "status",
            "--repo",
            repo,
            "--id",
            WORK_ITEM_ID,
            "--json",
        ]);
        assert_success(&status, "status after same-Contract source change");
        let status: Value = serde_json::from_slice(&status.stdout).expect("status JSON");
        assert_eq!(
            status["humanDecisionRequired"], false,
            "same-Contract approval must be retained: {status}"
        );
        assert_eq!(fs::read(&receipt_path).expect("preserved receipt"), receipt);
    }
}

#[test]
fn missing_recorded_preflight_state_rejects_review_without_writes() {
    for mcp in [false, true] {
        assert_recorded_preflight_review_boundary(None, true, mcp, false);
    }
}

#[test]
fn unknown_recorded_preflight_state_rejects_review_without_writes() {
    for mcp in [false, true] {
        assert_recorded_preflight_review_boundary(Some("unknown"), true, mcp, false);
    }
}

#[test]
fn not_run_recorded_preflight_state_rejects_review_without_writes() {
    for mcp in [false, true] {
        assert_recorded_preflight_review_boundary(Some("not_run"), true, mcp, false);
    }
}

#[test]
fn foreign_recorded_preflight_contract_rejects_review_without_writes() {
    for mcp in [false, true] {
        assert_recorded_preflight_review_boundary(Some("yellow"), false, mcp, false);
    }
}

#[test]
fn valid_recorded_preflight_states_preserve_same_contract_approval() {
    for state in ["green", "yellow", "red"] {
        for mcp in [false, true] {
            assert_recorded_preflight_review_boundary(Some(state), true, mcp, true);
        }
    }
}

fn amended_request_fixture(red: bool) -> tempfile::TempDir {
    let root = repository();
    let repo = root.path().to_str().expect("repository path");
    let contract_relative = format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json");
    if !red {
        let project = root.path().join(".ai/project");
        fs::create_dir_all(&project).expect("project directory");
        fs::write(project.join("documentation-policy.json"), serde_json::to_vec(&json!({
            "schemaVersion":1, "repositoryId":repository_id(root.path()), "defaultProjection":"required",
            "requiredModes":["implementation"], "requiredOperations":[], "preserveExistingRegistrations":true
        })).expect("policy JSON")).expect("documentation-first fixture policy");
    }
    assert_success(
        &run_cli(&[
            "preflight",
            "--repo",
            repo,
            "--contract",
            &contract_relative,
        ]),
        "initial request fixture preflight",
    );
    assert_success(
        &run_cli(&["checkpoint", "--repo", repo, "--id", WORK_ITEM_ID]),
        "request fixture checkpoint",
    );
    let contract: Value =
        serde_json::from_slice(&fs::read(root.path().join(&contract_relative)).expect("Contract"))
            .expect("Contract JSON");
    let changes = vec![json!({"path":"/scope","operation":"add","value":"src/**"})];
    let request = json!({"schemaVersion":1,"changeId":"interlocked-request","expectedContractDigest":cockpit_protocol::digest_json(&contract).expect("digest"),"reason":"isolated request generation fixture","changes":changes});
    let result = mcp_call(
        root.path(),
        &candidate_runtime(),
        "work_item_amend",
        json!({"workItemId":WORK_ITEM_ID,"request":request}),
    );
    assert_eq!(
        result.pointer("/result/isError"),
        Some(&json!(false)),
        "{result}"
    );
    if red {
        fs::write(
            root.path()
                .join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json")),
            br#"{"evidenceSchemaVersion":2,"fixture":"contradictory retained verification envelope"}"#,
        )
        .expect("contradictory evidence fixture");
    }
    root
}

fn assert_interlocked_request_generation(red: bool, use_mcp: bool) {
    let root = amended_request_fixture(red);
    let repo = root.path().to_str().expect("repository path");
    let relative = format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json");
    let summary_path = root
        .path()
        .join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json"));
    let history = amendment_history_bytes(root.path());
    let evidence_path = root
        .path()
        .join(format!(".ai/evidence/{WORK_ITEM_ID}.verification.json"));
    let evidence_before = fs::read(&evidence_path).ok();
    let status = run_cli(&[
        "work-item",
        "status",
        "--repo",
        repo,
        "--id",
        WORK_ITEM_ID,
        "--json",
    ]);
    assert_success(&status, "interlocked status");
    let status: Value = serde_json::from_slice(&status.stdout).expect("status JSON");
    assert!(
        status["safeActions"]
            .as_array()
            .expect("safe actions")
            .contains(&json!("run_preflight")),
        "interlocked request generation must be admitted: {status}"
    );
    if red {
        assert_eq!(status["governanceState"], "red");
    }
    let mut previous_snapshot = None;
    for observation in 0..2 {
        if observation == 1 {
            fs::write(
                root.path().join("README.md"),
                "new current snapshot for repeated request\n",
            )
            .expect("source update");
        }
        let decision = if use_mcp {
            let response = mcp_call(
                root.path(),
                &candidate_runtime(),
                "preflight",
                json!({"contract":relative}),
            );
            assert_eq!(
                response.pointer("/result/isError"),
                Some(&json!(false)),
                "{response}"
            );
            response["result"]["structuredContent"].clone()
        } else {
            let response = run_cli(&["preflight", "--repo", repo, "--contract", &relative]);
            assert_success(&response, "generate interlocked request");
            serde_json::from_slice(&response.stdout).expect("decision JSON")
        };
        assert_eq!(decision["reviewState"], "needs_human_confirmation");
        assert_eq!(
            decision["humanDecisionRequest"]["decisionId"],
            "contract-preflight-review"
        );
        if red {
            assert_eq!(decision["state"], "red");
            assert_eq!(decision["outcome_state"], "blocked");
            assert!(
                !decision["blockers"]
                    .as_array()
                    .expect("blockers")
                    .is_empty()
            );
        }
        let summary: Value = serde_json::from_slice(&fs::read(&summary_path).expect("Summary"))
            .expect("Summary JSON");
        let contract: Value =
            serde_json::from_slice(&fs::read(root.path().join(&relative)).expect("Contract"))
                .expect("Contract JSON");
        assert_eq!(
            summary["preflightContractDigest"],
            json!(cockpit_protocol::digest_json(&contract).expect("Contract digest"))
        );
        if let Some(previous) = previous_snapshot {
            assert_ne!(
                summary["preflightRepositorySnapshotDigest"], previous,
                "repeat must bind the changed current source snapshot"
            );
        }
        previous_snapshot = Some(summary["preflightRepositorySnapshotDigest"].clone());
        assert!(
            summary.get("decisionEvidence").is_none(),
            "request generation never records confirmation"
        );
        assert_eq!(summary["checkpointCount"], 1);
        assert_eq!(amendment_history_bytes(root.path()), history);
        assert_eq!(fs::read(&evidence_path).ok(), evidence_before);
    }
    let after = run_cli(&[
        "work-item",
        "status",
        "--repo",
        repo,
        "--id",
        WORK_ITEM_ID,
        "--json",
    ]);
    assert_success(&after, "pending request status");
    let after: Value = serde_json::from_slice(&after.stdout).expect("status JSON");
    assert_eq!(after["humanDecisionRequired"], true);
    assert!(
        !after["safeActions"]
            .as_array()
            .expect("safe actions")
            .contains(&json!("run_verification"))
    );
    assert!(
        !root
            .path()
            .join(format!(
                ".ai/decisions/{WORK_ITEM_ID}.preflight-review.json"
            ))
            .exists()
    );
}

#[test]
fn documentation_first_interlocked_request_is_generated_by_cli() {
    assert_interlocked_request_generation(false, false);
}

#[test]
fn documentation_first_interlocked_request_is_generated_by_mcp() {
    assert_interlocked_request_generation(false, true);
}

#[test]
fn governance_red_interlocked_request_is_generated_by_cli() {
    assert_interlocked_request_generation(true, false);
}

#[test]
fn governance_red_interlocked_request_is_generated_by_mcp() {
    assert_interlocked_request_generation(true, true);
}

#[test]
fn interlocked_request_rejects_invalid_provenance_without_writes() {
    let root = amended_request_fixture(true);
    let protocol_root = root.path().join(".ai");
    let baseline_protocol = FixtureTreeSnapshot::capture(&protocol_root);
    let repo = root.path().to_str().expect("repository path");
    let relative = format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json");
    let contract_path = root.path().join(&relative);
    let summary_path = root
        .path()
        .join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json"));
    for case in [
        "marker_missing",
        "marker_hash",
        "invalidated_checks",
        "revalidation_snapshot",
        "before_edit_hash",
        "summary_repo",
        "summary_wi",
        "unjournaled_contract",
        "journal_tampered",
        "journal_pending",
        "not_ready",
        "closed",
        "recovered",
        "archived",
    ] {
        baseline_protocol.restore(&protocol_root);
        let mut summary: Value = serde_json::from_slice(&fs::read(&summary_path).expect("Summary"))
            .expect("Summary JSON");
        match case {
            "marker_missing" => {
                summary
                    .as_object_mut()
                    .expect("Summary object")
                    .remove("verificationInvalidatedByContractAmendment");
            }
            "marker_hash" => {
                summary["verificationInvalidatedByContractAmendment"]["contractHash"] =
                    json!(Digest::sha256_bytes(b"foreign Contract"))
            }
            "invalidated_checks" => {
                summary["verificationInvalidatedByContractAmendment"]["invalidatedRequiredChecks"] =
                    json!(["fabricated"]);
                summary["checkpointEvidence"]
                    .as_array_mut()
                    .expect("checkpoints")
                    .last_mut()
                    .expect("last checkpoint")["invalidatedRequiredChecks"] = json!(["fabricated"]);
            }
            "revalidation_snapshot" => {
                summary["checkpointEvidence"]
                    .as_array_mut()
                    .expect("checkpoints")
                    .last_mut()
                    .expect("last checkpoint")["repositorySnapshotDigest"] =
                    json!(Digest::sha256_bytes(b"foreign snapshot"))
            }
            "before_edit_hash" => {
                summary["checkpointEvidence"][0]["contractHash"] =
                    json!(Digest::sha256_bytes(b"foreign before-edit"))
            }
            "summary_repo" => {
                summary["repositoryId"] = json!(Digest::sha256_bytes(b"foreign repository"))
            }
            "summary_wi" => summary["workItemId"] = json!("WI-FOREIGN"),
            "unjournaled_contract" => {
                let mut contract: Value =
                    serde_json::from_slice(&fs::read(&contract_path).expect("Contract"))
                        .expect("Contract JSON");
                contract["goal"] = json!("unrecorded Contract change");
                fs::write(
                    &contract_path,
                    serde_json::to_vec(&contract).expect("Contract JSON"),
                )
                .expect("isolated Contract tamper");
            }
            "journal_tampered" => {
                let path = root.path().join(format!(
                    ".ai/evidence/{WORK_ITEM_ID}.contract-amendments/00000001.committed.json"
                ));
                let mut value: Value = serde_json::from_slice(&fs::read(&path).expect("journal"))
                    .expect("journal JSON");
                value["receipt"]["reason"] = json!("tampered");
                fs::write(path, serde_json::to_vec(&value).expect("journal JSON"))
                    .expect("isolated journal tamper");
            }
            "journal_pending" => fs::remove_file(root.path().join(format!(
                ".ai/evidence/{WORK_ITEM_ID}.contract-amendments/00000001.committed.json"
            )))
            .expect("isolated pending transaction"),
            phase => summary["state"] = json!(phase),
        }
        fs::write(
            &summary_path,
            serde_json::to_vec(&summary).expect("Summary JSON"),
        )
        .expect("isolated projection");
        let before_summary = fs::read(&summary_path).expect("Summary before rejection");
        let before_contract = fs::read(&contract_path).expect("Contract before rejection");
        let before_history = amendment_history_bytes(root.path());
        let before_protocol = FixtureTreeSnapshot::capture(&protocol_root);
        let cli = run_cli(&["preflight", "--repo", repo, "--contract", &relative]);
        assert!(
            !cli.status.success(),
            "{case} must not admit request generation"
        );
        let mcp = mcp_call(
            root.path(),
            &candidate_runtime(),
            "preflight",
            json!({"contract":relative}),
        );
        assert_eq!(
            mcp.pointer("/result/isError"),
            Some(&json!(true)),
            "{case}: {mcp}"
        );
        assert_eq!(
            fs::read(&summary_path).expect("Summary after rejection"),
            before_summary,
            "{case}"
        );
        assert_eq!(
            fs::read(&contract_path).expect("Contract after rejection"),
            before_contract,
            "{case}"
        );
        assert_eq!(
            amendment_history_bytes(root.path()),
            before_history,
            "{case}"
        );
        assert_eq!(
            FixtureTreeSnapshot::capture(&protocol_root),
            before_protocol,
            "{case}: rejected request generation must preserve the entire protocol tree"
        );
    }
}

#[test]
fn interlocked_request_covers_each_eligible_nonterminal_phase() {
    let root = amended_request_fixture(true);
    let protocol_root = root.path().join(".ai");
    let baseline_protocol = FixtureTreeSnapshot::capture(&protocol_root);
    let repo = root.path().to_str().expect("repository path");
    let relative = format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json");
    let path = root
        .path()
        .join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json"));
    for phase in ["implementation_active", "checkpointed", "finish_ready"] {
        baseline_protocol.restore(&protocol_root);
        let mut summary: Value =
            serde_json::from_slice(&fs::read(&path).expect("Summary")).expect("Summary JSON");
        summary["state"] = json!(phase);
        fs::write(&path, serde_json::to_vec(&summary).expect("Summary JSON"))
            .expect("isolated lifecycle projection");
        assert_success(
            &run_cli(&["preflight", "--repo", repo, "--contract", &relative]),
            phase,
        );
    }
}

fn assert_checkpoint_provenance_rejected(case: &str, use_mcp: bool) {
    let root = amended_request_fixture(true);
    let repo = root.path().to_str().expect("repository path");
    let relative = format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json");
    let summary_path = root
        .path()
        .join(format!(".ai/work-items/active/{WORK_ITEM_ID}.summary.json"));
    let contract_path = root.path().join(&relative);
    let decision_path = root.path().join(format!(
        ".ai/decisions/{WORK_ITEM_ID}.preflight-review.json"
    ));
    let material_fallback = case.starts_with("count_");
    if material_fallback {
        git(
            root.path(),
            &["checkout", "--orphan", "material-unavailable"],
        );
        git(root.path(), &["add", "README.md"]);
        git(
            root.path(),
            &["commit", "-qm", "isolated non-ancestor material HEAD"],
        );
    }
    let read_status = || {
        let result = run_cli(&[
            "work-item",
            "status",
            "--repo",
            repo,
            "--id",
            WORK_ITEM_ID,
            "--json",
        ]);
        assert_success(&result, "checkpoint provenance status");
        serde_json::from_slice::<Value>(&result.stdout).expect("status JSON")
    };
    let control = read_status();
    assert!(
        control["safeActions"]
            .as_array()
            .expect("actions")
            .contains(&json!("run_preflight")),
        "untampered native checkpoint must admit review-request generation: {control}"
    );
    if material_fallback {
        assert!(
            control["blockers"]
                .as_array()
                .expect("blockers")
                .contains(&json!("material_review_projection_unavailable")),
            "the real material fallback must be active: {control}"
        );
    }
    let mut summary: Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    match case {
        "missing" | "forged_digest" | "malformed" => {
            let value = match case {
                "forged_digest" => Some(json!(Digest::sha256_bytes(
                    b"same forged checkpoint source"
                ))),
                "malformed" => Some(json!("not-a-contract-digest")),
                _ => None,
            };
            for (stage, field) in [
                ("before_edit", "contractHash"),
                (
                    "contract_amendment_revalidation",
                    "originalBeforeEditContractHash",
                ),
            ] {
                let record = summary["checkpointEvidence"]
                    .as_array_mut()
                    .expect("checkpoints")
                    .iter_mut()
                    .rfind(|r| r["stage"] == stage)
                    .expect("source checkpoint");
                if let Some(value) = &value {
                    assert_ne!(
                        &record[field], value,
                        "the forged source must differ from native history"
                    );
                    record[field] = value.clone();
                } else {
                    record
                        .as_object_mut()
                        .expect("checkpoint object")
                        .remove(field);
                }
            }
        }
        "count_zero" => summary["checkpointCount"] = json!(0),
        "count_two" => summary["checkpointCount"] = json!(2),
        _ => panic!("unknown checkpoint provenance case"),
    }
    fs::write(
        &summary_path,
        serde_json::to_vec(&summary).expect("Summary JSON"),
    )
    .expect("isolated Summary tamper");
    let before_summary = fs::read(&summary_path).expect("before Summary");
    let before_contract = fs::read(&contract_path).expect("before Contract");
    let before_history = amendment_history_bytes(root.path());
    let before_decision = fs::read(&decision_path).ok();
    let status = read_status();
    let (rejected, response) = if use_mcp {
        let response = mcp_call(
            root.path(),
            &candidate_runtime(),
            "preflight",
            json!({"contract":relative}),
        );
        (
            response.pointer("/result/isError") == Some(&json!(true)),
            response.to_string(),
        )
    } else {
        let response = run_cli(&["preflight", "--repo", repo, "--contract", &relative]);
        (
            !response.status.success(),
            String::from_utf8_lossy(&response.stdout).into_owned(),
        )
    };
    assert!(
        rejected,
        "{case} transport={} must reject request generation; status={status}; response={response}",
        if use_mcp { "MCP" } else { "CLI" }
    );
    assert!(
        !status["safeActions"]
            .as_array()
            .expect("actions")
            .contains(&json!("run_preflight")),
        "{case} must not regain preflight through material fallback: {status}"
    );
    assert_eq!(
        fs::read(&summary_path).expect("after Summary"),
        before_summary,
        "{case}"
    );
    assert_eq!(
        fs::read(&contract_path).expect("after Contract"),
        before_contract,
        "{case}"
    );
    assert_eq!(
        amendment_history_bytes(root.path()),
        before_history,
        "{case}"
    );
    assert_eq!(fs::read(&decision_path).ok(), before_decision, "{case}");
}

#[test]
fn checkpoint_source_pair_missing_is_rejected_by_cli() {
    assert_checkpoint_provenance_rejected("missing", false);
}
#[test]
fn checkpoint_source_pair_missing_is_rejected_by_mcp() {
    assert_checkpoint_provenance_rejected("missing", true);
}
#[test]
fn checkpoint_source_pair_forged_digest_is_rejected_by_cli() {
    assert_checkpoint_provenance_rejected("forged_digest", false);
}
#[test]
fn checkpoint_source_pair_forged_digest_is_rejected_by_mcp() {
    assert_checkpoint_provenance_rejected("forged_digest", true);
}
#[test]
fn checkpoint_source_pair_malformed_is_rejected_by_cli() {
    assert_checkpoint_provenance_rejected("malformed", false);
}
#[test]
fn checkpoint_source_pair_malformed_is_rejected_by_mcp() {
    assert_checkpoint_provenance_rejected("malformed", true);
}
#[test]
fn checkpoint_count_zero_material_fallback_is_rejected_by_cli() {
    assert_checkpoint_provenance_rejected("count_zero", false);
}
#[test]
fn checkpoint_count_zero_material_fallback_is_rejected_by_mcp() {
    assert_checkpoint_provenance_rejected("count_zero", true);
}
#[test]
fn checkpoint_count_two_material_fallback_is_rejected_by_cli() {
    assert_checkpoint_provenance_rejected("count_two", false);
}
#[test]
fn checkpoint_count_two_material_fallback_is_rejected_by_mcp() {
    assert_checkpoint_provenance_rejected("count_two", true);
}

fn activation_fixture_command(root: &Path, args: &[&str], phase: &str, sequence: u8) -> Output {
    let operation = match args {
        ["work-item", operation, ..] => *operation,
        [operation, ..] => *operation,
        [] => "empty",
    };
    let started = std::time::Instant::now();
    eprintln!("ACTIVATION {phase} {sequence} {operation} PIN IN");
    let binary = candidate_binary();
    eprintln!(
        "ACTIVATION {phase} {sequence} {operation} PIN OUT elapsed_ms={}",
        started.elapsed().as_millis()
    );
    let started = std::time::Instant::now();
    eprintln!("ACTIVATION {phase} {sequence} {operation} COMMAND IN");
    let result = Command::new(&binary)
        .args(args)
        .arg("--repo")
        .arg(root)
        .output();
    match result {
        Ok(output) => {
            eprintln!(
                "ACTIVATION {phase} {sequence} {operation} COMMAND OUT elapsed_ms={} status={} stdout_bytes={} stderr_bytes={}",
                started.elapsed().as_millis(),
                output.status,
                output.stdout.len(),
                output.stderr.len()
            );
            output
        }
        Err(error) => {
            let errno = error
                .raw_os_error()
                .and_then(|code| u16::try_from(code).ok())
                .filter(|code| *code <= 4095)
                .unwrap_or(0);
            eprintln!(
                "ACTIVATION {phase} {sequence} {operation} COMMAND ERROR elapsed_ms={} errno={errno} kind={:?} executable_exists={} repository_exists={}",
                started.elapsed().as_millis(),
                error.kind(),
                binary.is_file(),
                root.is_dir()
            );
            panic!("COCKPIT_ACTIVATION_IO:{phase}:{sequence}:{operation}:{errno}");
        }
    }
}

fn activation_checkpoint_fixture() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("activation fixture directory");
    let root = directory.path().join("repo");
    fs::create_dir(&root).expect("fixture repository");
    let origin = directory.path().join("origin.git");
    let id = "WI-CLI-ACTIVATION-CONTINUITY";
    git(&root, &["init", "-q", "--initial-branch=main"]);
    git(&root, &["config", "user.name", "Activation fixture"]);
    git(
        &root,
        &["config", "user.email", "activation@example.invalid"],
    );
    fs::write(root.join("README.md"), "isolated activation fixture\n").expect("README");
    git(&root, &["add", "README.md"]);
    git(&root, &["commit", "-qm", "fixture baseline"]);
    git(
        &root,
        &[
            "init",
            "-q",
            "--bare",
            "--initial-branch=main",
            origin.to_str().expect("origin path"),
        ],
    );
    git(
        &origin,
        &["config", "--local", "maintenance.autoDetach", "false"],
    );
    git(&origin, &["config", "--local", "gc.autoDetach", "false"]);
    git(
        &root,
        &[
            "remote",
            "add",
            "origin",
            origin.to_str().expect("origin path"),
        ],
    );
    git(&root, &["push", "-q", "-u", "origin", "main"]);
    git(&root, &["remote", "set-head", "origin", "-a"]);
    git(&root, &["checkout", "-q", "-b", "fixture/activation"]);
    let sequence = std::cell::Cell::new(0);
    let cli = |args: &[&str]| {
        sequence.set(sequence.get() + 1);
        activation_fixture_command(&root, args, "checkpoint", sequence.get())
    };
    assert_success(&cli(&["attach"]), "attach activation fixture");
    assert_success(
        &cli(&["work-item", "new", "--id", id, "--mode", "implementation"]),
        "create real not_ready scaffold",
    );
    let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).expect("scaffold"))
        .expect("scaffold JSON");
    assert_eq!(contract["state"], "not_ready");
    let intent = "Exercise a real native activation boundary";
    let goal = "Keep post-checkpoint amendments reviewable";
    let acceptance = "The activation boundary preserves strict native amendment admission";
    let request_path = directory.path().join("before-activation.json");
    fs::write(
        &request_path,
        serde_json::to_vec_pretty(&json!({
            "schemaVersion": 1,
            "changeId": "before-activation",
            "expectedContractDigest": cockpit_protocol::digest_json(&contract).expect("digest"),
            "reason": "Isolated test plan; no real Work Item or human authority.",
            "changes": [
                {"path":"/intent","operation":"set","value":intent},
                {"path":"/goal","operation":"set","value":goal},
                {"path":"/scope","operation":"replace","value":["README.md"]},
                {"path":"/outOfScope","operation":"replace","value":[]},
                {"path":"/risk","operation":"set","value":"normal"},
                {"path":"/authority","operation":"set","value":"authorized"},
                {"path":"/acceptanceCriteria","operation":"replace","value":[acceptance]},
                {"path":"/verification","operation":"replace","value":["git diff --check"]}
            ]
        }))
        .expect("request JSON"),
    )
    .expect("pre-activation request");
    assert_success(
        &cli(&[
            "work-item",
            "amend",
            "--id",
            id,
            "--request",
            request_path.to_str().expect("request path"),
        ]),
        "record pre-activation amendment",
    );
    assert_success(
        &cli(&[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            intent,
            "--goal",
            goal,
            "--scope",
            "README.md",
            "--risk",
            "normal",
            "--authority",
            "authorized",
            "--acceptance",
            acceptance,
            "--verification",
            "git diff --check",
            "--prepare",
        ]),
        "activate real scaffold and prepare review",
    );
    let active: Value = serde_json::from_slice(&fs::read(&contract_path).expect("active Contract"))
        .expect("active JSON");
    let summary: Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    let review_path = directory.path().join("fixture-review.json");
    fs::write(
        &review_path,
        serde_json::to_vec_pretty(&json!({"decisionEvidence": {
            "schemaVersion": 1,
            "decisionId": "contract-preflight-review",
            "decision": "confirm_review",
            "workItemId": id,
            "repositoryId": active["repositoryId"],
            "contractDigest": cockpit_protocol::digest_json(&active).expect("active digest"),
            "preflightDecisionDigest": summary["preflightDecisionDigest"],
            "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"],
            "recordedAt": "2026-10-17T00:00:00Z",
            "recordedBy": "fixture:activation-test-only",
            "reason": "Synthetic isolated fixture review; not a real human response or history proof."
        }}))
        .expect("fixture review JSON"),
    )
    .expect("fixture review");
    assert_success(
        &cli(&[
            "work-item",
            "controls",
            "--id",
            id,
            "--input",
            review_path.to_str().expect("review path"),
        ]),
        "record fixture-only review",
    );
    assert_success(
        &cli(&[
            "preflight",
            "--contract",
            contract_path.to_str().expect("Contract path"),
        ]),
        "preflight reviewed fixture",
    );
    assert_success(&cli(&["checkpoint", "--id", id]), "fixture checkpoint");
    let post_path = directory.path().join("after-checkpoint.json");
    fs::write(
        &post_path,
        serde_json::to_vec_pretty(&json!({
            "schemaVersion": 1,
            "changeId": "after-checkpoint",
            "expectedContractDigest": cockpit_protocol::digest_json(&active).expect("digest"),
            "reason": "Keep the amended fixture plan reviewable without granting its review.",
            "changes": [{"path":"/goal","operation":"set","value":"Review the current amended fixture plan"}]
        }))
        .expect("post-checkpoint JSON"),
    )
    .expect("post-checkpoint request");
    let amended = cli(&[
        "work-item",
        "amend",
        "--id",
        id,
        "--request",
        post_path.to_str().expect("post request path"),
    ]);
    let status = cli(&["work-item", "status", "--id", id, "--json"]);
    let history = cli(&["work-item", "amendments", "--id", id]);
    assert_success(&history, "read intact amendment journal");
    let history: Vec<Value> = serde_json::from_slice(&history.stdout).expect("history JSON");
    assert_eq!(history.len(), 2);
    assert_eq!(
        history[1]["previousJournalDigest"],
        history[0]["journalDigest"]
    );
    if !amended.status.success() || !status.status.success() {
        let preserved = directory.keep();
        panic!(
            "real activation boundary must keep amendment admission reviewable; fixture preserved at {}; amendment stderr={}; status stderr={}",
            preserved.display(),
            String::from_utf8_lossy(&amended.stderr),
            String::from_utf8_lossy(&status.stderr)
        );
    }
    let status: Value = serde_json::from_slice(&status.stdout).expect("current status JSON");
    assert_eq!(status["humanDecisionRequired"], true, "{status}");
    assert!(
        !status["safeActions"]
            .as_array()
            .expect("safe actions")
            .iter()
            .any(|action| action == "run_verification"),
        "the new Contract still needs its own human review: {status}"
    );
    directory
}

#[test]
fn native_activation_keeps_post_checkpoint_amendment_reviewable() {
    activation_checkpoint_fixture();
}

#[test]
fn current_contract_review_cannot_hide_a_missing_activation_commit() {
    let directory = activation_checkpoint_fixture();
    let root = directory.path().join("repo");
    let id = "WI-CLI-ACTIVATION-CONTINUITY";
    let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let sequence = std::cell::Cell::new(0);
    let cli = |args: &[&str]| {
        sequence.set(sequence.get() + 1);
        activation_fixture_command(&root, args, "missing_commit", sequence.get())
    };
    assert_success(
        &cli(&[
            "preflight",
            "--contract",
            contract_path.to_str().expect("path"),
        ]),
        "prepare current Contract review",
    );
    let current: Value = serde_json::from_slice(&fs::read(&contract_path).expect("Contract"))
        .expect("Contract JSON");
    let summary: Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    let review_path = directory.path().join("current-fixture-review.json");
    fs::write(&review_path, serde_json::to_vec(&json!({"decisionEvidence": {
        "schemaVersion":1, "decisionId":"contract-preflight-review", "decision":"confirm_review",
        "workItemId":id, "repositoryId":current["repositoryId"],
        "contractDigest":cockpit_protocol::digest_json(&current).expect("digest"),
        "preflightDecisionDigest":summary["preflightDecisionDigest"],
        "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
        "recordedAt":"2026-10-17T00:00:00Z", "recordedBy":"fixture:current-review-only",
        "reason":"Synthetic current Contract review never authenticates a missing activation phase."
    }})).expect("review JSON")).expect("review source");
    assert_success(
        &cli(&[
            "work-item",
            "controls",
            "--id",
            id,
            "--input",
            review_path.to_str().expect("path"),
        ]),
        "record current fixture review",
    );
    let before_contract = fs::read(&contract_path).expect("Contract bytes");
    let before_summary = fs::read(&summary_path).expect("Summary bytes");
    fs::remove_file(root.join(format!(
        ".ai/evidence/{id}.activation-transition/committed.json"
    )))
    .expect("simulate isolated partial publication");
    let result = cli(&["work-item", "status", "--id", id, "--json"]);
    assert!(
        !result.status.success(),
        "current review must not hide missing activation commit: {}",
        String::from_utf8_lossy(&result.stdout)
    );
    assert!(
        String::from_utf8_lossy(&result.stderr).contains("unresolved activation transition"),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let preflight = cli(&[
        "preflight",
        "--contract",
        contract_path.to_str().expect("path"),
    ]);
    assert!(
        !preflight.status.success(),
        "current preflight must reject the same missing activation commit"
    );
    assert!(
        String::from_utf8_lossy(&preflight.stderr).contains("unresolved activation transition"),
        "{}",
        String::from_utf8_lossy(&preflight.stderr)
    );
    assert_eq!(
        fs::read(contract_path).expect("Contract unchanged"),
        before_contract
    );
    assert_eq!(
        fs::read(summary_path).expect("Summary unchanged"),
        before_summary
    );
}

fn legacy_activation_fixture() -> tempfile::TempDir {
    let directory = activation_checkpoint_fixture();
    let root = directory.path().join("repo");
    let id = "WI-CLI-ACTIVATION-CONTINUITY";
    fs::remove_dir_all(root.join(format!(".ai/evidence/{id}.activation-transition")))
        .expect("model a legacy fixture without a forward receipt");
    let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let mut legacy_summary: Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("Summary")).expect("Summary JSON");
    legacy_summary
        .as_object_mut()
        .expect("Summary object")
        .remove("activationContinuity");
    fs::write(
        &summary_path,
        serde_json::to_vec(&legacy_summary).expect("legacy Summary JSON"),
    )
    .expect("model the legacy Summary format without a capability marker");
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).expect("Contract"))
        .expect("Contract JSON");
    let runtime = candidate_runtime();
    let head = git_output(&root, &["rev-parse", "HEAD"]);
    assert!(
        head.status.success(),
        "fixture HEAD: {}",
        String::from_utf8_lossy(&head.stderr)
    );
    let branch = git_output(&root, &["branch", "--show-current"]);
    assert!(
        branch.status.success(),
        "fixture branch: {}",
        String::from_utf8_lossy(&branch.stderr)
    );
    let input = directory.path().join("registration.json");
    fs::write(&input, serde_json::to_vec(&json!({
        "schemaVersion":1, "repositoryId":contract["repositoryId"], "workItemId":id,
        "contractDigest":cockpit_protocol::digest_json(&contract).expect("digest"),
        "worktreePath":root.canonicalize().expect("root").to_string_lossy(),
        "branch":String::from_utf8(branch.stdout).expect("branch UTF8").trim(),
        "head":String::from_utf8(head.stdout).expect("head UTF8").trim(), "generation":1,
        "runtime":{"schemaVersion":1,"runtimeVersion":runtime.runtime_version,
            "runtimeDigest":runtime.runtime_digest,"capability":"observed_environment_drift_v1"},
        "declaration":{"providedOutcomes":[],"consumedOutcomes":[],"resourceClaims":[],
            "integrationResponsibility":{"responsibleWorkItemId":id,"targetBranch":"main",
                "compositionOrder":[],"rationale":"Isolated recovery fixture; no real authority."},
            "compositionVerification":{"compatibilityConstraints":[],"requiredScenarios":[],"reusableNodes":[]}}
    })).expect("registration JSON")).expect("registration input");
    let cli = |args: &[&str]| {
        Command::new(candidate_binary())
            .args(args)
            .arg("--repo")
            .arg(&root)
            .output()
            .expect("fixture CLI")
    };
    assert_success(
        &cli(&[
            "work-item",
            "coordination",
            "register",
            "--input",
            input.to_str().expect("path"),
        ]),
        "register exact legacy fixture owner",
    );
    directory
}

fn assert_legacy_activation_recovery_flow(
    record_via_mcp: bool,
    existing_c_review: bool,
    material_interruption: bool,
) {
    let directory = legacy_activation_fixture();
    let root = directory.path().join("repo");
    let id = "WI-CLI-ACTIVATION-CONTINUITY";
    let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let runtime = candidate_runtime();
    let cli = |args: &[&str]| {
        Command::new(candidate_binary())
            .args(args)
            .arg("--repo")
            .arg(&root)
            .output()
            .expect("fixture CLI")
    };
    if existing_c_review {
        let mut review: Value = serde_json::from_slice(
            &fs::read(root.join(format!(".ai/decisions/{id}.preflight-review.json"))).unwrap(),
        )
        .unwrap();
        let contract: Value = serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
        review["contractDigest"] = json!(cockpit_protocol::digest_json(&contract).unwrap());
        review["preflightDecisionDigest"] =
            json!(Digest::sha256_bytes(b"synthetic old C preflight"));
        let mut summary: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
        summary["decisionEvidence"] = review.clone();
        summary["preflightDecisionDigest"] = review["preflightDecisionDigest"].clone();
        summary["preflightContractDigest"] = review["contractDigest"].clone();
        summary["preflightRepositorySnapshotDigest"] = review["repositorySnapshotDigest"].clone();
        summary["preflightState"] = json!("green");
        fs::write(&summary_path, serde_json::to_vec(&summary).unwrap()).unwrap();
        fs::write(
            root.join(format!(".ai/decisions/{id}.preflight-review.json")),
            serde_json::to_vec(&review).unwrap(),
        )
        .unwrap();
    }
    let before_contract = fs::read(&contract_path).expect("Contract bytes");
    let before_summary = fs::read(&summary_path).expect("Summary bytes");
    let premature = cli(&["preflight", "--id", id]);
    assert!(!premature.status.success());
    assert!(
        String::from_utf8_lossy(&premature.stderr)
            .contains("activation recovery awaiting Contract review")
    );
    let premature_mcp = mcp_call(&root, &runtime, "preflight", json!({"workItemId": id}));
    assert_eq!(premature_mcp["result"]["isError"], true, "{premature_mcp}");
    assert_eq!(fs::read(&summary_path).unwrap(), before_summary);
    let planned = cli(&["work-item", "activation-recovery", "plan", "--id", id]);
    assert_success(&planned, "plan explicit present-baseline recovery");
    let request: Value = serde_json::from_slice(&planned.stdout).expect("recovery request");
    assert_eq!(request["historicalTransitionAuthentication"], "unknown");
    assert_eq!(request["businessAuthorityGranted"], false);
    assert_eq!(request["freshContractReviewRequired"], true);
    assert_eq!(request["requiredResponse"], "accept_present_baseline");
    assert_eq!(request["registrationGeneration"], 1);
    let mcp = mcp_call(
        &root,
        &runtime,
        "work_item_activation_recovery_plan",
        json!({"workItemId":id}),
    );
    assert_ne!(mcp.pointer("/result/isError"), Some(&json!(true)), "{mcp}");
    let mcp_request: Value = serde_json::from_str(
        mcp["result"]["content"][0]["text"]
            .as_str()
            .expect("MCP text"),
    )
    .expect("MCP request");
    assert_eq!(request, mcp_request);
    assert_eq!(mcp["result"]["structuredContent"], request);
    let prompt = mcp["result"]["content"][1]["text"]
        .as_str()
        .expect("human decision prompt");
    assert_eq!(String::from_utf8_lossy(&planned.stderr).trim(), prompt);
    assert!(prompt.contains(request["requestDigest"].as_str().expect("request digest")));
    assert!(prompt.contains("accept_present_baseline"));
    let typed: cockpit_protocol::ActivationRecoveryRequest =
        serde_json::from_value(request.clone()).expect("unchanged canonical request");
    for (language, title) in [
        ("en", "Activation recovery requires a decision"),
        ("zh", "激活恢复等待决定"),
        ("ja", "有効化の復旧に関する判断待ち"),
    ] {
        let localized = cockpit_repository::render_activation_recovery_prompt(&typed, language);
        assert!(localized.starts_with(title));
        assert!(localized.contains("accept_present_baseline"));
        assert!(localized.contains(&typed.request_digest.to_string()));
    }
    assert_eq!(
        fs::read(&contract_path).expect("read Contract"),
        before_contract
    );
    assert_eq!(
        fs::read(&summary_path).expect("read Summary"),
        before_summary
    );

    let relative_source = format!(".ai/evidence/{id}/present-response.json");
    let source_path = root.join(&relative_source);
    fs::create_dir_all(source_path.parent().expect("parent")).expect("evidence directory");
    let source = json!({"schemaVersion":1,"kind":"human_activation_recovery_response_source",
        "requestDigest":request["requestDigest"],"response":"accept_present_baseline",
        "humanActor":"human:isolated-test-fixture","respondedAt":"2026-10-17T00:00:00Z",
        "provenance":"Synthetic fixture response only; no real human or historical authentication."});
    let source_bytes = serde_json::to_vec(&source).expect("source JSON");
    fs::write(&source_path, &source_bytes).expect("fixture-only response source");
    let mut decision = json!({"schemaVersion":1,"decisionId":"activation-present-baseline-review",
        "response":"accept_present_baseline","requestDigest":request["requestDigest"],
        "humanActor":"human:isolated-test-fixture","recorderActor":"agent:test-fixture",
        "assurance":"self_declared","authoritySourcePath":relative_source,
        "authoritySourceDigest":Digest::sha256_bytes(&source_bytes),
        "respondedAt":"2026-10-17T00:00:00Z","reason":"Review only the exact present fixture baseline and retained unknowns."});
    let decision_path = directory.path().join("decision.json");
    if !existing_c_review {
        decision
            .as_object_mut()
            .expect("decision")
            .remove("requestDigest");

        let mut other_source = source.clone();
        other_source["requestDigest"] =
            json!(Digest::sha256_bytes(b"response for an older request"));
        let other_bytes = serde_json::to_vec(&other_source).expect("older response bytes");
        fs::write(&source_path, &other_bytes).expect("response for earlier fixture request");
        let mut older_decision = decision.clone();
        older_decision["authoritySourceDigest"] = json!(Digest::sha256_bytes(&other_bytes));
        let cases = [
            (
                decision.clone(),
                "recovery response source digest or size differs",
            ),
            (older_decision, "stale activation recovery request"),
        ];
        for (input, expected) in cases {
            if record_via_mcp {
                let rejected = mcp_call(
                    &root,
                    &runtime,
                    "work_item_activation_recovery_record",
                    json!({"workItemId": id, "decision": input}),
                );
                assert_eq!(
                    rejected.pointer("/result/isError"),
                    Some(&json!(true)),
                    "{rejected}"
                );
                assert!(rejected.to_string().contains(expected), "{rejected}");
            } else {
                fs::write(&decision_path, serde_json::to_vec(&input).unwrap()).unwrap();
                let rejected = cli(&[
                    "work-item",
                    "activation-recovery",
                    "record",
                    "--id",
                    id,
                    "--input",
                    decision_path.to_str().unwrap(),
                ]);
                assert!(!rejected.status.success());
                let diagnostic = String::from_utf8_lossy(&rejected.stderr);
                assert!(diagnostic.contains(expected), "{diagnostic}");
            }
        }
        assert_eq!(fs::read(&summary_path).unwrap(), before_summary);
        assert!(
            !root
                .join(format!(".ai/evidence/{id}.activation-recovery"))
                .exists()
        );
        fs::write(&source_path, &source_bytes).expect("restore exact response bytes");
    }
    let mut old_review = decision.clone();
    old_review["response"] = json!("confirm_review");
    fs::write(
        &decision_path,
        serde_json::to_vec(&old_review).expect("old review JSON"),
    )
    .expect("invalid decision input");
    let rejected = cli(&[
        "work-item",
        "activation-recovery",
        "record",
        "--id",
        id,
        "--input",
        decision_path.to_str().expect("path"),
    ]);
    assert!(
        !rejected.status.success(),
        "old B-style review cannot recover the gap"
    );
    assert_eq!(
        fs::read(&summary_path).expect("Summary unchanged"),
        before_summary
    );
    assert!(
        !root
            .join(format!(".ai/evidence/{id}.activation-recovery"))
            .exists()
    );
    fs::write(
        &decision_path,
        serde_json::to_vec(&decision).expect("decision JSON"),
    )
    .expect("decision input");
    let record: Value = if record_via_mcp {
        let recorded = mcp_call(
            &root,
            &runtime,
            "work_item_activation_recovery_record",
            json!({"workItemId":id,"decision":decision}),
        );
        assert_eq!(
            recorded.pointer("/result/isError"),
            Some(&json!(false)),
            "{recorded}"
        );
        serde_json::from_str(
            recorded["result"]["content"][0]["text"]
                .as_str()
                .expect("record text"),
        )
        .expect("MCP record JSON")
    } else {
        let recorded = cli(&[
            "work-item",
            "activation-recovery",
            "record",
            "--id",
            id,
            "--input",
            decision_path.to_str().expect("path"),
        ]);
        assert_success(&recorded, "record exact present fixture baseline");
        serde_json::from_slice(&recorded.stdout).expect("CLI record JSON")
    };
    assert_eq!(
        record["decision"]["requestDigest"],
        request["requestDigest"]
    );
    assert_eq!(record["request"], request);
    assert_eq!(record["historicalTransitionAuthentication"], "unknown");
    assert_eq!(record["businessAuthorityGranted"], false);
    assert_eq!(record["freshContractReviewRequired"], true);
    let before_duplicate = recovery_metadata_bytes(&root);
    let mut duplicate = record["decision"].clone();
    duplicate["reason"] = json!("A different decision cannot overwrite an accepted baseline");
    let duplicate = mcp_call(
        &root,
        &runtime,
        "work_item_activation_recovery_record",
        json!({"workItemId":id,"decision":duplicate}),
    );
    assert_eq!(
        duplicate.pointer("/result/isError"),
        Some(&json!(true)),
        "{duplicate}"
    );
    assert_eq!(recovery_metadata_bytes(&root), before_duplicate);
    assert_eq!(
        fs::read(&contract_path).expect("Contract remains unchanged"),
        before_contract
    );
    let status = cli(&["work-item", "status", "--id", id, "--json"]);
    assert_success(&status, "read recovered metadata status");
    let status: Value = serde_json::from_slice(&status.stdout).expect("status JSON");
    assert!(
        status["safeActions"]
            .as_array()
            .expect("actions")
            .contains(&json!("run_preflight")),
        "{status}"
    );
    assert!(
        !status["safeActions"]
            .as_array()
            .expect("actions")
            .contains(&json!("run_verification")),
        "{status}"
    );
    if material_interruption {
        let foreign = root.join("foreign-material-recovery.txt");
        let content = b"unrelated source must survive the diagnostic";
        fs::write(&foreign, content).expect("disposable unrelated fixture");
        let before_diagnosis = recovery_metadata_bytes(&root);
        let status_args = ["work-item", "status", "--id", id, "--json"];
        let blocked = cli(&status_args);
        assert_success(&blocked, "read interrupted recovered Work Item");
        let blocked: Value = serde_json::from_slice(&blocked.stdout).expect("blocked status JSON");
        assert!(
            blocked["blockers"]
                .as_array()
                .unwrap()
                .contains(&json!("material_review_projection_unavailable")),
            "{blocked}"
        );
        assert_eq!(blocked["humanDecisionRequired"], false, "{blocked}");
        assert!(
            blocked["blockers"]
                .as_array()
                .unwrap()
                .contains(&json!("activation_recovery_fresh_contract_review_required")),
            "{blocked}"
        );
        let explanation = &blocked["actionExplanation"];
        assert_eq!(
            explanation["recommendedAction"], "resolve_blockers",
            "{blocked}"
        );
        assert!(
            explanation["recommendationReason"]
                .as_str()
                .unwrap()
                .contains("work-item material-review plan"),
            "{blocked}"
        );
        for action in [
            "run_preflight",
            "record_governance_controls",
            "run_verification",
        ] {
            assert!(
                !blocked["safeActions"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(action)),
                "{blocked}"
            );
        }
        let plain = cli(&["work-item", "status", "--id", id]);
        assert_success(&plain, "plain interrupted status");
        assert!(String::from_utf8_lossy(&plain.stdout).contains("work-item material-review plan"));
        let mcp = mcp_call(
            &root,
            &runtime,
            "work_item_status",
            json!({"workItemId":id}),
        );
        let mcp_status = &mcp["result"]["structuredContent"];
        assert_eq!(&mcp_status["actionExplanation"], explanation, "{mcp}");
        let denied_preflight = cli(&["preflight", "--id", id]);
        assert!(!denied_preflight.status.success(), "{denied_preflight:?}");
        assert!(
            String::from_utf8_lossy(&denied_preflight.stderr)
                .contains("current action admission rejected requested action"),
            "{denied_preflight:?}"
        );
        let diagnosed = cli(&["work-item", "material-review", "plan", "--id", id]);
        assert!(!diagnosed.status.success(), "{diagnosed:?}");
        assert!(
            String::from_utf8_lossy(&diagnosed.stderr).contains("foreign-material-recovery.txt"),
            "{diagnosed:?}"
        );
        assert_eq!(fs::read(&foreign).expect("preserved fixture"), content);
        assert_eq!(recovery_metadata_bytes(&root), before_diagnosis);
        fs::remove_file(&foreign).expect("remove only the disposable fixture");
        let recovered = cli(&status_args);
        assert_success(&recovered, "status after material prerequisite changed");
        let recovered: Value =
            serde_json::from_slice(&recovered.stdout).expect("recoverable status");
        assert_eq!(
            recovered["actionExplanation"]["recommendedAction"], "run_preflight",
            "{recovered}"
        );
        assert_eq!(recovered["humanDecisionRequired"], true, "{recovered}");
    }
    let preflight: Value = if record_via_mcp {
        let result = mcp_call(&root, &runtime, "preflight", json!({"workItemId": id}));
        assert_eq!(result["result"]["isError"], false, "{result}");
        result["result"]["structuredContent"].clone()
    } else {
        let output = if existing_c_review {
            cli(&[
                "preflight",
                "--contract",
                contract_path.to_str().expect("path"),
            ])
        } else {
            cli(&["preflight", "--id", id])
        };
        assert_success(&output, "generate fresh current Contract review request");
        serde_json::from_slice(&output.stdout).expect("preflight JSON")
    };
    assert_eq!(
        preflight["reviewState"], "needs_human_confirmation",
        "{preflight}"
    );
    let fresh_summary: Value =
        serde_json::from_slice(&fs::read(&summary_path).expect("fresh Summary"))
            .expect("fresh Summary JSON");
    let contract: Value = serde_json::from_slice(&before_contract).expect("current Contract");
    let fresh_review = directory.path().join("post-recovery-fixture-review.json");
    fs::write(&fresh_review, serde_json::to_vec(&json!({"decisionEvidence": {
        "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
        "workItemId":id,"repositoryId":contract["repositoryId"],
        "contractDigest":cockpit_protocol::digest_json(&contract).expect("digest"),
        "preflightDecisionDigest":fresh_summary["preflightDecisionDigest"],
        "repositorySnapshotDigest":fresh_summary["preflightRepositorySnapshotDigest"],
        "recordedAt":record["recordedAt"],"recordedBy":"fixture:separate-post-recovery-review",
        "reason":"Separate synthetic current-Contract review after the recovery request; no real human approval."
    }})).expect("fresh review JSON")).expect("fresh review input");
    assert_success(
        &cli(&[
            "work-item",
            "controls",
            "--id",
            id,
            "--input",
            fresh_review.to_str().expect("path"),
        ]),
        "record separate current fixture review",
    );
    assert_success(
        &cli(&["verify", "--work-item", id, "--workers", "1"]),
        "only the separately reviewed fixture may verify",
    );
    let status = cli(&["work-item", "status", "--id", id, "--json"]);
    assert_success(
        &status,
        "read status after native verification projection refresh",
    );
    let status: Value = serde_json::from_slice(&status.stdout).expect("status JSON");
    assert_eq!(
        status["humanDecisionRequired"], false,
        "a native verification refresh must not create a review loop: {status}"
    );
    assert!(
        !status["blockers"]
            .as_array()
            .expect("blockers")
            .contains(&json!("activation_recovery_fresh_contract_review_required")),
        "{status}"
    );
    assert!(
        status["unknowns"]
            .as_array()
            .expect("unknowns")
            .contains(&json!("historical_transition_authentication_unknown")),
        "separate C review must not erase the missing historical authentication: {status}"
    );
    let outcome = cli(&["work-item", "outcome", "--id", id, "--json"]);
    assert_success(&outcome, "read honest post-recovery Outcome");
    let outcome: Value = serde_json::from_slice(&outcome.stdout).expect("Outcome JSON");
    assert!(
        outcome["unknowns"]
            .as_array()
            .expect("Outcome unknowns")
            .contains(&json!("historical_transition_authentication_unknown")),
        "{outcome}"
    );
    fs::remove_file(root.join(format!(
        ".ai/evidence/{id}.activation-recovery/committed.json"
    )))
    .expect("model a valid typed prepared-only recovery phase");
    let before_partial = recovery_metadata_bytes(&root);
    let partial = cli(&["work-item", "status", "--id", id, "--json"]);
    assert!(
        !partial.status.success(),
        "reviewed and verified C cannot hide a partial recovery phase"
    );
    assert!(
        String::from_utf8_lossy(&partial.stderr)
            .contains("unresolved activation recovery transaction"),
        "{}",
        String::from_utf8_lossy(&partial.stderr)
    );
    assert_eq!(recovery_metadata_bytes(&root), before_partial);
    let outcome = cli(&["work-item", "outcome", "--id", id, "--json"]);
    assert!(
        !outcome.status.success(),
        "a partial recovery cannot render an apparently complete Outcome"
    );
    assert_eq!(recovery_metadata_bytes(&root), before_partial);
}

#[test]
fn legacy_activation_requires_an_exact_present_baseline_decision_and_fresh_review() {
    assert_legacy_activation_recovery_flow(false, false, false);
}

#[test]
fn legacy_activation_mcp_record_requires_a_separate_current_contract_review() {
    assert_legacy_activation_recovery_flow(true, false, false);
}

#[test]
fn a_preexisting_c_receipt_cannot_preapprove_present_baseline_recovery() {
    assert_legacy_activation_recovery_flow(false, true, false);
}

#[test]
fn recorded_activation_recovery_diagnoses_unavailable_material_before_fresh_review() {
    assert_legacy_activation_recovery_flow(false, false, true);
}

fn recovery_metadata_bytes(root: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    fn walk(path: &Path, values: &mut Vec<(PathBuf, Vec<u8>)>) {
        if !path.exists() {
            return;
        }
        for entry in fs::read_dir(path).expect("metadata directory") {
            let entry = entry.expect("metadata entry");
            if entry.file_type().expect("entry type").is_dir() {
                walk(&entry.path(), values);
            } else {
                values.push((
                    entry.path(),
                    fs::read(entry.path()).expect("metadata bytes"),
                ));
            }
        }
    }
    let mut values = Vec::new();
    walk(&root.join(".ai"), &mut values);
    walk(&root.join(".git/.ai-cockpit"), &mut values);
    values.sort_by(|left, right| left.0.cmp(&right.0));
    values
}

#[test]
fn invalid_legacy_recovery_plans_preserve_all_metadata_bytes() {
    let directory = legacy_activation_fixture();
    let baseline = FixtureTreeSnapshot::capture(directory.path());
    for case in [
        "missing_start",
        "missing_checkpoint",
        "forged_checkpoint",
        "pending_amendment",
        "partial_recovery",
        "foreign_owner",
        "foreign_runtime",
        "unsupported_runtime",
        "new_forward_marker",
        "orphan_recovery_marker",
    ] {
        baseline.restore(directory.path());
        let root = directory.path().join("repo");
        let id = "WI-CLI-ACTIVATION-CONTINUITY";
        let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
        let mut summary: Value = serde_json::from_slice(&fs::read(&summary_path).expect("Summary"))
            .expect("Summary JSON");
        match case {
            "missing_start" => {
                summary["lifecycleFacts"]
                    .as_object_mut()
                    .expect("facts")
                    .remove("start");
            }
            "missing_checkpoint" => {
                summary["checkpointEvidence"] = json!([]);
            }
            "forged_checkpoint" => {
                for record in summary["checkpointEvidence"]
                    .as_array_mut()
                    .expect("checkpoint records")
                {
                    if record["stage"] == "before_edit" {
                        record["contractHash"] = json!(Digest::sha256_bytes(b"forged checkpoint"));
                    }
                    if record["stage"] == "contract_amendment_revalidation" {
                        record["originalBeforeEditContractHash"] =
                            json!(Digest::sha256_bytes(b"forged checkpoint"));
                    }
                }
            }
            "pending_amendment" => {
                fs::remove_file(root.join(format!(
                    ".ai/evidence/{id}.contract-amendments/00000002.committed.json"
                )))
                .expect("model pending fixture");
            }
            "partial_recovery" => {
                let partial = root.join(format!(".ai/evidence/{id}.activation-recovery"));
                fs::create_dir(&partial).expect("partial directory");
                fs::write(partial.join("prepared.json"), b"{}").expect("partial fixture phase");
            }
            "foreign_owner" => {
                git(&root, &["checkout", "-qb", "foreign-fixture-owner"]);
            }
            "new_forward_marker" => {
                summary["activationContinuity"] = json!({"capability":"activation_continuity_recovery_v1","journalRelevant":true});
            }
            "orphan_recovery_marker" => {
                summary["activationRecovery"] = json!({"schemaVersion":1,
                    "requestDigest":Digest::sha256_bytes(b"missing recovery record"),
                    "historicalTransitionAuthentication":"unknown","businessAuthorityGranted":false,
                    "freshContractReviewRequired":true});
            }
            _ => {}
        }
        fs::write(
            &summary_path,
            serde_json::to_vec(&summary).expect("fixture Summary JSON"),
        )
        .expect("fixture mutation");
        let before = recovery_metadata_bytes(&root);
        let mut runtime = candidate_runtime();
        if case == "foreign_runtime" {
            runtime.runtime_digest = Digest::sha256_bytes(b"foreign fixture Runtime");
        }
        if case == "unsupported_runtime" {
            runtime.runtime_version = "0.2.105".into();
        }
        let response = mcp_call(
            &root,
            &runtime,
            "work_item_activation_recovery_plan",
            json!({"workItemId":id}),
        );
        if response.pointer("/result/isError") != Some(&json!(true)) {
            let preserved = directory.keep();
            panic!(
                "{case}: unexpected request; fixture preserved at {}; {response}",
                preserved.display()
            );
        }
        assert_eq!(
            recovery_metadata_bytes(&root),
            before,
            "{case} must not repair or publish metadata implicitly"
        );
    }
}

#[test]
fn recovery_request_binds_native_environment_and_raw_review_bytes() {
    let directory = legacy_activation_fixture();
    let root = directory.path().join("repo");
    let id = "WI-CLI-ACTIVATION-CONTINUITY";
    let planned = run_cli(&[
        "work-item",
        "activation-recovery",
        "plan",
        "--id",
        id,
        "--repo",
        root.to_str().expect("root"),
    ]);
    assert_success(&planned, "plan bound metadata request");
    let request: Value = serde_json::from_slice(&planned.stdout).expect("request");
    let observed = cockpit_repository::RepositoryExecutionContext::capture(&root)
        .expect("context")
        .observe_environment_identity()
        .expect("actual environment");
    assert_eq!(
        request["environmentDigest"],
        json!(observed.environment_digest)
    );
    let review = fs::read(root.join(format!(".ai/decisions/{id}.preflight-review.json")))
        .expect("historical review bytes");
    assert_eq!(
        request["rawEvidenceDigests"]["preflight-review"],
        json!(Digest::sha256_bytes(&review))
    );
}

fn fixture_present_recovery_decision(root: &Path, request: &Value) -> Value {
    let id = "WI-CLI-ACTIVATION-CONTINUITY";
    let relative = format!(".ai/evidence/{id}/actual-fixture-response.json");
    let path = root.join(&relative);
    fs::create_dir_all(path.parent().expect("response parent")).expect("response directory");
    let source = json!({"schemaVersion":1,"kind":"human_activation_recovery_response_source",
        "requestDigest":request["requestDigest"],"response":"accept_present_baseline",
        "humanActor":"human:isolated-test-fixture","respondedAt":"2026-10-17T00:00:00Z",
        "provenance":"Synthetic response in an isolated test only; no real human authentication."});
    let bytes = serde_json::to_vec(&source).expect("response JSON");
    fs::write(path, &bytes).expect("fixture response source");
    json!({"schemaVersion":1,"decisionId":"activation-present-baseline-review",
        "response":"accept_present_baseline","requestDigest":request["requestDigest"],
        "humanActor":"human:isolated-test-fixture","recorderActor":"agent:test-fixture",
        "assurance":"self_declared","authoritySourcePath":relative,
        "authoritySourceDigest":Digest::sha256_bytes(&bytes),"respondedAt":"2026-10-17T00:00:00Z",
        "reason":"Accept only the exact isolated present baseline, retaining all historical unknowns."})
}

#[test]
fn stale_or_substituted_recovery_decisions_never_publish_or_finish_metadata() {
    let directory = legacy_activation_fixture();
    let baseline = FixtureTreeSnapshot::capture(directory.path());
    for case in [
        "request",
        "summary",
        "contract",
        "history",
        "head",
        "registration",
        "environment",
        "source",
        "agent_as_human",
        "blank_human",
        "old_review_source",
        "partial_recovery",
        "pending_amendment",
        "unknown_field",
    ] {
        baseline.restore(directory.path());
        let root = directory.path().join("repo");
        let id = "WI-CLI-ACTIVATION-CONTINUITY";
        let planned = run_cli(&[
            "work-item",
            "activation-recovery",
            "plan",
            "--id",
            id,
            "--repo",
            root.to_str().expect("root"),
        ]);
        assert_success(&planned, "plan current recovery fixture");
        let request: Value = serde_json::from_slice(&planned.stdout).expect("request");
        let mut decision = fixture_present_recovery_decision(&root, &request);
        let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
        let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
        let source_path = root.join(
            decision["authoritySourcePath"]
                .as_str()
                .expect("source path"),
        );
        match case {
            "request" => {
                decision["requestDigest"] = json!(Digest::sha256_bytes(b"another request"));
            }
            "summary" => {
                let mut value: Value =
                    serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
                value["fixtureNote"] = json!("changed after request");
                fs::write(&summary_path, serde_json::to_vec(&value).unwrap()).unwrap();
            }
            "contract" => {
                let mut value: Value =
                    serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
                value["goal"] = json!("a different current Contract");
                fs::write(&contract_path, serde_json::to_vec(&value).unwrap()).unwrap();
            }
            "history" => {
                let path = root.join(format!(
                    ".ai/evidence/{id}.contract-amendments/00000001.prepared.json"
                ));
                let mut value: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
                value["prepared"]["request"]["reason"] = json!("changed raw history after request");
                fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
            }
            "head" => {
                git(
                    &root,
                    &[
                        "commit",
                        "--allow-empty",
                        "-qm",
                        "advance isolated fixture HEAD",
                    ],
                );
            }
            "registration" => {
                let input = directory.path().join("registration.json");
                let mut value: Value = serde_json::from_slice(&fs::read(&input).unwrap()).unwrap();
                value["generation"] = json!(2);
                fs::write(&input, serde_json::to_vec(&value).unwrap()).unwrap();
                let registered = run_cli(&[
                    "work-item",
                    "coordination",
                    "register",
                    "--repo",
                    root.to_str().unwrap(),
                    "--input",
                    input.to_str().unwrap(),
                ]);
                assert_success(&registered, "advance actual native fixture registration");
            }
            "source" => {
                fs::write(&source_path, b"{}").unwrap();
            }
            "agent_as_human" | "blank_human" => {
                let mut value: Value =
                    serde_json::from_slice(&fs::read(&source_path).unwrap()).unwrap();
                value["humanActor"] = if case == "blank_human" {
                    json!("human:   ")
                } else {
                    json!("agent:cannot-supply-human-decision")
                };
                let bytes = serde_json::to_vec(&value).unwrap();
                fs::write(&source_path, &bytes).unwrap();
                decision["humanActor"] = value["humanActor"].clone();
                decision["authoritySourceDigest"] = json!(Digest::sha256_bytes(&bytes));
            }
            "old_review_source" => {
                let bytes =
                    fs::read(root.join(format!(".ai/decisions/{id}.preflight-review.json")))
                        .unwrap();
                fs::write(&source_path, &bytes).unwrap();
                decision["authoritySourceDigest"] = json!(Digest::sha256_bytes(&bytes));
            }
            "partial_recovery" => {
                let partial = root.join(format!(".ai/evidence/{id}.activation-recovery"));
                fs::create_dir(&partial).unwrap();
                fs::write(partial.join("prepared.json"), b"{}").unwrap();
            }
            "pending_amendment" => {
                fs::remove_file(root.join(format!(
                    ".ai/evidence/{id}.contract-amendments/00000002.committed.json"
                )))
                .unwrap();
            }
            "unknown_field" => {
                decision["unsupported"] = json!(true);
            }
            _ => {}
        }
        let input = directory.path().join("recovery-decision.json");
        fs::write(&input, serde_json::to_vec(&decision).unwrap()).unwrap();
        let before = recovery_metadata_bytes(&root);
        if case == "unknown_field" {
            let response = mcp_call(
                &root,
                &candidate_runtime(),
                "work_item_activation_recovery_record",
                json!({"workItemId":id,"decision":decision}),
            );
            assert_eq!(
                response.pointer("/result/isError"),
                Some(&json!(true)),
                "{case}: {response}"
            );
        } else {
            let mut command = Command::new(candidate_binary());
            command.args([
                "work-item",
                "activation-recovery",
                "record",
                "--repo",
                root.to_str().unwrap(),
                "--id",
                id,
                "--input",
                input.to_str().unwrap(),
            ]);
            if case == "environment" {
                let original = std::env::var_os("CARGO_BUILD_JOBS");
                let changed = if original.as_deref() == Some(std::ffi::OsStr::new("2")) {
                    "1"
                } else {
                    "2"
                };
                assert_ne!(original.as_deref(), Some(std::ffi::OsStr::new(changed)));
                command.env("CARGO_BUILD_JOBS", changed);
            }
            let output = command.output().expect("record fixture decision");
            if output.status.success() {
                let preserved = directory.keep();
                panic!(
                    "{case}: unexpected recovery publication; fixture preserved at {}; response bytes={}, raw digest={}",
                    preserved.display(),
                    output.stdout.len(),
                    Digest::sha256_bytes(&output.stdout)
                );
            }
        }

        assert_eq!(
            recovery_metadata_bytes(&root),
            before,
            "{case}: refusal must preserve every existing phase and byte"
        );
    }
}

fn confirm_delegated_fixture_owner(root: &Path, wi: &str) {
    let active = root.join(".ai/work-items/active");
    let contract: Value = serde_json::from_slice(
        &fs::read(active.join(format!("{wi}.contract.json"))).expect("Contract"),
    )
    .expect("JSON");
    let summary: Value = serde_json::from_slice(
        &fs::read(active.join(format!("{wi}.summary.json"))).expect("Summary"),
    )
    .expect("JSON");
    record_work_item_governance_controls_with_runtime(root, wi, &json!({"intentAlignment":{"state":"unknown","evidence":[],"reason":"isolated bounded flow is planned, not yet validated or measured"},"decisionEvidence": {
        "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
        "workItemId":wi,"repositoryId":repository_id(root),"contractDigest":cockpit_protocol::digest_json(&contract).expect("digest"),
        "preflightDecisionDigest":summary["preflightDecisionDigest"],"repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
        "recordedAt":"2026-10-23T00:00:00Z","recordedBy":"human:synthetic-isolated-fixture",
        "reason":"synthetic native owner baseline, no real external identity authentication"
    }}), &candidate_runtime()).expect("synthetic owner review");
}

#[test]
fn delegated_cli_mcp_flow_executes_checks_after_one_synthetic_baseline_review() {
    let root = repository();
    let root_path: &::std::path::Path = root.path();
    let wi = "WI-CLI-DELEGATED-FLOW";
    let policy = json!({"schemaVersion":1,"reviewerActor":"agent:fixture","authoritySource":"user:synthetic-flow",
        "allowedChanges":["append_verification"],"preapprovedCommands":["git status --porcelain", "git ls-files --error-unmatch retry-fixture.txt"]});
    let input = tempfile::NamedTempFile::new().expect("policy file");
    fs::write(
        input.path(),
        serde_json::to_vec(&policy).expect("policy JSON"),
    )
    .expect("input");
    let start = run_cli(&[
        "start",
        "--deliverable",
        "repository_work",
        "--repo",
        root_path.to_str().expect("path"),
        "--id",
        wi,
        "--intent",
        "isolated bounded development",
        "--goal",
        "one baseline review",
        "--scope",
        "**",
        "--authority",
        "authorized",
        "--acceptance",
        "exact checks execute",
        "--verification",
        "git diff --check",
        "--development-review",
        input.path().to_str().expect("input path"),
        "--prepare",
    ]);
    assert_success(&start, "opt-in prepared start");
    let started: Value = serde_json::from_slice(&start.stdout).expect("start JSON");
    assert!(
        started["preflight"]["humanDecisionRequest"].is_object(),
        "{started}"
    );
    confirm_delegated_fixture_owner(root_path, wi);
    let contract_path = root_path.join(format!(".ai/work-items/active/{wi}.contract.json"));
    assert_success(
        &run_cli(&[
            "preflight",
            "--repo",
            root_path.to_str().expect("path"),
            "--contract",
            contract_path.to_str().expect("Contract path"),
        ]),
        "reviewed preflight",
    );
    assert_success(
        &run_cli(&[
            "checkpoint",
            "--repo",
            root_path.to_str().expect("path"),
            "--id",
            wi,
        ]),
        "checkpoint",
    );
    fs::create_dir_all(root_path.join("docs/work-items")).expect("fixture docs");
    fs::create_dir_all(root_path.join("docs/reference")).expect("fixture parity");
    for suffix in ["", ".zh-CN", ".ja"] {
        fs::write(root_path.join(format!("docs/work-items/{wi}{suffix}.md")),format!("---\nworkItemId: {wi}\nlastVerifiedBy: {wi}\nstatus: in_progress\n---\nSynthetic bounded-development fixture; no delivered capability.\n")).expect("required fixture projection");
        fs::write(
            root_path.join(format!("docs/reference/reference-parity{suffix}.md")),
            format!("| {wi} | In progress | synthetic fixture |\n"),
        )
        .expect("required fixture parity");
    }

    git(root_path, &["add", "docs"]);
    git(
        root_path,
        &["commit", "-qm", "in-scope fixture documentation"],
    );
    assert_success(
        &run_cli(&[
            "preflight",
            "--repo",
            root_path.to_str().expect("path"),
            "--contract",
            contract_path.to_str().expect("path"),
        ]),
        "fresh preflight after in-scope documentation work",
    );

    let before: Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("Contract")).expect("JSON");
    let owner_path = root_path.join(format!(".ai/decisions/{wi}.preflight-review.json"));
    let owner_bytes = fs::read(&owner_path).expect("owner receipt");
    let amended = mcp_call(
        root_path,
        &candidate_runtime(),
        "work_item_amend",
        json!({"workItemId":wi,"request":{
            "schemaVersion":1,"changeId":"exact-preapproved-command","expectedContractDigest":cockpit_protocol::digest_json(&before).expect("digest"),
            "reason":"add the exact owner-preapproved check","changes":[{"path":"/verification","operation":"add","value":"git status --porcelain"}],
            "developmentReview":{"actor":"agent:fixture","authoritySource":"user:synthetic-flow","assurance":"self_declared","operations":["review_development_amendment"],"policyRefs":[],"evidenceRefs":[]}
        }}),
    );
    assert_eq!(
        amended.pointer("/result/isError"),
        Some(&json!(false)),
        "{amended}"
    );
    let output = run_cli(&[
        "preflight",
        "--repo",
        root_path.to_str().expect("path"),
        "--contract",
        contract_path.to_str().expect("path"),
    ]);
    if !output.status.success() {
        let status = run_cli(&[
            "work-item",
            "status",
            "--repo",
            root_path.to_str().expect("path"),
            "--id",
            wi,
            "--json",
        ]);
        eprintln!(
            "actual failed-flow status: {}",
            String::from_utf8_lossy(&status.stdout)
        );
    }
    assert_success(&output, "technical preflight");
    let report: Value = serde_json::from_slice(&output.stdout).expect("preflight JSON");
    assert!(report["humanDecisionRequest"].is_null(), "{report}");
    let output = run_cli(&[
        "verify",
        "--repo",
        root_path.to_str().expect("path"),
        "--work-item",
        wi,
    ]);
    assert_success(&output, "fresh delegated verify");
    let attempt_dir = root_path.join(".ai/evidence");
    let attempts: Vec<Value> = fs::read_dir(&attempt_dir)
        .expect("evidence")
        .map(|e| e.expect("entry").path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&format!("{wi}.verification-attempt.")))
        })
        .map(|p| serde_json::from_slice(&fs::read(p).expect("attempt")).expect("attempt JSON"))
        .collect();
    assert_eq!(
        attempts.len(),
        7,
        "complete native observation inventory: {attempts:?}"
    );
    let parents = attempts
        .iter()
        .filter(|value| value["kind"] == "verification_attempt")
        .collect::<Vec<_>>();
    assert_eq!(parents.len(), 1, "exactly one native terminal parent");
    let parent = parents[0];
    assert_eq!(parent["state"], "execution_completed");
    assert_eq!(
        parent["commands"]
            .as_array()
            .expect("actual commands")
            .len(),
        2
    );
    assert_eq!(parent["receipt"]["nodesExecuted"], 2);
    assert_eq!(parent["receipt"]["nodesReused"], 0);
    assert_eq!(parent["receipt"]["processesSpawned"], 2);
    let run_checkpoints = attempts
        .iter()
        .filter(|value| value["kind"] == "verification_run_checkpoint")
        .collect::<Vec<_>>();
    assert_eq!(run_checkpoints.len(), 2);
    assert_eq!(
        run_checkpoints
            .iter()
            .filter(|v| v["state"] == "run_prepared")
            .count(),
        1
    );
    assert_eq!(
        run_checkpoints
            .iter()
            .filter(|v| v["state"] == "run_completed")
            .count(),
        1
    );
    for checkpoint in &run_checkpoints {
        assert_eq!(checkpoint["runId"], parent["runId"]);
        let mut commands = checkpoint["commands"]
            .as_array()
            .expect("run commands")
            .clone();
        for command in &mut commands {
            command
                .as_object_mut()
                .expect("command object")
                .remove("plannedNode");
        }
        assert_eq!(Value::Array(commands), parent["commands"]);
        if checkpoint["state"] == "run_completed" {
            assert_eq!(checkpoint["parentAttemptId"], parent["attemptId"]);
        }
    }
    let node_checkpoints = attempts
        .iter()
        .filter(|value| value["kind"] == "verification_execution_checkpoint")
        .collect::<Vec<_>>();
    assert_eq!(node_checkpoints.len(), 4);
    let mut execution_ids = std::collections::BTreeSet::new();
    for command in parent["commands"].as_array().expect("parent commands") {
        let observations = node_checkpoints
            .iter()
            .filter(|v| v["commands"][0]["nodeId"] == command["nodeId"])
            .collect::<Vec<_>>();
        assert_eq!(observations.len(), 2);
        let prepared = observations
            .iter()
            .find(|v| v["state"] == "execution_prepared")
            .expect("exact native prepared node");
        let completed = observations
            .iter()
            .find(|v| v["state"] == "node_execution_completed")
            .expect("exact native completed node");
        assert_eq!(prepared["executionId"], completed["executionId"]);
        assert!(
            execution_ids.insert(
                prepared["executionId"]
                    .as_str()
                    .expect("execution ID")
                    .to_owned()
            )
        );
        assert_eq!(prepared["commands"][0], *command);
        assert_eq!(completed["commands"][0], *command);
        let parent_record = parent["executionRecords"]
            .as_array()
            .expect("parent execution records")
            .iter()
            .find(|record| record["nodeId"] == command["nodeId"])
            .expect("actual parent node record");
        assert_eq!(completed["executionRecords"][0], *parent_record);
    }
    for checkpoint in run_checkpoints.iter().chain(node_checkpoints.iter()) {
        for key in [
            "workItemId",
            "repositoryId",
            "runtimeVersion",
            "runtimeDigest",
            "contractDigest",
            "contractExecutionScopeDigest",
            "repositorySnapshotDigest",
        ] {
            assert_eq!(checkpoint[key], parent[key], "checkpoint binding {key}");
        }
        assert_eq!(checkpoint["passed"], false);
        assert_eq!(checkpoint["postExecutionIdentityValidated"], false);
        let mut unsigned = (**checkpoint).clone();
        unsigned
            .as_object_mut()
            .expect("checkpoint object")
            .remove("checkpointId");
        assert_eq!(
            checkpoint["checkpointId"],
            serde_json::to_value(
                cockpit_protocol::digest_json(&unsigned).expect("checkpoint digest")
            )
            .expect("digest wire")
        );
    }
    let contract: Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("Contract")).expect("JSON");
    let extra = mcp_call(
        root_path,
        &candidate_runtime(),
        "work_item_amend",
        json!({"workItemId":wi,"request":{
            "schemaVersion":1,"changeId":"retry-preapproved-command","expectedContractDigest":cockpit_protocol::digest_json(&contract).expect("digest"),
            "reason":"exercise a genuine failed preapproved check and bounded retry",
            "changes":[{"path":"/verification","operation":"add","value":"git ls-files --error-unmatch retry-fixture.txt"}],
            "developmentReview":{"actor":"agent:fixture","authoritySource":"user:synthetic-flow","assurance":"self_declared","operations":["review_development_amendment"],"policyRefs":[],"evidenceRefs":[]}
        }}),
    );
    assert_eq!(
        extra.pointer("/result/isError"),
        Some(&json!(false)),
        "{extra}"
    );
    assert_success(
        &run_cli(&[
            "preflight",
            "--repo",
            root_path.to_str().expect("path"),
            "--contract",
            contract_path.to_str().expect("path"),
        ]),
        "retry-check preflight",
    );
    let failed = run_cli(&[
        "verify",
        "--repo",
        root_path.to_str().expect("path"),
        "--work-item",
        wi,
    ]);
    assert!(
        !failed.status.success(),
        "missing tracked fixture must produce a real command failure"
    );
    let evidence = root_path.join(".ai/evidence");
    let failed_files: Vec<_> = fs::read_dir(&evidence)
        .expect("evidence")
        .map(|e| e.expect("entry").path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&format!("{wi}.verification-attempt.")))
        })
        .filter_map(|p| {
            let bytes = fs::read(&p).expect("attempt");
            let value: Value = serde_json::from_slice(&bytes).expect("JSON");
            (value["state"] == "execution_failed").then_some((p, bytes))
        })
        .collect();
    assert_eq!(failed_files.len(), 1);
    fs::write(
        root_path.join("retry-fixture.txt"),
        "satisfy the already approved check\n",
    )
    .expect("in-scope correction");
    git(root_path, &["add", "retry-fixture.txt"]);
    git(root_path, &["commit", "-qm", "correct the scoped fixture"]);
    let active = root_path.join(".ai/work-items/active");
    let c: Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("Contract")).expect("JSON");
    let summary: Value = serde_json::from_slice(
        &fs::read(active.join(format!("{wi}.summary.json"))).expect("Summary"),
    )
    .expect("JSON");
    let runtime = candidate_runtime();
    let mut retry = ::serde_json::json!({
        "schemaVersion":1,"decisionId":"work-item-recovery","decision":"retry","workItemId":wi,"repositoryId":repository_id(root_path),
        "predecessorWorkItemId":wi,"predecessorContractDigest":cockpit_protocol::digest_json(&c).expect("digest"),
        "predecessorSummaryDigest":cockpit_protocol::digest_json(&summary).expect("digest"),
        "runtimeVersion":runtime.runtime_version,"runtimeDigest":runtime.runtime_digest,"actor":"agent:fixture",
        "authoritySource":"user:synthetic-flow","reason":"retry the same exact approved checks after scoped correction; not a human review",
        "decidedAt":"2026-10-23T00:00:00Z","resumeCondition":"execute all exact current checks"
    });
    let outcome_path = active.join(format!("{wi}.outcome.json"));
    if outcome_path.exists() {
        let outcome: Value =
            serde_json::from_slice(&fs::read(outcome_path).expect("Outcome")).expect("JSON");
        retry["predecessorOutcomeDigest"] =
            json!(cockpit_protocol::digest_json(&outcome).expect("digest"));
    }
    let events_path = active.join(format!("{wi}.events.jsonl"));
    if events_path.exists() {
        retry["predecessorEventsDigest"] = json!(Digest::sha256_bytes(
            &fs::read(events_path).expect("events")
        ));
    }
    let retry_input = tempfile::NamedTempFile::new().expect("recovery decision input");
    let recover = || {
        run_cli(&[
            "work-item",
            "recover",
            "--repo",
            root_path.to_str().expect("path"),
            "--id",
            wi,
            "--input",
            retry_input.path().to_str().expect("path"),
        ])
    };
    let mut stale_retry = retry.clone();
    stale_retry["predecessorContractDigest"] = json!(Digest::sha256_bytes(b"prior contract"));
    fs::write(
        retry_input.path(),
        serde_json::to_vec(&stale_retry).unwrap(),
    )
    .unwrap();
    let refused = recover();
    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr)
            .contains("work-item outcome --repo <REPO> --id <ID> --json"),
        "{refused:?}"
    );
    fs::write(retry_input.path(), serde_json::to_vec(&retry).unwrap()).unwrap();
    let recovered = recover();
    assert_success(
        &recovered,
        "actual bounded retry receipt via the public CLI",
    );
    let recovered_receipt: Value =
        serde_json::from_slice(&recovered.stdout).expect("recovery JSON");
    assert_eq!(recovered_receipt["decision"], "retry");
    assert_eq!(recovered_receipt["workItemId"], wi);
    assert_success(
        &run_cli(&[
            "verify",
            "--repo",
            root_path.to_str().expect("path"),
            "--work-item",
            wi,
        ]),
        "fresh retry",
    );
    let envelope: Value = serde_json::from_slice(
        &fs::read(evidence.join(format!("{wi}.verification.json"))).expect("verification"),
    )
    .expect("JSON");
    assert_eq!(envelope["receipt"]["nodesExecuted"], 3);
    assert_eq!(envelope["receipt"]["nodesReused"], 0);
    for (path, bytes) in failed_files {
        assert_eq!(fs::read(path).expect("old failure remains"), bytes);
    }
    assert_eq!(fs::read(owner_path).expect("owner unchanged"), owner_bytes);
}

#[test]
fn initial_verified_or_malformed_scenarios_do_not_create_lifecycle_records() {
    for (i,entry) in [json!({"scenario":"already-passed","required":true,"status":"verified","evidence":["invented"]}),
        json!({"scenario":"","required":true,"status":"unverified","evidence":[]})].into_iter().enumerate() {
        let root=repository();let wi=format!("WI-INVALID-INITIAL-{i}");let input=tempfile::NamedTempFile::new().expect("input");
        fs::write(input.path(),serde_json::to_vec(&json!([entry.clone()])).expect("JSON")).expect("input");
        let output=run_cli(&["start","--deliverable","repository_work","--repo",root.path().to_str().expect("path"),"--id",&wi,"--intent","initial plan","--goal","reject invalid plan","--scope","**","--authority","authorized","--scenario-coverage",input.path().to_str().expect("path")]);
        assert!(!output.status.success());assert!(!root.path().join(format!(".ai/work-items/active/{wi}.contract.json")).exists());
        let mcp=mcp_call(root.path(),&candidate_runtime(),"work_item_start",json!({"deliverable":"repository_work","workItemId":wi,"intent":"initial plan","goal":"reject invalid plan","scope":["**"],"authority":"authorized","scenarioCoverage":[entry]}));
        assert_eq!(mcp.pointer("/result/isError"),Some(&json!(true)),"{mcp}");
        assert!(!root.path().join(format!(".ai/work-items/active/{wi}.summary.json")).exists());
    }
}

#[test]
fn initial_unverified_scenario_with_evidence_is_rejected_before_record_creation() {
    for transport in ["cli", "mcp"] {
        let root = repository();
        let root_path = root.path();
        let wi = "WI-INITIAL-EVIDENCE-CONTROL";
        let active = root_path.join(".ai/work-items/active");
        for reject in [true, false] {
            let evidence = if reject {
                json!(["invented"])
            } else {
                json!([])
            };
            let scenarios = json!([{
                "scenario": "initial-evidence-boundary",
                "required": true,
                "status": "unverified",
                "evidence": evidence,
                "expected": "Only an empty-evidence initial plan is accepted.",
                "verificationPlan": "git diff --check",
                "reason": null,
                "expectedResult": null,
                "expectedOutcome": null,
                "description": null
            }]);
            let diagnostic = "initial plan must be unverified with empty evidence";
            if transport == "cli" {
                let input = tempfile::NamedTempFile::new().expect("scenario input");
                fs::write(input.path(), serde_json::to_vec(&scenarios).expect("JSON"))
                    .expect("write scenario input");
                let output = run_cli(&[
                    "start",
                    "--deliverable",
                    "repository_work",
                    "--repo",
                    root_path.to_str().expect("repository path"),
                    "--id",
                    wi,
                    "--intent",
                    "initial evidence boundary",
                    "--goal",
                    "accept an otherwise identical empty-evidence plan",
                    "--scope",
                    "**",
                    "--authority",
                    "authorized",
                    "--acceptance",
                    "initial execution evidence is rejected",
                    "--verification",
                    "git diff --check",
                    "--scenario-coverage",
                    input.path().to_str().expect("input path"),
                ]);
                if reject {
                    assert!(!output.status.success(), "evidence-bearing CLI start");
                    assert!(
                        String::from_utf8_lossy(&output.stderr).contains(diagnostic),
                        "wrong CLI rejection: {output:?}"
                    );
                } else {
                    assert_success(&output, "empty-evidence CLI control");
                }
            } else {
                let response = mcp_call(
                    root_path,
                    &candidate_runtime(),
                    "work_item_start",
                    json!({"deliverable":"repository_work",
                        "workItemId": wi,
                        "intent": "initial evidence boundary",
                        "goal": "accept an otherwise identical empty-evidence plan",
                        "scope": ["**"],
                        "authority": "authorized",
                        "acceptanceCriteria": ["initial execution evidence is rejected"],
                        "verification": ["git diff --check"],
                        "scenarioCoverage": scenarios
                    }),
                );
                assert_eq!(
                    response.pointer("/result/isError"),
                    Some(&json!(reject)),
                    "{response}"
                );
                if reject {
                    assert!(response.to_string().contains(diagnostic), "{response}");
                }
            }
            if reject {
                for suffix in [
                    "contract.json",
                    "summary.json",
                    "events.jsonl",
                    "outcome.json",
                ] {
                    assert!(
                        !active.join(format!("{wi}.{suffix}")).exists(),
                        "{transport}: rejected input created {suffix}"
                    );
                }
            } else {
                for suffix in ["contract", "summary"] {
                    let saved: Value = serde_json::from_slice(
                        &fs::read(active.join(format!("{wi}.{suffix}.json")))
                            .expect("accepted control record"),
                    )
                    .expect("record JSON");
                    assert_eq!(
                        saved["scenarioCoverage"], scenarios,
                        "{transport}: {suffix}"
                    );
                }
            }
        }
    }
}

#[test]
fn explicit_task_caller_and_resumption_assessment_match_cli_and_mcp() {
    let root = repository();
    let mut request = typed_request(root.path());
    request.change_id = "bounded-task-adapters".into();
    request.changes = vec![ContractAmendmentChange {
        path: "/governanceProfile".into(),
        operation: ContractAmendmentOperation::Set,
        value: Some(json!({"taskAuthorization":{
            "schemaVersion":1,"agentActor":"agent:adapter-task", "authoritySource":"fixture:explicit-owner",
            "allowedActions":["modify_source","run_preflight","run_verification","record_governance_controls","review_development_amendment",cockpit_protocol::RECORD_SELECTED_LINEAGE_ACTION],
            "closeoutActions":[],"expiresAt":"2099-01-01T00:00:00Z","publicTarget":null
        }})),
    }];
    cockpit_repository::apply_work_item_contract_amendment(
        root.path(),
        WORK_ITEM_ID,
        &request,
        &candidate_runtime(),
    )
    .unwrap();
    let repository_path = root.path().to_str().unwrap();
    let contract_path = root.path().join(format!(
        ".ai/work-items/active/{WORK_ITEM_ID}.contract.json"
    ));
    let preflight = run_cli(&[
        "preflight",
        "--repo",
        repository_path,
        "--contract",
        contract_path.to_str().unwrap(),
    ]);
    assert_success(&preflight, "native owner-review observation");
    let contract = retained_document(root.path(), "contract");
    let summary = retained_document(root.path(), "summary");
    record_work_item_governance_controls_with_runtime(
        root.path(),
        WORK_ITEM_ID,
        &json!({"decisionEvidence":{
            "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
            "repositoryId":repository_id(root.path()),"workItemId":WORK_ITEM_ID,
            "contractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":"2026-10-24T18:00:00Z","recordedBy":"agent:isolated-test-recorder",
            "reason":"Synthetic native adapter fixture, not external human identity authentication."
        }}),
        &candidate_runtime(),
    )
    .unwrap();
    let caller = json!({"schemaVersion":1,"actor":"agent:adapter-task","authoritySource":"fixture:explicit-owner","assurance":"self_declared"});
    let query = json!({"schemaVersion":1,"caller":caller,"action":"modify_source","paths":["README.md"],"publicTarget":null});
    let input = tempfile::NamedTempFile::new().unwrap();
    fs::write(input.path(), serde_json::to_vec(&query).unwrap()).unwrap();
    let output = run_cli(&[
        "work-item",
        "status",
        "--repo",
        repository_path,
        "--id",
        WORK_ITEM_ID,
        "--json",
        "--authorization-request",
        input.path().to_str().unwrap(),
    ]);
    assert_success(&output, "CLI exact task intent");
    let cli: Value = serde_json::from_slice(&output.stdout).unwrap();
    let mcp = mcp_call(
        root.path(),
        &candidate_runtime(),
        "work_item_status",
        json!({"workItemId":WORK_ITEM_ID,"authorizationRequest":query}),
    );
    assert_eq!(mcp["result"]["isError"], false, "{mcp}");
    assert_eq!(
        cli["authorizationAssessment"],
        mcp["result"]["structuredContent"]["authorizationAssessment"]
    );
    assert_eq!(cli["authorizationAssessment"]["authorized"], true);
    assert_eq!(
        cli["authorizationAssessment"]["nextAction"],
        "check_host_boundary"
    );
    let before_contract = retained_document(root.path(), "contract");
    let before_summary = retained_document(root.path(), "summary");
    let mut other_caller = caller.clone();
    other_caller["actor"] = json!("agent:ungranted-adapter-task");
    for (action, exact_caller, authorized, next) in [
        (
            "review_development_amendment",
            &caller,
            true,
            "check_operation_boundary",
        ),
        (
            cockpit_protocol::RECORD_SELECTED_LINEAGE_ACTION,
            &caller,
            true,
            "check_operation_boundary",
        ),
        (
            cockpit_protocol::RECORD_SELECTED_LINEAGE_ACTION,
            &other_caller,
            false,
            "stop",
        ),
        ("unknown_task_action", &caller, false, "stop"),
    ] {
        let question = json!({"schemaVersion":1,"caller":exact_caller,"action":action,"paths":[],"publicTarget":null});
        fs::write(input.path(), serde_json::to_vec(&question).unwrap()).unwrap();
        let output = run_cli(&[
            "work-item",
            "status",
            "--repo",
            repository_path,
            "--id",
            WORK_ITEM_ID,
            "--json",
            "--authorization-request",
            input.path().to_str().unwrap(),
        ]);
        assert_success(&output, "CLI action catalog intent");
        let cli: Value = serde_json::from_slice(&output.stdout).unwrap();
        let mcp = mcp_call(
            root.path(),
            &candidate_runtime(),
            "work_item_status",
            json!({"workItemId":WORK_ITEM_ID,"authorizationRequest":question}),
        );
        let assessment = &cli["authorizationAssessment"];
        assert_eq!(assessment["authorized"], authorized, "{assessment}");
        assert!(assessment["actionAdmitted"].is_null(), "{assessment}");
        if action == cockpit_protocol::RECORD_SELECTED_LINEAGE_ACTION
            || authorized
            || mcp["result"]["isError"] == false
        {
            assert_eq!(mcp["result"]["isError"], false, "{mcp}");
            assert_eq!(
                assessment,
                &mcp["result"]["structuredContent"]["authorizationAssessment"],
            );
        }
        assert_eq!(
            assessment["nextAction"], next,
            "CLI: {assessment}; MCP: {mcp}"
        );
    }
    assert_eq!(retained_document(root.path(), "contract"), before_contract);
    assert_eq!(retained_document(root.path(), "summary"), before_summary);
    let all = mcp_call(
        root.path(),
        &candidate_runtime(),
        "work_item_status",
        json!({"all":true,"authorizationRequest":query}),
    );
    assert_eq!(
        all["result"]["isError"], true,
        "a single task grant cannot authorize all WIs: {all}"
    );
    let missing = run_cli(&[
        "preflight",
        "--repo",
        repository_path,
        "--contract",
        contract_path.to_str().unwrap(),
    ]);
    assert!(
        !missing.status.success(),
        "legacy call must not infer the configured agent"
    );
    let context_file = tempfile::NamedTempFile::new().unwrap();
    fs::write(context_file.path(), serde_json::to_vec(&caller).unwrap()).unwrap();
    assert_success(
        &run_cli(&[
            "--task-caller",
            context_file.path().to_str().unwrap(),
            "preflight",
            "--repo",
            repository_path,
            "--contract",
            contract_path.to_str().unwrap(),
        ]),
        "explicit CLI caller",
    );
    let mcp_preflight = mcp_call(
        root.path(),
        &candidate_runtime(),
        "preflight",
        json!({"contract":format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json"),"taskCaller":caller}),
    );
    assert_eq!(mcp_preflight["result"]["isError"], false, "{mcp_preflight}");
    let grant = cli["authorizationAssessment"]["authority"]["grantId"].clone();
    let narrowed = mcp_call(
        root.path(),
        &candidate_runtime(),
        "work_item_controls",
        json!({"workItemId":WORK_ITEM_ID,"input":{"taskAuthorizationTermination":{
        "schemaVersion":1,"grantId":grant,"decision":"withdrawn","caller":caller,"reason":"Explicit synthetic agent withdraws the exact local grant."
    }},"taskCaller":caller}),
    );
    assert_eq!(narrowed["result"]["isError"], false, "{narrowed}");
    let after = run_cli(&[
        "--task-caller",
        context_file.path().to_str().unwrap(),
        "preflight",
        "--repo",
        repository_path,
        "--contract",
        contract_path.to_str().unwrap(),
    ]);
    assert!(!after.status.success());
    assert!(String::from_utf8_lossy(&after.stderr).contains("withdrawn"));
    let rejected = mcp_call(
        root.path(),
        &candidate_runtime(),
        "preflight",
        json!({"contract":format!(".ai/work-items/active/{WORK_ITEM_ID}.contract.json"),"taskCaller":caller}),
    );
    assert_eq!(rejected["result"]["isError"], true, "{rejected}");
}
