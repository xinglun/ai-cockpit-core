use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const PROMOTION: &str = "docs_closed_work_item_promotion";
const ACCEPTANCE: &str = "docs_acceptance";
const MANIFEST: &str = "gate-manifest.json";
const REPORT: &str = "target/ordinary-gates/report.json";
const RECEIPT: &str =
    "target/ordinary-gates/repository-gate-receipts/docs_closed_work_item_promotion.json";
const READY: &str = "target/acceptance-ready";

fn execute(root: &Path, program: &str, args: &[&str]) -> Output {
    Command::new(program)
        .args(args)
        .current_dir(root)
        .output()
        .expect("run fixture process")
}

fn checked(root: &Path, program: &str, args: &[&str]) {
    let output = execute(root, program, args);
    assert!(output.status.success(), "{args:?}: {output:?}");
}

fn read(root: &Path, path: &str) -> Value {
    serde_json::from_slice(&fs::read(root.join(path)).expect("Runtime report artifact"))
        .expect("valid Runtime report artifact")
}

#[test]
fn attached_ordinary_gate_reruns_promotion_receipt_producer_before_consumer() {
    let fixture = tempfile::tempdir().expect("isolate repository");
    let root = fixture.path();
    let runtime = env!("CARGO_BIN_EXE_ai-cockpit");
    checked(root, "git", &["init", "-q"]);
    checked(root, "git", &["config", "user.name", "Gate Fixture"]);
    checked(
        root,
        "git",
        &["config", "user.email", "fixture@example.invalid"],
    );
    fs::write(root.join(".gitignore"), "target/\n").unwrap();
    fs::write(root.join("ordinary.txt"), "base\n").unwrap();
    checked(root, "git", &["add", "."]);
    checked(root, "git", &["commit", "-qm", "Base"]);
    checked(root, runtime, &["attach", "--repo", "."]);
    let promotion_command = ["git", "hash-object", "ordinary.txt"];
    let acceptance_command = ["git", "hash-object", RECEIPT, READY];
    fs::write(
        root.join(MANIFEST),
        serde_json::to_vec(&json!({
            "gates": [
                {"id": ACCEPTANCE, "category": "docs", "command": acceptance_command,
                 "dependsOn": [PROMOTION], "minimumProfile": "light",
                 "impactInputs": ["ordinary.txt"]},
                {"id": PROMOTION, "category": "docs", "command": promotion_command,
                 "minimumProfile": "light", "impactInputs": ["ordinary.txt"]}
            ],
            "schemaVersion": 2,
            "profileOrder": ["light", "standard", "strict"],
            "pathProfiles": {"light": ["ordinary.txt"], "standard": ["src/**"], "strict": [".github/**"]},
            "releaseOwnedPatterns": ["release/**"],
            "stageFloors": {"task": "light", "pre_ci": "light", "pull_request": "light",
                            "merge": "strict", "release": "strict"},
            "unknownProfile": "strict"
        }))
        .unwrap(),
    )
    .unwrap();
    checked(root, "git", &["add", "."]);
    checked(
        root,
        "git",
        &["commit", "-qm", "Attach and register fixture gates"],
    );
    fs::write(root.join("ordinary.txt"), "candidate\n").unwrap();
    checked(root, "git", &["commit", "-qam", "Change ordinary input"]);

    let gate_args = [
        "local-gates",
        "--repo",
        ".",
        "--manifest",
        MANIFEST,
        "--stage",
        "pre_ci",
        "--base",
        "HEAD~1",
        "--report",
        REPORT,
        "--timeout-seconds",
        "15",
    ];
    for (exit, state) in [(1, "failed"), (0, "passed")] {
        let output = execute(root, runtime, &gate_args);
        assert_eq!(output.status.code(), Some(exit), "{output:?}");
        let report = read(root, REPORT);
        let receipt = read(root, RECEIPT);
        assert_eq!(report["state"], state, "{report}");
        assert_eq!(report["reusedGateIds"], json!([]), "{report}");
        assert_eq!(report["launchedGateIds"], json!([PROMOTION, ACCEPTANCE]));
        assert_eq!(report["gates"][0]["state"], "passed");
        assert_eq!(report["gates"][1]["state"], state);
        assert_eq!(receipt["gateId"], PROMOTION);
        assert_eq!(receipt["state"], "passed");
        assert_eq!(receipt["exitCode"], 0);
        assert_eq!(receipt["command"], json!(promotion_command));
        assert_eq!(receipt["route"], report["route"]);
        if exit == 1 {
            fs::remove_file(root.join(RECEIPT)).expect("remove previous fixture receipt");
            fs::write(root.join(READY), b"ready\n").unwrap();
        }
    }
}
