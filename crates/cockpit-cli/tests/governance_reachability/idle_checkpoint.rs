use super::*;
use serde_json::json;
use std::{io::Write, process::Stdio};

#[test]
fn prepared_start_stops_repeating_the_same_blocked_checkpoint_and_preserves_a_safe_exit() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().canonicalize().unwrap();
    fs::write(repo.join("README.md"), "synthetic baseline\n").unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "README.md"]);
    git(
        &repo,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "baseline",
        ],
    );
    cockpit(&repo, &["attach"]);
    let wi = "WI-PREPARED-IDLE";
    let start = [
        "start",
        "--id",
        wi,
        "--intent",
        "prepare an exact WI",
        "--goal",
        "stop repeating an unchanged checkpoint",
        "--scope",
        "README.md",
        "--authority",
        "authorized",
    ];
    assert_eq!(cockpit(&repo, &start)["state"], "implementation_active");
    let contract_path = repo.join(format!(".ai/work-items/active/{wi}.contract.json"));
    let original_contract = fs::read(&contract_path).unwrap();
    let summary_path = repo.join(format!(".ai/work-items/active/{wi}.summary.json"));
    let read_summary =
        || -> Value { serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap() };
    let mut summary = read_summary();
    summary["verification"] = json!([{"check":"synthetic earlier validation","result":"passed"}]);
    fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
    let mut prepared = start.to_vec();
    prepared.push("--prepare");

    let first = cockpit(&repo, &prepared);
    assert_eq!(first["state"], "checkpoint_blocked", "{first:#}");
    assert!(
        first["checkpointError"]
            .as_str()
            .unwrap()
            .contains("recorded before required verification"),
        "{first:#}"
    );
    let second = cockpit(&repo, &prepared);
    assert_eq!(second["state"], "checkpoint_blocked", "{second:#}");

    let idle_path = repo.join(format!(
        ".ai/locks/.cockpit-transactions/{wi}.prepared-checkpoint-idle.json"
    ));
    let private_before = fs::read(&idle_path).unwrap();
    let blocked_summary = fs::read(&summary_path).unwrap();
    let status = cockpit(&repo, &["work-item", "status", "--id", wi, "--json"]);
    assert_eq!(status["workItemId"], wi);
    let mut mcp = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["mcp", "--repo"])
        .arg(&repo)
        .current_dir(&repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("public MCP stdio");
    writeln!(
        mcp.stdin.take().unwrap(),
        "{}",
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
            "name":"work_item_start","arguments":{
                "workItemId":wi,"intent":"prepare an exact WI",
                "goal":"stop repeating an unchanged checkpoint","scope":["README.md"],
                "authority":"authorized","prepare":true
            }
        }})
    )
    .unwrap();
    let output = mcp.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let response: Value = serde_json::from_slice(&output.stdout).expect("MCP response");
    assert_eq!(response["id"], 1, "{response:#}");
    assert_eq!(response["result"]["isError"], false, "{response:#}");
    let paused = &response["result"]["structuredContent"];
    assert_eq!(fs::read(&idle_path).unwrap(), private_before);
    assert_eq!(
        paused["checkpointIdle"]["state"], "paused_no_progress",
        "{paused:#}"
    );
    assert_eq!(
        paused["checkpointIdle"]["unchangedFailures"], 2,
        "{paused:#}"
    );
    assert_eq!(
        paused["checkpointIdle"]["blockingReason"],
        "checkpoint_verification_already_recorded"
    );
    assert_eq!(paused["nextActions"], json!(["refresh_status"]));
    assert!(
        paused["continuation"].is_null(),
        "no repeat through old start continuation"
    );
    assert_eq!(read_summary()["checkpointCount"], 0);
    assert_eq!(paused["statusRefresh"]["mcp"]["tool"], "work_item_status");
    assert_eq!(
        paused["checkpointIdle"]["fingerprint"],
        second["checkpointIdle"]["fingerprint"]
    );
    assert_eq!(
        paused["checkpointIdle"]["lastEffectiveProgressAt"],
        first["start"]["timestamp"]
    );

    let paused_cli = cockpit(&repo, &prepared);
    assert_eq!(paused_cli["checkpointIdle"], paused["checkpointIdle"]);
    assert_eq!(paused_cli["nextActions"], json!(["refresh_status"]));
    assert!(paused_cli["continuation"].is_null(), "{paused_cli:#}");
    assert_eq!(fs::read(&idle_path).unwrap(), private_before);
    assert_eq!(fs::read(&summary_path).unwrap(), blocked_summary);
    assert_eq!(fs::read(&contract_path).unwrap(), original_contract);

    let mut corrected = read_summary();
    corrected["verification"] = json!([]);
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&corrected).unwrap(),
    )
    .unwrap();
    let restored = cockpit(&repo, &prepared);
    assert_eq!(restored["state"], "checkpointed", "{restored:#}");
    assert_eq!(read_summary()["checkpointCount"], 1);
    assert!(!idle_path.exists());
    assert_eq!(fs::read(&contract_path).unwrap(), original_contract);
}
