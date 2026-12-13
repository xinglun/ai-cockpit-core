use cockpit_core::Digest;
use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

const CLI: &str = env!("CARGO_BIN_EXE_ai-cockpit");
const WI: &str = "WI-SYNTHETIC-CONTROLS-WRITE";

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(CLI)
        .args(args)
        .arg("--repo")
        .arg(root)
        .current_dir(root)
        .output()
        .unwrap()
}

fn mcp(root: &Path, name: &str, arguments: Value) -> Value {
    let mut process = Command::new(CLI)
        .args(["mcp", "--repo"])
        .arg(root)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let request = json!({"jsonrpc":"2.0", "id":8, "method":"tools/call", "params":{
        "name":name, "arguments":arguments
    }});
    writeln!(process.stdin.take().unwrap(), "{request}").unwrap();
    let output = process.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    serde_json::from_slice::<Value>(&output.stdout).unwrap()["result"].clone()
}

#[test]
fn cli_and_mcp_controls_write_only_current_scoped_summary() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    for args in [
        vec!["init", "-q"],
        vec![
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "baseline",
            "--allow-empty",
        ],
    ] {
        let output = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
    }
    let attached = cli(root, &["attach", "--non-interactive"]);
    assert!(attached.status.success(), "{attached:?}");
    cockpit_repository::start_work_item_with_options(
        root,
        WI,
        "Synthetic governance controls",
        "Persist only current scoped evidence in the managed Summary",
        &["README.md".into()],
        &cockpit_repository::WorkItemStartOptions {
            authority: "missing".into(),
            required_evidence_classes: vec!["performance".into()],
            ..Default::default()
        },
    )
    .unwrap();

    let directory = root.join(".ai/work-items/active");
    let contract_path = directory.join(format!("{WI}.contract.json"));
    let summary_path = directory.join(format!("{WI}.summary.json"));
    let contract_bytes = fs::read(&contract_path).unwrap();
    let contract: Value = serde_json::from_slice(&contract_bytes).unwrap();
    let before = fs::read(&summary_path).unwrap();
    let measurement = b"synthetic measure for controls fixture";
    fs::write(root.join("README.md"), measurement).unwrap();
    let controls = |digest, locator| {
        json!({
            "evidenceClasses":{
                "schemaVersion":1,
                "contractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
                "items":[{"class":"performance", "evidence":[{
                    "type":"measurement", "path":"README.md", "locator":locator,
                    "verification":"passed", "digest":digest
                }]}]
            }
        })
    };
    let valid_cli = controls(
        Digest::sha256_bytes(measurement),
        "synthetic CLI measurement",
    );
    let valid_mcp = controls(
        Digest::sha256_bytes(measurement),
        "synthetic MCP measurement",
    );
    let unavailable = controls(
        Digest::sha256_bytes(b"other synthetic bytes"),
        "stale measurement",
    );
    let input = tempfile::NamedTempFile::new().unwrap();
    let apply_cli = |value: &Value| {
        fs::write(input.path(), serde_json::to_vec(value).unwrap()).unwrap();
        cli(
            root,
            &[
                "work-item",
                "controls",
                "--id",
                WI,
                "--input",
                input.path().to_str().unwrap(),
            ],
        )
    };
    let apply_mcp = |value: &Value| {
        mcp(
            root,
            "work_item_controls",
            json!({
                "workItemId":WI, "controls":value,
            }),
        )
    };

    let denied = apply_cli(&unavailable);
    assert!(!denied.status.success(), "{denied:?}");
    assert_eq!(fs::read(&summary_path).unwrap(), before);
    let denied = apply_mcp(&unavailable);
    assert_eq!(denied["isError"], true, "{denied}");
    assert_eq!(fs::read(&summary_path).unwrap(), before);

    let unknown_item = "WI-SYNTHETIC-NOT-STARTED";
    let denied = mcp(
        root,
        "work_item_controls",
        json!({"workItemId":unknown_item, "controls":valid_mcp}),
    );
    assert_eq!(denied["isError"], true, "{denied}");
    assert_eq!(fs::read(&summary_path).unwrap(), before);
    assert!(
        !directory
            .join(format!("{unknown_item}.summary.json"))
            .exists()
    );

    let accepted = apply_cli(&valid_cli);
    assert!(accepted.status.success(), "{accepted:?}");
    let state: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(state["evidenceClasses"], valid_cli["evidenceClasses"]);

    let accepted = apply_mcp(&valid_mcp);
    assert_eq!(accepted["isError"], false, "{accepted}");
    let state: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert_eq!(state["evidenceClasses"], valid_mcp["evidenceClasses"]);
    assert_eq!(fs::read(contract_path).unwrap(), contract_bytes);
    assert_eq!(fs::read(root.join("README.md")).unwrap(), measurement);
    assert!(directory.read_dir().unwrap().all(|entry| {
        !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains(".owner-review-")
    }));
}
