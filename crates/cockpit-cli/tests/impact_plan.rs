use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("launch git");
    assert!(output.status.success(), "git failed: {output:?}");
    String::from_utf8(output.stdout).expect("git output")
}

#[test]
fn impact_plan_cli_binds_changes_and_final_candidate() {
    let directory = tempfile::tempdir().expect("repository");
    let root = directory.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Impact Test"]);
    git(root, &["config", "user.email", "impact@example.invalid"]);
    fs::write(root.join(".gitignore"), "target/\n").expect("gitignore");
    fs::write(
        root.join("manifest.json"),
        r#"{
          "gates": [
            {"category":"ci","command":["true","cli"],"dependsOn":["ci_policy"],"id":"ci_cli","minimumProfile":"light","impactInputs":["src/**"]},
            {"category":"docs","command":["true","docs"],"dependsOn":["ci_policy"],"id":"ci_docs","minimumProfile":"light","impactInputs":["docs/**"]},
            {"category":"ci","command":["true","policy"],"id":"ci_policy","minimumProfile":"light","impactAlways":true}
          ],
          "pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},
          "profileOrder":["light","standard","strict"],
          "releaseOwnedPatterns":["release/**"],
          "schemaVersion":2,
          "stageFloors":{"task":"light","pre_ci":"light","pull_request":"light","merge":"strict","release":"strict"},
          "unknownProfile":"strict"
        }"#,
    )
    .expect("manifest");
    fs::create_dir(root.join("src")).expect("src");
    fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("source");
    fs::write(root.join("fixture-mutation.txt"), "changed during gate\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    let base = git(root, &["rev-parse", "HEAD"]);
    fs::write(root.join("src/main.rs"), "fn main() { println!(\"x\"); }\n").expect("source");
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "change"]);
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let route = root.join("target/route.json");
    let impact = root.join("target/impact.json");
    let route_output = Command::new(binary)
        .args([
            "gate-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--base",
            base.trim(),
            "--stage",
            "task",
            "--receipt",
            route.to_str().unwrap(),
        ])
        .output()
        .expect("plan route");
    assert!(route_output.status.success(), "{route_output:?}");
    let planned = Command::new(binary)
        .args([
            "impact-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--receipt",
            impact.to_str().unwrap(),
        ])
        .output()
        .expect("plan impact");
    assert!(planned.status.success(), "{planned:?}");
    let receipt: Value = serde_json::from_slice(&fs::read(&impact).expect("impact receipt"))
        .expect("JSON impact receipt");
    assert_eq!(receipt["mode"], "incremental");
    assert_eq!(
        receipt["selectedGateIds"],
        serde_json::json!(["ci_cli", "ci_policy"])
    );
    let validated = Command::new(binary)
        .args([
            "impact-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--receipt",
            impact.to_str().unwrap(),
            "--validate-receipt",
        ])
        .output()
        .expect("validate impact");
    assert!(validated.status.success(), "{validated:?}");

    let report = root.join("target/partial-report.json");
    let executed = Command::new(binary)
        .arg("local-gates")
        .args([
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--impact-receipt",
            impact.to_str().unwrap(),
            "--timeout-seconds",
            "30",
            "--report",
            report.to_str().unwrap(),
        ])
        .output()
        .expect("run selected gates");
    assert!(executed.status.success(), "{executed:?}");
    let result: Value =
        serde_json::from_slice(&fs::read(&report).expect("partial report")).expect("partial JSON");
    assert_eq!(result["state"], "partial");
    assert_eq!(
        result["launchedGateIds"],
        serde_json::json!(["ci_policy", "ci_cli"])
    );

    let development_result = root.join("target/development-result.json");
    let development_execution = Command::new(binary)
        .args(["__development-impact", "--gate-timeout-seconds", "30"])
        .args([
            "--repo",
            root.to_str().unwrap(),
            "--base",
            base.trim(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--binary",
            binary,
            "--output-dir",
            root.join("target/development-run").to_str().unwrap(),
            "--result",
            development_result.to_str().unwrap(),
        ])
        .output()
        .expect("run automatic development impact");
    assert!(
        development_execution.status.success(),
        "{development_execution:?}"
    );
    let development: Value =
        serde_json::from_slice(&fs::read(&development_result).expect("development result"))
            .expect("development result JSON");
    assert_eq!(development["coverage"], "development_partial");
    assert_eq!(development["complete"], false);
    assert_eq!(development["impactMode"], "incremental");
    assert_eq!(development["baseRevision"], base.trim());
    assert_eq!(development["gateReportState"], "partial");
    assert!(
        development["routeReceiptDigest"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );
    assert!(
        development["impactReceiptDigest"]
            .as_str()
            .unwrap()
            .starts_with("sha256:")
    );

    let false_final_report = root.join("target/false-final-report.json");
    let false_final = Command::new(binary)
        .arg("local-gates")
        .args([
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--impact-receipt",
            impact.to_str().unwrap(),
            "--timeout-seconds",
            "30",
            "--report",
            false_final_report.to_str().unwrap(),
            "--final-candidate",
        ])
        .output()
        .expect("reject partial as final");
    assert!(!false_final.status.success(), "partial cannot become final");
    let false_final_value: Value =
        serde_json::from_slice(&fs::read(&false_final_report).expect("false final report"))
            .expect("false final JSON");
    assert_eq!(false_final_value["state"], "failed");
    assert_eq!(false_final_value["launchedGateIds"], serde_json::json!([]));

    let original_impact = fs::read(&impact).expect("original impact receipt");
    let mut tampered: Value = serde_json::from_slice(&original_impact).expect("impact JSON");
    tampered["selectedGateIds"] = serde_json::json!(["ci_docs"]);
    fs::write(
        &impact,
        serde_json::to_vec(&tampered).expect("tampered JSON"),
    )
    .expect("write tampered receipt");
    let rejected_report = root.join("target/tampered-report.json");
    let rejected = Command::new(binary)
        .arg("local-gates")
        .args([
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--impact-receipt",
            impact.to_str().unwrap(),
            "--timeout-seconds",
            "30",
            "--report",
            rejected_report.to_str().unwrap(),
        ])
        .output()
        .expect("reject tampered gates");
    assert!(!rejected.status.success(), "tampered selection must fail");
    let rejected_value: Value =
        serde_json::from_slice(&fs::read(&rejected_report).expect("rejection report"))
            .expect("rejection JSON");
    assert_eq!(rejected_value["state"], "failed");
    assert_eq!(rejected_value["launchedGateIds"], serde_json::json!([]));
    fs::write(&impact, original_impact).expect("restore impact receipt");

    fs::write(root.join("src/main.rs"), "dirty\n").expect("dirty source");
    let stale = Command::new(binary)
        .args([
            "impact-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--receipt",
            impact.to_str().unwrap(),
            "--validate-receipt",
        ])
        .output()
        .expect("validate dirty impact");
    assert!(
        !stale.status.success(),
        "dirty worktree must invalidate partial receipt"
    );

    let dirty_receipt = root.join("target/dirty-impact.json");
    let dirty_plan = Command::new(binary)
        .args([
            "impact-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--receipt",
            dirty_receipt.to_str().unwrap(),
        ])
        .output()
        .expect("plan dirty impact");
    assert!(dirty_plan.status.success(), "{dirty_plan:?}");
    let dirty: Value = serde_json::from_slice(&fs::read(&dirty_receipt).expect("dirty receipt"))
        .expect("dirty JSON");
    assert_eq!(dirty["mode"], "full");

    let dirty_final = Command::new(binary)
        .args([
            "impact-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--receipt",
            root.join("target/dirty-final.json").to_str().unwrap(),
            "--final-candidate",
        ])
        .output()
        .expect("plan dirty final candidate");
    assert!(
        !dirty_final.status.success(),
        "dirty candidate must not be final"
    );

    git(root, &["checkout", "--", "src/main.rs"]);
    let final_receipt = root.join("target/final-impact.json");
    let final_plan = Command::new(binary)
        .args([
            "impact-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--receipt",
            final_receipt.to_str().unwrap(),
            "--final-candidate",
        ])
        .output()
        .expect("plan final impact");
    assert!(final_plan.status.success(), "{final_plan:?}");
    let final_value: Value =
        serde_json::from_slice(&fs::read(&final_receipt).expect("final receipt"))
            .expect("final JSON");
    assert_eq!(final_value["mode"], "full");
    assert_eq!(final_value["selectedGateIds"].as_array().unwrap().len(), 3);

    let final_report = root.join("target/final-report.json");
    let final_execution = Command::new(binary)
        .arg("local-gates")
        .args([
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--impact-receipt",
            final_receipt.to_str().unwrap(),
            "--timeout-seconds",
            "30",
            "--report",
            final_report.to_str().unwrap(),
            "--final-candidate",
        ])
        .output()
        .expect("run final gates");
    assert!(final_execution.status.success(), "{final_execution:?}");
    let final_result: Value =
        serde_json::from_slice(&fs::read(&final_report).expect("final report"))
            .expect("final report JSON");
    assert_eq!(final_result["state"], "passed");
    assert_eq!(final_result["launchedGateIds"].as_array().unwrap().len(), 3);
    assert_eq!(
        final_result["executionOrder"],
        final_value["executionOrder"]
    );
    assert_eq!(
        final_result["launchedGateIds"],
        final_value["executionOrder"]
    );
    assert_eq!(
        final_result["route"]["impactReceiptDigest"],
        final_value["receiptDigest"]
    );
    let gate_receipt: Value = serde_json::from_slice(
        &fs::read(root.join("target/repository-gate-receipts/ci_cli.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(gate_receipt["route"], final_result["route"]);
    assert!(gate_receipt.get("impactHandoff").is_none());
    assert_eq!(
        final_result["impactHandoff"]["omittedGates"],
        serde_json::json!([])
    );
    assert_eq!(
        final_result["impactHandoff"]["impactSelectionReason"],
        final_value["reason"]
    );
    assert_eq!(gate_receipt["command"], serde_json::json!(["true", "cli"]));
    assert_eq!(gate_receipt["state"], "passed");

    let high_route = root.join("target/high-route.json");
    let high_impact = root.join("target/high-impact.json");
    let high_route_output = Command::new(binary)
        .args([
            "gate-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--base",
            base.trim(),
            "--stage",
            "task",
            "--risk",
            "high",
            "--receipt",
            high_route.to_str().unwrap(),
        ])
        .output()
        .expect("plan high risk route");
    assert!(high_route_output.status.success(), "{high_route_output:?}");
    let high_impact_output = Command::new(binary)
        .args([
            "impact-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--route-receipt",
            high_route.to_str().unwrap(),
            "--receipt",
            high_impact.to_str().unwrap(),
        ])
        .output()
        .expect("plan high risk impact");
    assert!(
        high_impact_output.status.success(),
        "{high_impact_output:?}"
    );
    let high: Value =
        serde_json::from_slice(&fs::read(&high_impact).expect("high receipt")).expect("high JSON");
    assert_eq!(high["mode"], "full");

    fs::write(
        root.join("src/main.rs"),
        "fn main() { println!(\"later\"); }\n",
    )
    .expect("later change");
    git(root, &["add", "src/main.rs"]);
    git(root, &["commit", "-qm", "later"]);
    let outdated_head = Command::new(binary)
        .args([
            "impact-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            root.join("manifest.json").to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--receipt",
            impact.to_str().unwrap(),
            "--validate-receipt",
        ])
        .output()
        .expect("validate old head");
    assert!(
        !outdated_head.status.success(),
        "old head cannot validate a new checkout"
    );

    let manifest_path = root.join("manifest.json");
    let mut mutating_manifest: Value =
        serde_json::from_slice(&fs::read(&manifest_path).expect("manifest"))
            .expect("manifest JSON");
    mutating_manifest["gates"][0]["command"] =
        serde_json::json!(["cp", "fixture-mutation.txt", "src/main.rs"]);
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&mutating_manifest).expect("manifest JSON"),
    )
    .expect("mutating manifest");
    git(root, &["add", "manifest.json"]);
    git(root, &["commit", "-qm", "mutating gate"]);
    let mutating_route = root.join("target/mutating-route.json");
    let mutating_impact = root.join("target/mutating-impact.json");
    let mutating_report = root.join("target/mutating-report.json");
    let route_output = Command::new(binary)
        .args([
            "gate-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest_path.to_str().unwrap(),
            "--base",
            base.trim(),
            "--stage",
            "task",
            "--receipt",
            mutating_route.to_str().unwrap(),
        ])
        .output()
        .expect("plan mutating route");
    assert!(route_output.status.success(), "{route_output:?}");
    let impact_output = Command::new(binary)
        .args([
            "impact-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest_path.to_str().unwrap(),
            "--route-receipt",
            mutating_route.to_str().unwrap(),
            "--receipt",
            mutating_impact.to_str().unwrap(),
            "--final-candidate",
        ])
        .output()
        .expect("plan mutating impact");
    assert!(impact_output.status.success(), "{impact_output:?}");
    let mutating_execution = Command::new(binary)
        .arg("local-gates")
        .args([
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest_path.to_str().unwrap(),
            "--route-receipt",
            mutating_route.to_str().unwrap(),
            "--impact-receipt",
            mutating_impact.to_str().unwrap(),
            "--timeout-seconds",
            "30",
            "--report",
            mutating_report.to_str().unwrap(),
            "--final-candidate",
        ])
        .output()
        .expect("run mutating gates");
    let mutating_result: Value =
        serde_json::from_slice(&fs::read(&mutating_report).expect("mutating report"))
            .expect("mutating report JSON");
    assert!(
        !mutating_execution.status.success(),
        "{mutating_execution:?}"
    );
    assert_eq!(mutating_result["state"], "failed");
    assert_eq!(
        mutating_result["failureRoots"][0]["code"],
        "impact_snapshot_stale"
    );

    git(root, &["reset", "--hard", "HEAD"]);
    mutating_manifest["gates"][0]["command"] = serde_json::json!(["true", "cli"]);
    fs::write(
        &manifest_path,
        serde_json::to_vec_pretty(&mutating_manifest).expect("manifest JSON"),
    )
    .expect("restore manifest");
    fs::create_dir(root.join("assets")).expect("assets");
    fs::write(root.join("assets/new.bin"), b"unclassified").expect("unknown input");
    git(root, &["add", "manifest.json", "assets/new.bin"]);
    git(root, &["commit", "-qm", "unknown input"]);
    let unknown_output = root.join("target/unknown-development");
    let unknown_result_path = root.join("target/unknown-development-result.json");
    let unknown_run = Command::new(binary)
        .args(["__development-impact", "--gate-timeout-seconds", "30"])
        .args([
            "--repo",
            root.to_str().unwrap(),
            "--base",
            base.trim(),
            "--manifest",
            manifest_path.to_str().unwrap(),
            "--binary",
            binary,
            "--output-dir",
            unknown_output.to_str().unwrap(),
            "--result",
            unknown_result_path.to_str().unwrap(),
        ])
        .output()
        .expect("run unknown development impact");
    assert!(unknown_run.status.success(), "{unknown_run:?}");
    let unknown_result: Value =
        serde_json::from_slice(&fs::read(&unknown_result_path).expect("unknown result"))
            .expect("unknown JSON");
    assert_eq!(unknown_result["coverage"], "development_partial");
    assert_eq!(unknown_result["complete"], false);
    assert_eq!(unknown_result["impactMode"], "full");
    assert_eq!(
        unknown_result["selectedGateIds"].as_array().unwrap().len(),
        3
    );
    let current_head = git(root, &["rev-parse", "HEAD"]);
    git(root, &["branch", "diverged", base.trim()]);
    git(root, &["switch", "-q", "diverged"]);
    fs::write(root.join("diverged.txt"), "new base\n").expect("diverged base");
    git(root, &["add", "diverged.txt"]);
    git(root, &["commit", "-qm", "advance base separately"]);
    let diverged_base = git(root, &["rev-parse", "HEAD"]);
    git(root, &["switch", "-q", "--detach", current_head.trim()]);
    let stale_base_result_path = root.join("target/stale-base-result.json");
    let stale_base_run = Command::new(binary)
        .args(["__development-impact", "--gate-timeout-seconds", "30"])
        .args([
            "--repo",
            root.to_str().unwrap(),
            "--base",
            diverged_base.trim(),
            "--manifest",
            manifest_path.to_str().unwrap(),
            "--binary",
            binary,
            "--output-dir",
            root.join("target/stale-base-run").to_str().unwrap(),
            "--result",
            stale_base_result_path.to_str().unwrap(),
        ])
        .output()
        .expect("reject divergent base");
    assert!(!stale_base_run.status.success(), "{stale_base_run:?}");
    let stale_base_result: Value =
        serde_json::from_slice(&fs::read(&stale_base_result_path).expect("stale base result"))
            .expect("stale base JSON");
    assert_eq!(stale_base_result["complete"], false);
    assert_eq!(stale_base_result["passed"], false);
    assert!(
        stale_base_result["diagnostic"]
            .as_str()
            .unwrap()
            .contains("not an ancestor")
    );
}

#[test]
fn impact_receipt_binds_canonical_order_consumed_by_dispatcher() {
    let directory = tempfile::tempdir().expect("repository");
    let root = directory.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Impact Order Test"]);
    git(
        root,
        &["config", "user.email", "impact-order@example.invalid"],
    );
    fs::write(root.join(".gitignore"), "target/\n").expect("gitignore");
    fs::write(
        root.join("manifest.json"),
        r#"{
          "gates": [
            {"category":"ci","command":["true","alpha"],"dependsOn":["ci_zeta"],"id":"ci_alpha","minimumProfile":"light","impactInputs":["src/**"]},
            {"category":"ci","command":["true","always"],"id":"ci_always","minimumProfile":"light","impactAlways":true},
            {"category":"ci","command":["true","beta"],"id":"ci_beta","minimumProfile":"light","impactInputs":["src/**"]},
            {"category":"ci","command":["true","child"],"dependsOn":["ci_alpha"],"id":"ci_child","minimumProfile":"light","impactInputs":["src/**"]},
            {"category":"ci","command":["true","zeta"],"id":"ci_zeta","minimumProfile":"light","impactInputs":["other/**"]},
            {"category":"docs","command":["true","docs"],"id":"docs_check","minimumProfile":"light","impactInputs":["src/**"]},
            {"category":"docs","command":["true","unused"],"id":"docs_unused","minimumProfile":"light","impactInputs":["other/**"]},
            {"category":"workspace","command":["true","workspace"],"id":"workspace_tests","minimumProfile":"light","impactInputs":["src/**"]}
          ],
          "pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},
          "profileOrder":["light","standard","strict"],
          "releaseOwnedPatterns":["release/**"],
          "schemaVersion":2,
          "stageFloors":{"task":"light","pre_ci":"light","pull_request":"light","merge":"strict","release":"strict"},
          "unknownProfile":"strict"
        }"#,
    )
    .expect("manifest");
    fs::create_dir(root.join("src")).expect("src");
    fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("source");
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    let base = git(root, &["rev-parse", "HEAD"]);
    fs::write(root.join("src/main.rs"), "fn main() { let _ = 1; }\n").expect("source");
    git(root, &["add", "src/main.rs"]);
    git(root, &["commit", "-qm", "change"]);

    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let manifest = root.join("manifest.json");
    let route = root.join("target/route.json");
    let impact = root.join("target/impact.json");
    let route_plan = Command::new(binary)
        .args([
            "gate-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--base",
            base.trim(),
            "--stage",
            "task",
            "--receipt",
            route.to_str().unwrap(),
        ])
        .output()
        .expect("plan route");
    assert!(route_plan.status.success(), "{route_plan:?}");
    let impact_plan = Command::new(binary)
        .args([
            "impact-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--receipt",
            impact.to_str().unwrap(),
        ])
        .output()
        .expect("plan incremental impact");
    assert!(impact_plan.status.success(), "{impact_plan:?}");
    let incremental: Value =
        serde_json::from_slice(&fs::read(&impact).expect("impact receipt")).expect("impact JSON");
    assert_eq!(incremental["schemaVersion"], 2);
    assert_eq!(incremental["mode"], "incremental");
    assert_eq!(
        incremental["selectedGateIds"],
        serde_json::json!([
            "ci_alpha",
            "ci_always",
            "ci_beta",
            "ci_child",
            "ci_zeta",
            "docs_check",
            "workspace_tests"
        ])
    );
    let incremental_order = serde_json::json!([
        "docs_check",
        "ci_always",
        "ci_beta",
        "ci_zeta",
        "ci_alpha",
        "ci_child",
        "workspace_tests"
    ]);
    assert_eq!(incremental["executionOrder"], incremental_order);

    let validated = Command::new(binary)
        .arg("impact-plan")
        .arg("--repo")
        .arg(root)
        .arg("--manifest")
        .arg(&manifest)
        .arg("--route-receipt")
        .arg(&route)
        .arg("--receipt")
        .arg(&impact)
        .arg("--validate-receipt")
        .env("AI_COCKPIT_RETURN_VALIDATED_IMPACT_EXECUTION", "1")
        .output()
        .expect("validate ordered impact execution");
    assert!(validated.status.success(), "{validated:?}");
    let execution: Value = serde_json::from_slice(&validated.stdout).expect("execution JSON");
    assert_eq!(execution["validatedImpactReceipt"], incremental);
    assert_eq!(
        execution["impactReceiptFileDigest"],
        cockpit_core::Digest::sha256_bytes(&fs::read(&impact).unwrap()).to_string()
    );
    let gates = execution["executionGates"].as_array().unwrap();
    assert_eq!(
        serde_json::json!(gates.iter().map(|gate| &gate["id"]).collect::<Vec<_>>()),
        incremental_order
    );
    assert_eq!(gates[4]["command"], serde_json::json!(["true", "alpha"]));
    assert_eq!(gates[4]["dependsOn"], serde_json::json!(["ci_zeta"]));

    let incremental_report = root.join("target/incremental-report.json");
    let incremental_run = Command::new(binary)
        .arg("local-gates")
        .args([
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--impact-receipt",
            impact.to_str().unwrap(),
            "--timeout-seconds",
            "30",
            "--report",
            incremental_report.to_str().unwrap(),
        ])
        .output()
        .expect("dispatch incremental route");
    assert!(incremental_run.status.success(), "{incremental_run:?}");
    let incremental_result: Value =
        serde_json::from_slice(&fs::read(&incremental_report).expect("incremental report"))
            .expect("incremental report JSON");
    assert_eq!(incremental_result["state"], "partial");
    assert_eq!(
        incremental_result["gates"][4]["command"],
        gates[4]["command"]
    );
    assert_eq!(
        incremental_result["gates"][4]["dependsOn"],
        gates[4]["dependsOn"]
    );
    assert_eq!(incremental_result["executionOrder"], incremental_order);
    assert_eq!(incremental_result["launchedGateIds"], incremental_order);
    assert_eq!(
        incremental_result["route"]["impactReceiptDigest"],
        incremental["receiptDigest"]
    );
    assert_eq!(
        incremental_result["route"]["requiredGateIds"],
        incremental["selectedGateIds"]
    );
    assert!(
        incremental_result["gates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|gate| { gate["state"] == "passed" && gate["exitCode"] == 0 })
    );

    let development_output = root.join("target/development-dispatch");
    let development_result = root.join("target/development-result.json");
    let development_run = Command::new(binary)
        .arg("__development-impact")
        .args([
            "--repo",
            root.to_str().unwrap(),
            "--base",
            base.trim(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--binary",
            binary,
            "--output-dir",
            development_output.to_str().unwrap(),
            "--result",
            development_result.to_str().unwrap(),
            "--gate-timeout-seconds",
            "30",
        ])
        .output()
        .expect("dispatch development impact route");
    assert!(development_run.status.success(), "{development_run:?}");
    let development_value: Value =
        serde_json::from_slice(&fs::read(&development_result).expect("development result"))
            .expect("development result JSON");
    assert_eq!(development_value["passed"], true);
    assert_eq!(development_value["impactMode"], "incremental");
    assert_eq!(
        development_value["selectedGateIds"],
        incremental["selectedGateIds"]
    );
    let development_gate_report: Value = serde_json::from_slice(
        &fs::read(development_value["gateReport"].as_str().unwrap())
            .expect("development gate report"),
    )
    .expect("development gate report JSON");
    assert_eq!(development_gate_report["executionOrder"], incremental_order);
    assert_eq!(
        development_gate_report["launchedGateIds"],
        incremental_order
    );
    assert_eq!(
        development_gate_report["route"]["impactReceiptDigest"],
        development_value["impactReceiptDigest"]
    );

    let read_gate_receipt = |directory: &Path, gate: &str| -> Value {
        let file = directory
            .join("repository-gate-receipts")
            .join(format!("{gate}.json"));
        serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
    };
    let passed_receipt = read_gate_receipt(&development_output, "ci_zeta");
    assert_eq!(passed_receipt["route"], development_gate_report["route"]);
    assert!(passed_receipt.get("impactHandoff").is_none());
    assert_eq!(
        development_gate_report["impactHandoff"]["omittedGates"],
        serde_json::json!([{"gateId":"docs_unused","reason":"outside_confirmed_candidate_impact"}])
    );
    assert_eq!(
        development_gate_report["impactHandoff"]["impactSelectionReason"],
        incremental["reason"]
    );
    assert_eq!(
        passed_receipt["command"],
        serde_json::json!(["true", "zeta"])
    );
    assert_eq!(passed_receipt["state"], "passed");

    let original_impact = fs::read(&impact).expect("original impact receipt");
    let mut tampered: Value = serde_json::from_slice(&original_impact).expect("impact JSON");
    tampered["executionOrder"] = serde_json::json!([
        "ci_always",
        "docs_check",
        "ci_beta",
        "ci_zeta",
        "ci_alpha",
        "ci_child",
        "workspace_tests"
    ]);
    fs::write(
        &impact,
        serde_json::to_vec(&tampered).expect("tampered impact JSON"),
    )
    .expect("write tampered receipt");
    let tampered_report = root.join("target/tampered-order-report.json");
    let tampered_run = Command::new(binary)
        .arg("local-gates")
        .args([
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--impact-receipt",
            impact.to_str().unwrap(),
            "--timeout-seconds",
            "30",
            "--report",
            tampered_report.to_str().unwrap(),
        ])
        .output()
        .expect("reject tampered impact order");
    assert!(!tampered_run.status.success());
    let tampered_result: Value =
        serde_json::from_slice(&fs::read(&tampered_report).expect("tampered report"))
            .expect("tampered report JSON");
    assert_eq!(tampered_result["state"], "failed");
    assert_eq!(tampered_result["launchedGateIds"], serde_json::json!([]));
    fs::write(&impact, original_impact).expect("restore impact receipt");

    let full_impact = root.join("target/full-impact.json");
    let full_plan = Command::new(binary)
        .args([
            "impact-plan",
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--receipt",
            full_impact.to_str().unwrap(),
            "--final-candidate",
        ])
        .output()
        .expect("plan full impact");
    assert!(full_plan.status.success(), "{full_plan:?}");
    let full: Value =
        serde_json::from_slice(&fs::read(&full_impact).expect("full receipt")).expect("full JSON");
    assert_eq!(full["schemaVersion"], 2);
    assert_eq!(full["mode"], "full");
    let full_order = serde_json::json!([
        "docs_check",
        "docs_unused",
        "ci_always",
        "ci_beta",
        "ci_zeta",
        "ci_alpha",
        "ci_child",
        "workspace_tests"
    ]);
    assert_eq!(full["executionOrder"], full_order);

    let full_report = root.join("target/full-report.json");
    let full_run = Command::new(binary)
        .arg("local-gates")
        .args([
            "--repo",
            root.to_str().unwrap(),
            "--manifest",
            manifest.to_str().unwrap(),
            "--route-receipt",
            route.to_str().unwrap(),
            "--impact-receipt",
            full_impact.to_str().unwrap(),
            "--timeout-seconds",
            "30",
            "--report",
            full_report.to_str().unwrap(),
            "--final-candidate",
        ])
        .output()
        .expect("dispatch full route");
    assert!(full_run.status.success(), "{full_run:?}");
    let full_result: Value = serde_json::from_slice(&fs::read(&full_report).expect("full report"))
        .expect("full report JSON");
    assert_eq!(full_result["executionOrder"], full_order);
    assert_eq!(full_result["launchedGateIds"], full_order);
    assert_eq!(
        full_result["route"]["impactReceiptDigest"],
        full["receiptDigest"]
    );
    assert_eq!(
        full_result["route"]["requiredGateIds"],
        full["selectedGateIds"]
    );
    assert!(
        full_result["gates"]
            .as_array()
            .unwrap()
            .iter()
            .all(|gate| { gate["state"] == "passed" && gate["exitCode"] == 0 })
    );

    let mut failed_manifest: Value = serde_json::from_slice(&fs::read(&manifest).unwrap()).unwrap();
    failed_manifest["gates"][4]["command"] = serde_json::json!(["false", "zeta"]);
    fs::write(&manifest, serde_json::to_vec(&failed_manifest).unwrap()).unwrap();
    git(root, &["add", "manifest.json"]);
    git(root, &["commit", "-qm", "declare a failing gate"]);
    let failure_base = git(root, &["rev-parse", "HEAD"]);
    fs::write(root.join("src/main.rs"), "fn main() { let _ = 2; }\n").unwrap();
    git(root, &["add", "src/main.rs"]);
    git(
        root,
        &["commit", "-qm", "select the failing gate and dependents"],
    );
    let failed = Command::new(binary)
        .args(["__development-impact", "--repo"])
        .arg(root)
        .args(["--base", failure_base.trim(), "--manifest"])
        .arg(&manifest)
        .args([
            "--binary",
            binary,
            "--gate-timeout-seconds",
            "30",
            "--output-dir",
            "target/failure",
            "--result",
            "target/failure-summary.json",
        ])
        .current_dir(root)
        .output()
        .unwrap();
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    let failed_report: Value =
        serde_json::from_slice(&fs::read(root.join("target/failure/gates.json")).unwrap()).unwrap();
    assert_eq!(failed_report["state"], "failed");
    assert_eq!(failed_report["executionOrder"], incremental_order);
    assert_eq!(
        failed_report["launchedGateIds"],
        serde_json::json!([
            "docs_check",
            "ci_always",
            "ci_beta",
            "ci_zeta",
            "workspace_tests"
        ])
    );
    let gates = failed_report["gates"].as_array().unwrap();
    let zeta = gates.iter().find(|gate| gate["id"] == "ci_zeta").unwrap();
    assert_eq!(zeta["exitCode"], 1);
    let child = gates.iter().find(|gate| gate["id"] == "ci_child").unwrap();
    assert_eq!(child["state"], "blocked");
    let failure_directory = root.join("target/failure");
    let failure_receipt = read_gate_receipt(&failure_directory, "ci_zeta");
    assert_eq!(failure_receipt["route"], failed_report["route"]);
    assert_eq!(
        failure_receipt["command"],
        serde_json::json!(["false", "zeta"])
    );
    assert_eq!(failure_receipt["exitCode"], 1);
    assert_eq!(failure_receipt["state"], "failed");
    let blocked_receipt = read_gate_receipt(&failure_directory, "ci_child");
    assert_eq!(blocked_receipt["route"], failed_report["route"]);
    assert_eq!(blocked_receipt["state"], "blocked");
}

#[test]
fn workflow_convergence_exercises_native_local_gate_reports() {
    let fixture = tempfile::tempdir().expect("synthetic repository");
    let root = fixture.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Convergence Test"]);
    git(
        root,
        &["config", "user.email", "convergence@example.invalid"],
    );
    fs::write(root.join(".gitignore"), "target/\n").expect("ignore gate outputs");
    fs::write(
        root.join("manifest.json"),
        r#"{
          "schemaVersion":2,
          "profileOrder":["light","standard","strict"],
          "unknownProfile":"strict",
          "pathProfiles":{"light":["docs/**"],"standard":["src/**"],"strict":[".github/**"]},
          "releaseOwnedPatterns":["release/**"],
          "stageFloors":{"task":"light","pre_ci":"light","pull_request":"light","merge":"strict","release":"strict"},
          "gates":[
            {"id":"fixture_blocked","category":"fixture","minimumProfile":"light","command":["git","status","--short"],"dependsOn":["fixture_failure"],"impactInputs":["src/**"]},
            {"id":"fixture_failure","category":"fixture","minimumProfile":"light","command":["git","show","expected negative diagnostic"],"impactInputs":["src/**"]},
            {"id":"fixture_pass","category":"fixture","minimumProfile":"light","command":["git","version"],"impactInputs":["docs/**"]}
          ]
        }"#,
    )
    .expect("write manifest");
    fs::create_dir(root.join("docs")).expect("docs");
    fs::write(root.join("docs/guide.md"), "base\n").expect("write baseline");
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    let base = git(root, &["rev-parse", "HEAD"]);
    fs::write(root.join("docs/guide.md"), "head\n").expect("write change");
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "head"]);

    let run = |name: &str, final_candidate: bool| {
        let report = format!("target/{name}/gates.json");
        let summary = format!("target/{name}/summary.json");
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command.current_dir(root).args([
            "local-gates",
            "--repo",
            ".",
            "--manifest",
            "manifest.json",
            "--base",
            base.trim(),
            "--stage",
            "task",
            "--report",
            &report,
            "--result",
            &summary,
        ]);
        if final_candidate {
            command.arg("--final-candidate");
        }
        let output = command.output().expect("run native local gates");
        let report: Value =
            serde_json::from_slice(&fs::read(root.join(report)).unwrap_or_else(|error| {
                panic!("missing {name} report: {error}; runner output: {output:?}")
            }))
            .expect("parse gate report");
        let summary: Value =
            serde_json::from_slice(&fs::read(root.join(summary)).expect("read local gate summary"))
                .expect("parse local gate summary");
        (output, report, summary)
    };

    let (output, report, summary) = run("partial", false);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(report["state"], "partial", "{report}");
    assert_eq!(summary["coverage"], "development_partial");
    assert_eq!(summary["complete"], false);
    assert_eq!(summary["passed"], true);
    assert_eq!(
        report["launchedGateIds"],
        serde_json::json!(["fixture_pass"])
    );

    let (output, report, summary) = run("full", true);
    assert_eq!(summary["passed"], false);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(report["state"], "failed", "{report}");
    let roots = report["failureRoots"].as_array().expect("failure roots");
    assert_eq!(roots.len(), 1, "{report}");
    assert_eq!(roots[0]["code"], "quality_gate_failed:fixture_failure");
    let diagnostic = roots[0]["diagnosticPath"]
        .as_str()
        .expect("diagnostic path");
    let diagnostic = fs::read_to_string(root.join(diagnostic)).expect("read persisted diagnostic");
    let expected = "expected negative diagnostic";
    assert!(diagnostic.contains(expected), "{diagnostic}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains(expected));
    assert!(!String::from_utf8_lossy(&output.stderr).contains(expected));
    let blocked = report["gates"]
        .as_array()
        .expect("gate results")
        .iter()
        .find(|gate| gate["id"] == "fixture_blocked")
        .expect("blocked dependent");
    assert_eq!(blocked["state"], "blocked", "{report}");
    assert_eq!(blocked["blockedBy"], serde_json::json!(["fixture_failure"]));
}

#[cfg(unix)]
#[test]
fn development_impact_rejects_escaping_output() {
    use std::os::unix::fs::symlink;

    let scratch = tempfile::tempdir().expect("isolated development fixture");
    let root = scratch.path().join("checkout");
    fs::create_dir_all(root.join("tests/ci")).unwrap();
    fs::create_dir_all(root.join("target")).unwrap();
    let outside = scratch.path().join("external");
    let manifest = root.join("manifest.json");
    fs::write(&manifest, "{}").unwrap();
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let result_file = scratch.path().join("partial.json");

    let run = |outputs: &Path, hosted: bool| {
        let mut command = Command::new(binary);
        command
            .arg("__development-impact")
            .env_remove("GITHUB_ACTIONS");
        if hosted {
            command.env("GITHUB_ACTIONS", "true");
        }
        command
            .arg("--repo")
            .arg(&root)
            .args(["--base", "HEAD", "--manifest"])
            .arg(&manifest)
            .args(["--binary", binary, "--output-dir"])
            .arg(outputs)
            .arg("--result")
            .arg(&result_file)
            .output()
            .expect("dispatch fixture")
    };

    let escape = root.join("target/escape");
    symlink("../../external", &escape).unwrap();
    for hosted in [false, true] {
        let refused = run(&escape.join("development"), hosted);
        assert_eq!(refused.status.code(), Some(1));
        assert!(
            String::from_utf8_lossy(&refused.stderr).contains("remain under the repository target")
        );
        assert!(!outside.exists());
        assert!(!result_file.exists());
    }
}

#[cfg(unix)]
#[path = "support/native_fixture.rs"]
mod development_native_fixture;

#[cfg(unix)]
#[test]
fn development_planning_stall_is_bounded_without_replacing_gate_receipts() {
    use std::time::{Duration, Instant};

    let checkout = tempfile::tempdir().unwrap();
    let root = checkout.path().canonicalize().unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "Isolated Development Fixture"]);
    git(&root, &["config", "user.email", "development-fixture@example.invalid"]);
    git(&root, &["config", "commit.gpgsign", "false"]);
    fs::write(root.join(".gitignore"), "target/\n").unwrap();
    fs::write(root.join("manifest.json"), "{}").unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-qm", "first"]);
    let output_dir = root.join("target/development");
    fs::create_dir_all(&output_dir).unwrap();
    let report = output_dir.join("gates.json");
    fs::write(&report, b"original gate receipt").unwrap();
    let tools = tempfile::tempdir().unwrap();
    let stalled = development_native_fixture::compile(
        tools.path(), "stalled-planner", include_str!("support/native_local_gate_process.rs"),
    );

    let result = output_dir.join("result.json");
    let started = Instant::now();
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .env("COCKPIT_DEV_TEST_MODE", "stalled-planning")
        .args(["__development-impact", "--repo"])
        .arg(&root)
        .args(["--base", "HEAD", "--manifest"])
        .arg(root.join("manifest.json"))
        .arg("--binary").arg(&stalled)
        .arg("--output-dir").arg(&output_dir)
        .arg("--result").arg(&result)
        .args(["--gate-timeout-seconds", "3"])
        .output().unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(started.elapsed() < Duration::from_secs(20));
    assert!(output_dir.join("planner-started").exists());
    assert!(!output_dir.join("impact.json").exists());
    assert_eq!(fs::read(report).unwrap(), b"original gate receipt");
    let report: Value = serde_json::from_slice(&fs::read(result).unwrap()).unwrap();
    assert_eq!(report["passed"], false);
    assert_ne!(report["coverageClaimed"], true);
    assert!(report["diagnostic"].as_str().unwrap().contains("planning"), "{report}");
}
