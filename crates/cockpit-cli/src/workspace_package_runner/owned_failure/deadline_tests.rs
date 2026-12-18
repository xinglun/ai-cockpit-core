use super::*;
use crate::workspace_package_runner::target_plan::TargetPlan;
use serde_json::{Value, json};

fn target(name: &str) -> TestGroup {
    TestGroup {
        id: format!("cockpit-cli/test/{name}"),
        package: "cockpit-cli".into(),
        kind: "test".into(),
        name: name.into(),
        args: vec!["--test".into(), name.into()],
    }
}

fn target_report(group: &TestGroup, state: &str, reason: &str, code: Option<i32>) -> Value {
    json!({
        "id": group.id, "package": group.package, "kind": group.kind, "name": group.name,
        "args": group.args, "state": state, "timedOut": false, "failureReason": reason,
        "processExitCode": code, "terminationSignal": null, "diagnostic": "PRIVATE: do not emit"
    })
}

fn expected_and_report() -> (TargetPlan, Value) {
    let groups = [
        "verification_dispatch_contract",
        "cancelled",
        "unstarted",
        "no_signal",
    ]
    .map(target)
    .into();
    let expected = TargetPlan {
        packages: vec!["cockpit-cli".into()],
        groups,
        metadata_digest: "sha256:expected_metadata".into(),
        inventory: Vec::new(),
        complete: true,
    };
    let groups = &expected.groups;
    let mut completed = target_report(&groups[0], "failed", "command_failed", Some(101));
    completed["failedObservation"] = json!({
        "cargoFinishedMs": 1420,
        "libtestFinishedMs": 2270,
        "reportedFailedCase": "real_dispatcher_executes_one_fixed_case_and_keeps_its_receipt_diagnostic",
        "dispatchFixturePhase": "positive_receipt"
    });
    let mut deadline = target_report(&groups[1], "failed", "timeout", None);
    deadline["timedOut"] = json!(true);
    let unstarted = target_report(&groups[2], "blocked", "command_failed", Some(101));
    let mut signaled = target_report(&groups[3], "failed", "command_signaled", None);
    signaled["terminationSignal"] = json!(15);
    let report = json!({
        "schemaVersion": 1,
        "state": "failed",
        "complete": false,
        "planned": expected.packages,
        "metadataDigest": expected.metadata_digest,
        "groupMetadataDigest": expected.metadata_digest,
        "targetInventory": expected.inventory,
        "verificationReceiptState": "not_provided",
        "executedByHostedRuntime": [],
        "processesSpawned": 3,
        "groups": [completed, deadline, unstarted, signaled],
        "timing": {"groups": [
            {"id": groups[0].id, "elapsedMs": 3670},
            {"id": groups[1].id, "elapsedMs": 2700},
            {"id": groups[3].id, "elapsedMs": 2770},
        ]},
    });
    (expected, report)
}

pub(super) fn completed_case_and_aggregate_deadline_are_both_retained() {
    let (plan, report) = expected_and_report();
    let mut emitted = None;
    let error = finish_workspace_failures(&report, &plan, true, |batch| {
        assert!(!batch.truncated);
        assert_eq!(batch.groups.len(), 1);
        emitted = Some(serde_json::to_value(&batch.groups[0])?);
        Ok(())
    })
    .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<OwnedWorkspaceFailure>(),
        Some(OwnedWorkspaceFailure::Deadline)
    ));
    let value = emitted.expect("bounded exact typed failure");
    assert_eq!(value["id"], plan.groups[0].id);
    assert_eq!(
        value["test_observation"]["dispatchFixturePhase"],
        "positive_receipt"
    );
    assert_eq!(value["exit_code"], 101);
    assert!(!value.to_string().contains("PRIVATE"));
    let error = finish_workspace_failures(&report, &plan, true, |_| anyhow::bail!("sink blocked"))
        .unwrap_err();
    assert!(matches!(
        error.downcast_ref::<OwnedWorkspaceFailure>(),
        Some(OwnedWorkspaceFailure::Deadline)
    ));
}

pub(super) fn no_incomplete_cancelled_or_unbound_row_can_be_a_completed_failure() {
    let (plan, report) = expected_and_report();
    let completed = report["groups"][0].clone();
    let mut absent = report.clone();
    absent["groups"][0]["state"] = json!("not_run");
    let mut wrong_id = report.clone();
    wrong_id["groups"][0]["id"] = json!("cockpit-cli/test/unbound");
    let mut wrong_scope = report.clone();
    wrong_scope["groups"][0]["args"] = json!(["--workspace"]);
    let mut lost = report.clone();
    lost["timing"]["groups"][0]["id"] = json!("cockpit-cli/test/duplicate_or_unknown");
    let mut cancellation = report.clone();
    cancellation["groups"][0]["timedOut"] = json!(true);
    let mut no_spawn = report.clone();
    no_spawn["processesSpawned"] = json!(2);
    no_spawn["timing"]["groups"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    let mut foreign_metadata = report;
    foreign_metadata["metadataDigest"] = json!("foreign");
    let mut signal = cancellation.clone();
    signal["groups"][0] = completed;
    signal["groups"][0]["terminationSignal"] = json!(15);
    for report in [
        absent,
        wrong_id,
        wrong_scope,
        lost,
        cancellation,
        no_spawn,
        foreign_metadata,
        signal,
    ] {
        let error = finish_workspace_failures(&report, &plan, true, |_| {
            panic!("the deadline-only sink received an unproved completed failure")
        })
        .unwrap_err();
        assert!(matches!(
            error.downcast_ref::<OwnedWorkspaceFailure>(),
            Some(OwnedWorkspaceFailure::Deadline)
        ));
    }
}
