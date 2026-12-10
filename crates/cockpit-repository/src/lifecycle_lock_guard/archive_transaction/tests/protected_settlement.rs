use super::withdrawn_status::{adapter_runtime, namespace_bytes};
use super::*;

#[path = "../../../../../../tests/support/native_recovery_output.rs"]
mod native_recovery_output;
use native_recovery_output::{MissingPublicRecoveryBinding, recover_from_visible_binding};

#[test]
fn cutoff_after_active_removal_requires_an_exact_protected_archive_settlement() {
    let (fixture, _) = protected_archive_fixture();
    let root = fixture.path();
    child(root, "clear-pending", "protected-archive");
    let pending = root.join(format!(
        ".ai/locks/.cockpit-transactions/.{WI}.archive-publication.json"
    ));
    let archive = root.join(format!(".ai/work-items/archive/{WI}.archive.json"));
    assert!(pending.is_file());
    assert!(archive.is_file());
    assert!(
        !root
            .join(format!(".ai/work-items/active/{WI}.contract.json"))
            .exists()
    );
    let status = crate::work_item_status_snapshot_with_runtime(root, WI, &runtime()).unwrap();
    assert_eq!(status.task_authorization.unwrap().state, "delivery_only");
    let before = namespace_bytes(root);
    let error =
        crate::archive_work_item_with_caller(root, WI, &runtime(), Some(&protected_caller()))
            .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("task_authorization_delivery_only"),
        "{error}"
    );
    assert_eq!(namespace_bytes(root), before);
    assert_eq!(
        crate::reconcile_active_artifacts(root, WI).unwrap().state,
        "already_clean"
    );
    assert!(pending.is_file());
    let caller = protected_caller();
    let runtime = runtime();
    let ordinary = |expected: Option<&Digest>,
                    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>| {
        crate::settle_protected_archive_journal(root, WI, expected, &runtime, caller)
    };
    let plan = ordinary(None, Some(&caller)).unwrap();
    assert_eq!(plan["state"], "pending_settlement");
    assert_eq!(
        plan["archiveManifestDigest"],
        Digest::sha256_bytes(&fs::read(&archive).unwrap()).to_string()
    );
    let binding = plan["settlementBindingDigest"]
        .as_str()
        .unwrap()
        .parse::<Digest>()
        .unwrap();
    assert_eq!(namespace_bytes(root), before);
    let mut foreign = caller.clone();
    foreign.actor = "agent:unknown-fixture".into();
    for refusal in [
        ordinary(None, Some(&foreign)).unwrap_err(),
        ordinary(Some(&binding), None).unwrap_err(),
        ordinary(
            Some(&Digest::sha256_bytes(b"wrong journal binding")),
            Some(&caller),
        )
        .unwrap_err(),
    ] {
        assert!(
            refusal
                .to_string()
                .contains("task_authorization_caller_mismatch")
                || refusal
                    .to_string()
                    .contains("archive_settlement_caller_required")
                || refusal
                    .to_string()
                    .contains("archive_settlement_plan_binding_mismatch"),
            "{refusal}"
        );
        assert_eq!(namespace_bytes(root), before);
    }

    let archived = fs::read(&archive).unwrap();
    let original_plan = fs::read(&pending).unwrap();
    let mut legacy_manifest = read_json(&archive).unwrap();
    legacy_manifest
        .as_object_mut()
        .unwrap()
        .remove(ARCHIVE_PUBLICATION_AUTHORITY_FIELD);
    let legacy_bytes = serde_json::to_vec_pretty(&legacy_manifest).unwrap();
    let mut legacy_plan = read_json(&pending).unwrap();
    legacy_plan["manifest"] = Digest::sha256_bytes(&legacy_bytes).to_string().into();
    fs::write(&archive, &legacy_bytes).unwrap();
    fs::write(&pending, serde_json::to_vec_pretty(&legacy_plan).unwrap()).unwrap();
    let legacy_before = namespace_bytes(root);
    let legacy = ordinary(None, Some(&caller)).unwrap_err().to_string();
    assert!(
        legacy.contains("archive_settlement_original_authority_unavailable"),
        "{legacy}"
    );
    assert_eq!(namespace_bytes(root), legacy_before);
    fs::write(&archive, &archived).unwrap();
    fs::write(&pending, &original_plan).unwrap();
    assert_eq!(namespace_bytes(root), before);

    let retained = root.join(format!(".ai/work-items/active/{WI}.summary.json"));
    fs::write(&retained, b"unresolved retained original").unwrap();
    let retained_bytes = namespace_bytes(root);
    let result = ordinary(Some(&binding), Some(&caller))
        .unwrap_err()
        .to_string();
    assert!(
        result.contains("archive_settlement_active_originals_remain"),
        "{result}"
    );
    assert_eq!(namespace_bytes(root), retained_bytes);
    fs::remove_file(retained).unwrap();
    let settled = ordinary(Some(&binding), Some(&caller)).unwrap();
    assert_eq!(settled["state"], "settled");
    assert_eq!(settled["archiveRepublished"], false);
    assert_eq!(settled["outcomeDeliveryAttempted"], false);
    let mut expected_files = before;
    expected_files.remove(&pending).unwrap();
    assert_eq!(namespace_bytes(root), expected_files);
    let replay = ordinary(Some(&binding), Some(&caller))
        .unwrap_err()
        .to_string();
    assert!(
        replay.contains("archive_settlement_pending_journal_unavailable"),
        "{replay}"
    );
    let terminal = crate::work_item_status_snapshot_with_runtime(root, WI, &runtime).unwrap();
    assert_eq!(
        terminal.source_digests["archiveManifest"],
        Digest::sha256_bytes(&archived)
    );
    assert_eq!(namespace_bytes(root), expected_files);
    if let Some(binary) = std::env::var_os("COCKPIT_TEST_PROTECTED_ARCHIVE_SETTLEMENT_BINARY") {
        exercise_settlement_adapters(Path::new(&binary));
    }
}

#[test]
fn withdrawn_protected_archive_cannot_settle_its_private_journal() {
    let (fixture, grant) = protected_archive_fixture();
    let root = fixture.path();
    child(root, "clear-pending", "protected-archive");
    let runtime = runtime();
    let caller = protected_caller();
    let planned =
        crate::settle_protected_archive_journal(root, WI, None, &runtime, Some(&caller)).unwrap();
    let binding = planned["settlementBindingDigest"]
        .as_str()
        .unwrap()
        .parse::<Digest>()
        .unwrap();
    crate::record_work_item_governance_controls_with_runtime(
        root,
        WI,
        &serde_json::json!({"taskAuthorizationTermination": {
            "schemaVersion":1,
            "grantId":grant,
            "decision":"withdrawn",
            "caller":caller,
            "reason":"Withdraw exact archived fixture authority before settlement."
        }}),
        &runtime,
    )
    .unwrap();
    let before = namespace_bytes(root);
    let error =
        crate::settle_protected_archive_journal(root, WI, Some(&binding), &runtime, Some(&caller))
            .unwrap_err()
            .to_string();
    assert!(error.contains("task_authorization_withdrawn"), "{error}");
    assert_eq!(namespace_bytes(root), before);
}

#[test]
#[ignore = "requires COCKPIT_TEST_PROTECTED_ARCHIVE_SETTLEMENT_BINARY from the same candidate"]
fn native_protected_archive_settlement_recovers_only_from_its_visible_plan() {
    let binary = std::env::var_os("COCKPIT_TEST_PROTECTED_ARCHIVE_SETTLEMENT_BINARY")
        .expect("native settlement regression requires the exact candidate CLI/MCP executable");
    exercise_settlement_adapters(Path::new(&binary));
}

fn exercise_settlement_adapters(binary: &Path) {
    use std::{io::Write, process::Stdio};

    let runtime = adapter_runtime(binary);
    let caller = protected_caller();
    let caller_fixture = tempfile::tempdir().unwrap();
    let caller_path = caller_fixture.path().join("caller.json");
    fs::write(&caller_path, serde_json::to_vec(&caller).unwrap()).unwrap();
    for via_mcp in [false, true] {
        let (archive_fixture, _) = protected_archive_fixture_with_runtime(runtime.clone());
        let root = archive_fixture.path();
        child_with_runtime(root, "clear-pending", "protected-archive", Some(&runtime));
        let pending = root.join(format!(
            ".ai/locks/.cockpit-transactions/.{WI}.archive-publication.json"
        ));
        let before = namespace_bytes(root);
        let cli = |args: &[&str]| {
            Command::new(binary)
                .args(["work-item", "settle-archive", "--id", WI, "--repo"])
                .arg(root)
                .arg("--task-caller")
                .arg(&caller_path)
                .args(args)
                .output()
                .unwrap()
        };
        let mcp = |mut arguments: serde_json::Value| {
            arguments["workItemId"] = WI.into();
            arguments["taskCaller"] = serde_json::to_value(&caller).unwrap();
            let mut child = Command::new(binary)
                .args(["mcp", "--repo"])
                .arg(root)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            let request = serde_json::json!({
                "jsonrpc":"2.0","id":1,"method":"tools/call",
                "params":{"name":"work_item_settle_archive","arguments":arguments}
            });
            writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
            let output = child.wait_with_output().unwrap();
            assert!(output.status.success(), "{output:?}");
            let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
            response["result"].clone()
        };
        let cli_plan = cli(&[]);
        assert!(cli_plan.status.success(), "{cli_plan:?}");
        let plan: serde_json::Value = serde_json::from_slice(&cli_plan.stdout).unwrap();
        let mcp_plan = mcp(serde_json::json!({}));
        assert_ne!(mcp_plan["isError"], true, "{mcp_plan}");
        assert_eq!(mcp_plan["structuredContent"], plan);
        assert_eq!(plan["state"], "pending_settlement");
        let selected = if via_mcp {
            &mcp_plan["structuredContent"]
        } else {
            &plan
        };
        let mut masked = selected.clone();
        assert!(
            masked
                .as_object_mut()
                .unwrap()
                .remove("settlementBindingDigest")
                .is_some()
        );
        let refused = recover_from_visible_binding(
            "settlementBindingDigest",
            masked
                .get("settlementBindingDigest")
                .and_then(serde_json::Value::as_str),
            |_| panic!("a masked native plan must not dispatch archive settlement"),
        );
        assert_eq!(
            refused,
            Err(MissingPublicRecoveryBinding("settlementBindingDigest"))
        );
        assert!(!cli(&["--apply"]).status.success());
        assert_eq!(mcp(serde_json::json!({"action":"apply"}))["isError"], true);
        let wrong = Digest::sha256_bytes(b"wrong binding");
        let wrong_apply =
            mcp(serde_json::json!({"action":"apply","settlementBindingDigest":wrong}));
        assert_eq!(wrong_apply["isError"], true, "{wrong_apply}");
        assert_eq!(namespace_bytes(root), before);
        let visible = if std::env::var_os("COCKPIT_TEST_MASK_VISIBLE_ARCHIVE_SETTLEMENT").is_some()
        {
            &masked
        } else {
            selected
        };
        let (exact, settled) = recover_from_visible_binding(
            "settlementBindingDigest",
            visible
                .get("settlementBindingDigest")
                .and_then(serde_json::Value::as_str),
            |exact| {
                let settled: serde_json::Value = if via_mcp {
                    let result =
                        mcp(serde_json::json!({"action":"apply","settlementBindingDigest":exact}));
                    assert_ne!(result["isError"], true, "{result}");
                    result["structuredContent"].clone()
                } else {
                    let result = cli(&["--apply", "--settlement-binding-digest", exact.as_str()]);
                    assert!(result.status.success(), "{result:?}");
                    serde_json::from_slice(&result.stdout).unwrap()
                };
                (exact.clone(), settled)
            },
        )
        .expect("cannot settle: required settlementBindingDigest absent from the visible plan");
        let action = serde_json::json!({"action":"apply","settlementBindingDigest":exact});
        assert_eq!(settled["state"], "settled");
        assert_eq!(settled["archiveRepublished"], false);
        assert_eq!(settled["outcomeDeliveryAttempted"], false);
        assert!(settled.get("outcomeDelivery").is_none());
        let mut after = before;
        after.remove(&pending).unwrap();
        assert_eq!(namespace_bytes(root), after);
        assert_eq!(mcp(action)["isError"], true);
        assert!(
            !cli(&["--apply", "--settlement-binding-digest", exact.as_str()])
                .status
                .success()
        );
        assert_eq!(namespace_bytes(root), after);
    }
}
