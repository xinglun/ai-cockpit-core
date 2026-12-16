use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

const LEFT: &str = "WI-PARALLEL-IMPACT-LEFT";
const RIGHT: &str = "WI-PARALLEL-IMPACT-RIGHT";
const A: &str = "crates/widget-a/source.rs";
const B: &str = "crates/widget-b/source.rs";
const MANIFEST: &str = "impact-fixture.json";
const TRACE: &str = "target/invocations";
const BINARY: &str = env!("CARGO_BIN_EXE_ai-cockpit");

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(BINARY)
        .current_dir(root)
        .args(args)
        .arg("--repo")
        .arg(root)
        .output()
        .unwrap()
}

fn success(root: &Path, args: &[&str]) -> Output {
    let output = cli(root, args);
    assert!(
        output.status.success(),
        "{args:?}: {}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}

fn response(output: Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| panic!("{error}: {output:?}"))
}

fn read(root: &Path, path: &str) -> Value {
    serde_json::from_slice(&fs::read(root.join(path)).unwrap()).unwrap()
}

fn contract(id: &str) -> String {
    format!(".ai/work-items/active/{id}.contract.json")
}

fn status(root: &Path, id: &str) -> Value {
    response(success(
        root,
        &["work-item", "status", "--id", id, "--json"],
    ))
}

fn mcp_status(root: &Path, id: &str) -> Value {
    let mut child = Command::new(BINARY)
        .args(["mcp", "--repo"])
        .arg(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(
        child.stdin.take().unwrap(),
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
               "params":{"name":"work_item_status","arguments":{"workItemId":id}}})
    )
    .unwrap();
    let outer = response(child.wait_with_output().unwrap());
    assert_eq!(outer["result"]["isError"], false, "{outer}");
    outer["result"]["structuredContent"].clone()
}

fn create() -> (tempfile::TempDir, PathBuf, String) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("candidate");
    fs::create_dir(&root).unwrap();
    git(&root, &["init", "-qb", "trunk"]);
    git(&root, &["config", "user.name", "Synthetic fixture"]);
    git(&root, &["config", "user.email", "fixture@example.invalid"]);
    fs::write(root.join(".gitignore"), "target/\n.ai/\n").unwrap();
    for path in [A, B] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "pub fn baseline() {}\n").unwrap();
    }
    let executable = std::env::current_exe().unwrap();
    let gates = [
        (
            "parallel_common",
            "parallel_fixture_gate_common",
            "crates/**",
            false,
        ),
        (
            "parallel_left",
            "parallel_fixture_gate_left",
            "crates/widget-a/**",
            true,
        ),
        (
            "parallel_right",
            "parallel_fixture_gate_right",
            "crates/widget-b/**",
            true,
        ),
        (
            "parallel_unrelated",
            "parallel_fixture_gate_unrelated",
            "docs/**",
            false,
        ),
    ]
    .into_iter()
    .map(|(id, child, input, depends)| {
        json!({
            "id": id, "category": "fixture", "minimumProfile": "light",
            "command": [executable.to_str().unwrap(), "--exact", child, "--ignored"],
            "dependsOn": if depends { vec!["parallel_common"] } else { vec![] },
            "impactInputs": [input],
        })
    })
    .collect::<Vec<_>>();
    let manifest = json!({
        "schemaVersion":2, "gates":gates, "pathProfiles":{
            "light":["docs/**"],"standard":["crates/**"],"strict":[".github/**"]
        },
        "profileOrder":["light","standard","strict"], "releaseOwnedPatterns":["release/**"],
        "stageFloors":{"task":"light","pre_ci":"light","pull_request":"light","merge":"strict","release":"strict"},
        "unknownProfile":"strict",
    });
    fs::write(
        root.join(MANIFEST),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-qm", "base"]);
    success(&root, &["attach"]);
    git(&root, &["add", "-f", ".ai"]);
    git(&root, &["commit", "-qm", "shared baseline"]);
    let base = git(&root, &["rev-parse", "HEAD"]);
    (temp, root, base)
}

fn start(primary: &Path, checkout: &Path, branch: &str, id: &str, scope: &str) {
    git(
        primary,
        &["worktree", "add", "-qb", branch, checkout.to_str().unwrap()],
    );
    success(
        checkout,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "parallel isolated change",
            "--goal",
            "verify the independently owned source change",
            "--scope",
            scope,
            "--authority",
            "authorized",
            "--acceptance",
            "the scoped source change is visible",
            "--required-evidence",
            "verification",
        ],
    );
    success(checkout, &["preflight", "--contract", &contract(id)]);
    success(checkout, &["checkpoint", "--id", id]);
    let item = read(checkout, &contract(id));
    assert_eq!(item["workItemId"], id);
    assert_eq!(item["scope"], json!([scope]));
    assert_eq!(status(checkout, id)["lifecyclePhase"], "checkpointed");
}

fn change(checkout: &Path, file: &str) {
    fs::write(checkout.join(file), "pub fn changed() {}\n").unwrap();
    git(checkout, &["add", file]);
    git(checkout, &["commit", "-qm", "owned change"]);
}

fn plan(root: &Path, base: &str, prefix: &str, id: Option<&str>) -> (String, String, Value) {
    let route = format!("target/{prefix}-route.json");
    let impact = format!("target/{prefix}-impact.json");
    let mut args = vec![
        "gate-plan",
        "--base",
        base,
        "--stage",
        "pre_ci",
        "--manifest",
        MANIFEST,
        "--receipt",
        &route,
    ];
    let file = id.map(contract);
    if let Some(file) = file.as_deref() {
        args.extend(["--contract", file]);
    }
    success(root, &args);
    success(
        root,
        &[
            "impact-plan",
            "--manifest",
            MANIFEST,
            "--route-receipt",
            &route,
            "--receipt",
            &impact,
        ],
    );
    let plan = read(root, &impact);
    (route, impact, plan)
}

fn execute(root: &Path, route: &str, impact: &str, output: &str) -> Output {
    cli(
        root,
        &[
            "local-gates",
            "--manifest",
            MANIFEST,
            "--stage",
            "pre_ci",
            "--route-receipt",
            route,
            "--impact-receipt",
            impact,
            "--report",
            output,
            "--result",
            "target/result.json",
            "--timeout-seconds",
            "20",
        ],
    )
}

fn invocation(id: &str) {
    assert_eq!(std::env::var("AI_COCKPIT_GATE_ID").as_deref(), Ok(id));
    fs::create_dir_all("target").unwrap();
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(TRACE)
        .unwrap();
    file.write_all(format!("{id}\n").as_bytes()).unwrap();
    assert!(
        id != "parallel_left" || !Path::new("target/fail-left").exists(),
        "synthetic left gate failure"
    );
    if id == "parallel_left" && Path::new("target/mutate-left").exists() {
        fs::write(A, "pub fn candidate_changed_after_launch() {}\n").unwrap();
    }
}

#[test]
#[ignore]
fn parallel_fixture_gate_common() {
    invocation("parallel_common");
}
#[test]
#[ignore]
fn parallel_fixture_gate_left() {
    invocation("parallel_left");
}
#[test]
#[ignore]
fn parallel_fixture_gate_right() {
    invocation("parallel_right");
    if let Ok(replacement) = fs::read_to_string("target/replace-combined-receipts") {
        let fields: Vec<_> = replacement.lines().collect();
        assert_eq!(fields.len(), 4);
        fs::copy(fields[0], fields[2]).unwrap();
        fs::copy(fields[1], fields[3]).unwrap();
    }
}
#[test]
#[ignore]
fn parallel_fixture_gate_unrelated() {
    invocation("parallel_unrelated");
}

#[test]
fn parallel_work_items_keep_scope_separate_and_integrated_candidate_runs_gate_union_once() {
    let (temp, primary, base) = create();
    let left = temp.path().join("left");
    let right = temp.path().join("right");
    start(&primary, &left, "wi-left", LEFT, "crates/widget-a/**");
    start(&primary, &right, "wi-right", RIGHT, "crates/widget-b/**");
    change(&left, A);
    change(&right, B);
    let (left_route, left_impact, left_plan) = plan(&left, &base, "left", Some(LEFT));
    let (right_route, _, right_plan) = plan(&right, &base, "right", Some(RIGHT));
    assert_ne!(
        read(&left, &left_route)["contractDigest"],
        read(&right, &right_route)["contractDigest"]
    );
    assert_eq!(
        left_plan["selectedGateIds"],
        json!(["parallel_common", "parallel_left"])
    );
    assert_eq!(
        right_plan["selectedGateIds"],
        json!(["parallel_common", "parallel_right"])
    );
    assert_ne!(left_plan["headRevision"], right_plan["headRevision"]);

    fs::write(left.join(B), "pub fn unauthorized() {}\n").unwrap();
    let red = response(success(
        &left,
        &["preflight", "--contract", &contract(LEFT)],
    ));
    assert_eq!(red["state"], "red", "{red}");
    let left_hold = status(&left, LEFT);
    let rpc_hold = mcp_status(&left, LEFT);
    assert_eq!(left_hold["workItemId"], LEFT);
    for field in [
        "blockers",
        "blocking",
        "humanDecisionRequired",
        "safeActions",
    ] {
        assert_eq!(left_hold[field], rpc_hold[field], "{field}: {rpc_hold}");
    }
    assert_eq!(left_hold["blocking"], true, "{left_hold}");
    assert!(
        left_hold["humanDecisionRequired"].is_boolean(),
        "{left_hold}"
    );
    assert!(
        left_hold["blockers"].to_string().contains("scope"),
        "{left_hold}"
    );
    assert_ne!(status(&right, RIGHT)["blocking"], true);
    git(&left, &["restore", "--", B]);

    let amendment = tempfile::NamedTempFile::new().unwrap();
    fs::write(amendment.path(), br#"{"scopeAppend":["docs/left/**"]}"#).unwrap();
    success(
        &left,
        &[
            "work-item",
            "amend",
            "--id",
            LEFT,
            "--input",
            amendment.path().to_str().unwrap(),
            "--reason",
            "include documentation for the same left Work Item",
        ],
    );
    let stale_left = || {
        cli(
            &left,
            &[
                "impact-plan",
                "--manifest",
                MANIFEST,
                "--route-receipt",
                &left_route,
                "--receipt",
                &left_impact,
                "--validate-receipt",
            ],
        )
    };
    let stale = stale_left();
    assert!(!stale.status.success(), "{stale:?}");
    assert!(!left.join(TRACE).exists());
    let cli_left = status(&left, LEFT);
    let rpc_left = mcp_status(&left, LEFT);
    for field in [
        "workItemId",
        "blocking",
        "humanDecisionRequired",
        "safeActions",
    ] {
        assert_eq!(cli_left[field], rpc_left[field], "{field}: {rpc_left}");
    }
    assert!(
        cli_left["safeActions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|action| action == "run_preflight"),
        "{cli_left}"
    );
    assert_eq!(mcp_status(&right, RIGHT)["workItemId"], RIGHT);
    let (right_ci_route, right_ci_impact, _) = plan(&right, &base, "right-ci", None);
    let (stale_during_right, unaffected) = std::thread::scope(|scope| {
        let left = scope.spawn(stale_left);
        let unaffected = execute(
            &right,
            &right_ci_route,
            &right_ci_impact,
            "target/right-gates.json",
        );
        (left.join().unwrap(), unaffected)
    });
    assert!(
        !stale_during_right.status.success(),
        "{stale_during_right:?}"
    );
    assert!(unaffected.status.success(), "{unaffected:?}");
    assert_eq!(
        read(&right, "target/right-gates.json")["launchedGateIds"],
        json!(["parallel_common", "parallel_right"])
    );

    git(
        &primary,
        &["merge", "--no-ff", "-m", "integrate left source", "wi-left"],
    );
    git(
        &primary,
        &[
            "merge",
            "--no-ff",
            "-m",
            "integrate right source",
            "wi-right",
        ],
    );
    let current = git(&primary, &["rev-parse", "HEAD"]);
    fs::create_dir_all(primary.join("target")).unwrap();
    fs::copy(
        right.join(&right_ci_route),
        primary.join("target/foreign-route.json"),
    )
    .unwrap();
    fs::copy(
        right.join(&right_ci_impact),
        primary.join("target/foreign-impact.json"),
    )
    .unwrap();
    let foreign = execute(
        &primary,
        "target/foreign-route.json",
        "target/foreign-impact.json",
        "target/foreign-gates.json",
    );
    assert!(!foreign.status.success(), "{foreign:?}");
    let refused = read(&primary, "target/foreign-gates.json");
    assert_eq!(refused["state"], "failed");
    assert_eq!(refused["launchedGateIds"], json!([]));
    assert!(!primary.join(TRACE).exists());

    let (route, impact, combined) = plan(&primary, &base, "combined", None);
    assert_eq!(combined["headRevision"], current);
    let selected = json!(["parallel_common", "parallel_left", "parallel_right"]);
    assert_eq!(combined["selectedGateIds"], selected);
    assert_eq!(combined["mode"], "incremental");
    let ran = execute(&primary, &route, &impact, "target/combined-gates.json");
    assert!(ran.status.success(), "{ran:?}");
    let report = read(&primary, "target/combined-gates.json");
    assert_eq!(report["state"], "partial");
    assert_eq!(report["launchedGateIds"], selected);
    assert_eq!(report["reusedGateIds"], json!([]));
    assert_eq!(
        report["route"]["fullRequiredGateIds"],
        json!([
            "parallel_common",
            "parallel_left",
            "parallel_right",
            "parallel_unrelated"
        ])
    );
    let result = read(&primary, "target/result.json");
    assert_eq!(result["complete"], false);
    assert_eq!(result["coverage"], "development_partial");
    assert_eq!(result["launchedGateIds"], selected);
    let omitted =
        json!([{"gateId":"parallel_unrelated","reason":"outside_confirmed_candidate_impact"}]);
    assert_eq!(report["impactHandoff"]["omittedGates"], omitted);
    let persisted_gate = read(
        &primary,
        "target/repository-gate-receipts/parallel_common.json",
    );
    assert_eq!(persisted_gate["route"], report["route"]);
    assert!(persisted_gate.get("impactHandoff").is_none());
    assert!(report["route"].get("omittedGates").is_none());
    assert_eq!(result["omittedGates"], omitted);
    let invocations = fs::read_to_string(primary.join(TRACE)).unwrap();
    let mut actual: Vec<_> = invocations.lines().collect();
    actual.sort_unstable();
    assert_eq!(
        actual,
        ["parallel_common", "parallel_left", "parallel_right"]
    );
    fs::remove_file(primary.join(TRACE)).unwrap();
    success(
        &primary,
        &[
            "__development-impact",
            "--repo",
            ".",
            "--base",
            &base,
            "--manifest",
            MANIFEST,
            "--binary",
            BINARY,
            "--expected-head",
            &current,
            "--output-dir",
            "target/development-batch",
            "--result",
            "target/development-batch/result.json",
            "--gate-timeout-seconds",
            "20",
        ],
    );
    let hosted_surface = read(&primary, "target/development-batch/result.json");
    assert_eq!(hosted_surface["coverage"], "development_partial");
    assert_eq!(hosted_surface["complete"], false);
    assert_eq!(hosted_surface["launchedGateIds"], selected);
    assert_eq!(hosted_surface["omittedGates"], omitted);
    fs::remove_file(primary.join(TRACE)).unwrap();
    fs::write(primary.join("target/fail-left"), b"fixture failure").unwrap();
    let failed = execute(&primary, &route, &impact, "target/failed-gates.json");
    assert!(!failed.status.success(), "{failed:?}");
    let failed_report = read(&primary, "target/failed-gates.json");
    assert_eq!(failed_report["state"], "failed");
    assert_eq!(failed_report["launchedGateIds"], selected);
    let gate = |id| {
        failed_report["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == id)
            .unwrap()
    };
    assert_eq!(gate("parallel_left")["state"], "failed");
    assert!(gate("parallel_left")["failureCode"].is_string());
    assert!(gate("parallel_left")["remediation"].is_string());
    assert_eq!(gate("parallel_right")["state"], "passed");
    let failed_invocations = fs::read_to_string(primary.join(TRACE)).unwrap();
    assert_eq!(
        failed_invocations
            .lines()
            .filter(|line| *line == "parallel_left")
            .count(),
        1
    );
    fs::remove_file(primary.join("target/fail-left")).unwrap();
    fs::write(
        primary.join("target/mutate-left"),
        b"change snapshot after admission",
    )
    .unwrap();
    let became_stale = execute(&primary, &route, &impact, "target/stale-after-launch.json");
    assert!(!became_stale.status.success(), "{became_stale:?}");
    let stale_report = read(&primary, "target/stale-after-launch.json");
    assert_eq!(stale_report["state"], "failed");
    assert_eq!(
        stale_report["launchedGateIds"],
        json!(["parallel_common", "parallel_left"])
    );
    assert_eq!(
        fs::read_to_string(primary.join(TRACE))
            .unwrap()
            .lines()
            .filter(|line| *line == "parallel_right")
            .count(),
        1,
        "the only right launch was in the earlier valid batch"
    );
    assert!(
        stale_report.get("impactHandoff").is_none(),
        "{stale_report}"
    );
    assert!(
        stale_report["failureRoots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|root| {
                root["code"] == "impact_snapshot_stale" && root["remediation"].is_string()
            }),
        "{stale_report}"
    );
    let before_retry = fs::read(primary.join(TRACE)).unwrap();
    let rejected_retry = execute(&primary, &route, &impact, "target/stale-before-launch.json");
    assert!(!rejected_retry.status.success(), "{rejected_retry:?}");
    assert_eq!(fs::read(primary.join(TRACE)).unwrap(), before_retry);
    assert_eq!(
        read(&primary, "target/stale-before-launch.json")["launchedGateIds"],
        json!([])
    );
    fs::remove_file(right.join(TRACE)).unwrap();
    let unaffected = execute(
        &right,
        &right_ci_route,
        &right_ci_impact,
        "target/right-after-stale.json",
    );
    assert!(unaffected.status.success(), "{unaffected:?}");
    assert_eq!(
        read(&right, "target/right-after-stale.json")["launchedGateIds"],
        json!(["parallel_common", "parallel_right"])
    );
    assert_eq!(
        fs::read_to_string(right.join(TRACE)).unwrap(),
        "parallel_common\nparallel_right\n"
    );
    git(&primary, &["restore", "--", A]);
    fs::remove_file(primary.join("target/mutate-left")).unwrap();
    let left_head = git(&left, &["rev-parse", "HEAD"]);
    let (other_route, other_impact, alternate) = plan(&primary, &left_head, "other-base", None);
    assert_eq!(alternate["headRevision"], combined["headRevision"]);
    assert_ne!(alternate["baseRevision"], combined["baseRevision"]);
    assert_ne!(alternate["selectedGateIds"], combined["selectedGateIds"]);
    let (restored_route, restored_impact, restored) = plan(&primary, &base, "restored-base", None);
    assert_eq!(restored, combined);
    for (label, own, foreign) in [
        (
            "combined",
            (&route, &impact, &combined),
            (&other_route, &other_impact),
        ),
        (
            "other-base",
            (&other_route, &other_impact, &alternate),
            (&restored_route, &restored_impact),
        ),
    ] {
        fs::write(
            primary.join("target/replace-combined-receipts"),
            [
                foreign.0.as_str(),
                foreign.1.as_str(),
                own.0.as_str(),
                own.1.as_str(),
            ]
            .join("\n"),
        )
        .unwrap();
        let report_file = format!("target/replaced-during-{label}-batch.json");
        let replaced = execute(&primary, own.0, own.1, &report_file);
        assert!(
            !replaced.status.success(),
            "another batch's current receipt cannot verify {label}: {replaced:?}"
        );
        let replaced_report = read(&primary, &report_file);
        let summary = read(&primary, "target/result.json");
        assert_eq!(replaced_report["state"], "failed");
        assert_eq!(replaced_report["launchedGateIds"], own.2["selectedGateIds"]);
        assert_eq!(summary["baseRevision"], own.2["baseRevision"]);
        assert_eq!(summary["impactReceiptDigest"], own.2["receiptDigest"]);
        assert_eq!(summary["passed"], false);
        assert!(summary.get("omittedGates").is_none(), "{summary}");
        assert!(
            summary["failureRoots"]
                .as_array()
                .unwrap()
                .iter()
                .any(|root| {
                    root["code"] == "impact_snapshot_stale"
                        && root["remediation"]
                            .as_str()
                            .is_some_and(|action| action.contains("plan a new impact route"))
                }),
            "{summary}"
        );
        assert_eq!(read(&primary, own.1), read(&primary, foreign.1));
    }
    let (other_route, other_impact, _) = plan(&primary, &left_head, "other-hosted-base", None);
    fs::write(
        primary.join("target/replace-combined-receipts"),
        [
            other_route.as_str(),
            other_impact.as_str(),
            "target/development-stale/route.json",
            "target/development-stale/impact.json",
        ]
        .join("\n"),
    )
    .unwrap();
    let hosted_refusal = cli(
        &primary,
        &[
            "__development-impact",
            "--base",
            &base,
            "--manifest",
            MANIFEST,
            "--binary",
            BINARY,
            "--expected-head",
            &current,
            "--output-dir",
            "target/development-stale",
            "--result",
            "target/development-stale/result.json",
            "--gate-timeout-seconds",
            "20",
        ],
    );
    assert!(!hosted_refusal.status.success(), "{hosted_refusal:?}");
    let refused = read(&primary, "target/development-stale/result.json");
    assert_eq!(refused["coverage"], "development_partial");
    assert_eq!(refused["passed"], false);
    assert_eq!(refused["gateReportState"], "failed");
    assert_eq!(refused["baseRevision"], combined["baseRevision"]);
    assert_eq!(refused["impactReceiptDigest"], combined["receiptDigest"]);
    assert_eq!(refused["launchedGateIds"], selected);
    assert!(refused.get("omittedGates").is_none(), "{refused}");
    assert!(
        refused["failureRoots"]
            .as_array()
            .unwrap()
            .iter()
            .any(|root| {
                root["code"] == "impact_snapshot_stale"
                    && root["remediation"]
                        .as_str()
                        .is_some_and(|action| action.contains("plan a new impact route"))
            }),
        "{refused}"
    );
}

#[test]
fn native_and_hosted_select_the_same_registered_mcp_intake_gate_once() {
    use cockpit_verification::incremental_impact::hosted_hci_impact;

    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "Impact Test"]);
    git(root, &["config", "user.email", "impact@example.invalid"]);
    fs::write(root.join(".gitignore"), "target/\n").unwrap();
    let manifest = include_bytes!("../../../tests/ci/repository_gate_manifest.json");
    fs::write(root.join("manifest.json"), manifest).unwrap();
    let manifest: Value = serde_json::from_slice(manifest).unwrap();
    let inputs = [
        "crates/cockpit-interface/src/mcp_input.rs",
        "crates/cockpit-mcp/src/unclassified_adapter.rs",
        "docs/irrelevant.md",
    ];
    for path in inputs {
        let path = root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "before\n").unwrap();
    }
    git(root, &["add", "."]);
    git(root, &["commit", "-qm", "base"]);
    let mut base = git(root, &["rev-parse", "HEAD"]);
    for (path, selected) in inputs
        .into_iter()
        .map(Some)
        .chain([None])
        .zip([true, true, false, false])
    {
        if let Some(path) = path {
            fs::write(root.join(path), "after\n").unwrap();
            git(root, &["add", "--", path]);
            git(root, &["commit", "-qm", "candidate"]);
        }
        let head = git(root, &["rev-parse", "HEAD"]);
        let binary = env!("CARGO_BIN_EXE_ai-cockpit");
        let launch = |args: &[&str]| {
            let output = Command::new(binary)
                .current_dir(root)
                .args(args)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
        };
        launch(&[
            "gate-plan",
            "--repo",
            ".",
            "--manifest",
            "manifest.json",
            "--base",
            base.trim(),
            "--stage",
            "task",
            "--receipt",
            "target/route.json",
        ]);
        launch(&[
            "impact-plan",
            "--repo",
            ".",
            "--manifest",
            "manifest.json",
            "--route-receipt",
            "target/route.json",
            "--receipt",
            "target/impact.json",
        ]);
        let read =
            |path| serde_json::from_slice::<Value>(&fs::read(root.join(path)).unwrap()).unwrap();
        let local = read("target/impact.json");
        let mut route = read("target/route.json");
        route["stage"] = json!("merge");
        let observed = json!({
            "schemaVersion": 1, "kind": "ci_tested_impact", "eventName": "push",
            "sourceHeadRevision": route["headRevision"], "testedManifestDigest": route["manifestDigest"],
            "testedRevision": route["headRevision"], "testedTree": "fixture", "receiptDigest": "bound-fixture",
            "observation": {"state": "confirmed", "baseRevision": route["baseRevision"], "changes": local["changedPaths"]}
        });
        let hosted = hosted_hci_impact(&manifest, &route, &observed).unwrap();
        let gate = "ci_hci_work_item_intake_admission";
        assert_eq!(local["mode"], "incremental", "{path:?}");
        assert_eq!(
            local["executionOrder"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|id| *id == gate)
                .count(),
            usize::from(selected),
            "{path:?}"
        );
        assert_eq!(
            !hosted.unchanged_gate_ids.contains(gate),
            selected,
            "{path:?}"
        );
        assert!(
            hosted
                .unchanged_gate_ids
                .contains("ci_hci_governance_rule_publication"),
            "{path:?}"
        );
        base = head;
    }
}
