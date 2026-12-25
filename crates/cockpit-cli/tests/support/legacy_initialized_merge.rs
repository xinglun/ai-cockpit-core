#[cfg(target_os = "linux")]
use super::fs;
use super::{Fixture, checked, json, read_json, run};
use std::process::Command;

#[test]
fn legacy_initialized_merge_reruns_promotion_and_regenerates_bound_receipt() {
    let mut fixture = Fixture::new();
    checked(
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["attach", "--repo"])
            .arg(&fixture.repository),
    );
    assert!(fixture.repository.join(".ai/project.json").is_file());
    #[cfg(not(target_os = "linux"))]
    checked(
        Command::new("git")
            .current_dir(&fixture.repository)
            .args(["add", "--", ".ai"]),
    );

    let child = fixture.gate_process();
    let count = fixture.path("promotion-count");
    let ready = fixture.path("acceptance-ready");
    let report_directory = fixture.repository.join("target/initialized-merge");
    let receipt =
        report_directory.join("repository-gate-receipts/docs_closed_work_item_promotion.json");
    let producer = [child.to_str().unwrap(), "count", count.to_str().unwrap()];
    let consumer = super::native_fixture::compile_with_json(
        fixture.directory.path(),
        "promotion-consumer",
        include_str!("promotion_receipt_fixture.rs"),
    );
    let consumer = [
        consumer.to_str().unwrap(),
        receipt.to_str().unwrap(),
        ready.to_str().unwrap(),
    ];
    let manifest = fixture.repository_manifest(
        "repository_gate_manifest.json",
        json!([
            {"category": "docs", "command": consumer, "dependsOn": ["docs_closed_work_item_promotion"],
             "id": "docs_acceptance", "minimumProfile": "light"},
            {"category": "docs", "command": producer,
             "id": "docs_closed_work_item_promotion", "minimumProfile": "light"}
        ]),
    );
    fixture.register_ordinary_pr_manifest(&manifest);
    let route = fixture.plan_stage(&manifest, "initialized-merge-route.json", "merge", None);
    #[cfg(not(target_os = "linux"))]
    {
        let report_path = report_directory.join("initialized-merge-local.json");
        let output = run(&mut fixture.local_merge_runner(&manifest, &route, &report_path));
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let report = read_json(&report_path);
        assert_eq!(report["state"], "failed");
        assert_eq!(report["launchedGateIds"], json!([]));
        assert_eq!(report["reusedGateIds"], json!([]));
        assert_eq!(
            report["failureRoots"][0]["detail"],
            "local merge requires an unattached source checkout"
        );
        assert!(!receipt.exists());
        assert!(!count.exists());
        assert!(!ready.exists());
    }

    #[cfg(target_os = "linux")]
    let planned = read_json(&route);
    #[cfg(target_os = "linux")]
    for (sequence, exit, state, suffix) in
        [("1", 1, "failed", "first"), ("2", 0, "passed", "retry")]
    {
        let report_path = report_directory.join(format!("initialized-merge-{suffix}.json"));
        let output = run(&mut fixture.hosted_runner(&manifest, &route, &report_path));
        assert_eq!(output.status.code(), Some(exit), "{output:?}");
        let report = read_json(&report_path);
        assert_eq!(report["state"], state, "{report}");
        assert_eq!(report["reusedGateIds"], json!([]), "{report}");
        assert_eq!(
            report["launchedGateIds"],
            json!(["docs_closed_work_item_promotion", "docs_acceptance"]),
            "{report}"
        );
        assert_eq!(report["gates"][0]["state"], "passed");
        assert_eq!(report["gates"][1]["state"], state);
        assert_eq!(report["route"]["receiptDigest"], planned["receiptDigest"]);
        let generated = read_json(&receipt);
        assert_eq!(generated["kind"], "repository_gate_receipt");
        assert_eq!(generated["gateId"], "docs_closed_work_item_promotion");
        assert_eq!(generated["state"], "passed");
        assert_eq!(generated["exitCode"], 0);
        assert_eq!(generated["command"], json!(producer));
        assert_eq!(generated["route"], report["route"]);
        assert_eq!(fs::read_to_string(&count).unwrap(), sequence);
        if exit == 1 {
            fs::remove_file(&receipt).expect("remove the prior fixture receipt");
            fs::write(&ready, b"ready\n").expect("enable acceptance on rerun");
        }
    }
}
