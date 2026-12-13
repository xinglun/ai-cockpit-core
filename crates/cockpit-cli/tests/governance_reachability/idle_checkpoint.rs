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
        "--deliverable",
        "repository_work",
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
    assert_eq!(
        status["actionExplanation"]["recommendedAction"], "resolve_blockers",
        "{status}"
    );
    assert_eq!(
        status["actionExplanation"]["admissionState"], "blocked",
        "{status}"
    );
    let response = prepared_start_mcp(
        &repo,
        json!({
            "workItemId":wi,"intent":"prepare an exact WI",
            "goal":"stop repeating an unchanged checkpoint","scope":["README.md"],
            "authority":"authorized","prepare":true
        }),
    );
    let paused = &response;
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

fn prepared_start_mcp(repo: &Path, mut arguments: Value) -> Value {
    arguments["deliverable"] = json!("repository_work");
    mcp_tool(repo, "work_item_start", arguments)
}

fn mcp_tool(repo: &Path, tool: &str, arguments: Value) -> Value {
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
            "name":tool,"arguments":arguments
        }})
    )
    .unwrap();
    let output = mcp.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let response: Value = serde_json::from_slice(&output.stdout).expect("MCP response");
    assert_eq!(response["id"], 1, "{response:#}");
    assert_eq!(response["result"]["isError"], false, "{response:#}");
    response["result"]["structuredContent"].clone()
}

#[test]
fn prepared_preflight_pauses_only_the_affected_work_item_across_cli_and_mcp() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path().canonicalize().unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    fs::write(repo.join("README.md"), "original\n").unwrap();
    fs::write(repo.join("other.md"), "other\n").unwrap();
    fs::write(repo.join("independent.md"), "independent\n").unwrap();
    git(&repo, &["add", "."]);
    let commit = |message: &str| {
        git(
            &repo,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                message,
                "--allow-empty",
            ],
        );
    };
    commit("baseline");
    cockpit(&repo, &["attach"]);
    let wi = "WI-PREFLIGHT-PAUSE";
    let other = "WI-PREFLIGHT-OTHER";
    let first = [
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        wi,
        "--intent",
        "complete an exact change",
        "--goal",
        "continue only when its inputs are valid",
        "--scope",
        "README.md",
        "--authority",
        "authorized",
    ];
    let second = [
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        other,
        "--intent",
        "continue an independent change",
        "--goal",
        "keep independent work moving",
        "--scope",
        "other.md",
        "--scope",
        "independent.md",
        "--authority",
        "authorized",
    ];
    for start in [&first[..], &second[..]] {
        assert_eq!(cockpit(&repo, start)["state"], "implementation_active");
    }
    for id in [wi, other] {
        let path = format!(".ai/work-items/active/{id}.contract.json");
        let report = cockpit(&repo, &["preflight", "--contract", &path]);
        assert!(
            matches!(report["state"].as_str(), Some("green" | "yellow")),
            "{report}"
        );
    }
    let mut first_prepared = first.to_vec();
    first_prepared.push("--prepare");
    let arguments = json!({"workItemId":wi,"intent":"complete an exact change","goal":"continue only when its inputs are valid","scope":["README.md"],"authority":"authorized","prepare":true});
    fs::write(repo.join("other.md"), "outside first Work Item\n").unwrap();
    git(&repo, &["add", "other.md"]);
    commit("block only the first Work Item");
    let initial = cockpit(&repo, &first_prepared);
    assert_eq!(initial["state"], "blocked", "{initial}");
    assert_eq!(initial["preflightIdle"]["remainingAutomaticRetries"], 1);
    commit("unrelated empty snapshot does not fix the blocker");
    let paused = prepared_start_mcp(&repo, arguments.clone());
    assert_eq!(
        paused["preflightIdle"]["state"], "paused_no_progress",
        "{paused}"
    );
    assert_eq!(paused["preflightIdle"]["remainingAutomaticRetries"], 0);
    assert_eq!(
        paused["preflightIdle"]["fingerprint"],
        initial["preflightIdle"]["fingerprint"]
    );
    assert_eq!(paused["nextActions"], json!(["refresh_status"]));
    assert_eq!(paused["statusRefresh"]["mcp"]["tool"], "work_item_status");
    assert!(paused["continuation"].is_null());
    let position = repo.join(format!(
        ".ai/locks/.cockpit-transactions/{wi}.prepared-preflight-idle.json"
    ));
    let history = fs::read(&position).unwrap();
    let stop = cockpit(&repo, &["work-item", "status", "--id", wi, "--json"]);
    assert_eq!(
        stop["actionExplanation"]["recommendedAction"], "resolve_blockers",
        "{stop}"
    );
    assert_eq!(
        stop["actionExplanation"]["admissionState"], "blocked",
        "{stop}"
    );
    let mcp_status = mcp_tool(&repo, "work_item_status", json!({"workItemId":wi}));
    assert_eq!(
        mcp_status["actionExplanation"], stop["actionExplanation"],
        "{mcp_status}"
    );
    assert_eq!(mcp_status["blockers"], stop["blockers"], "{mcp_status}");
    assert_eq!(fs::read(&position).unwrap(), history);
    let repeated = cockpit(&repo, &first_prepared);
    assert_eq!(repeated["preflightIdle"], paused["preflightIdle"]);
    assert!(repeated["continuation"].is_null());
    assert_eq!(fs::read(&position).unwrap(), history);
    let mut second_prepared = second.to_vec();
    second_prepared.push("--prepare");
    let independent = cockpit(&repo, &second_prepared);
    assert_eq!(independent["state"], "checkpointed", "{independent}");
    fs::write(repo.join("other.md"), "other\n").unwrap();
    git(&repo, &["add", "other.md"]);
    commit("resolve the actual blocker");
    let recovered = prepared_start_mcp(&repo, arguments);
    assert_eq!(recovered["state"], "checkpointed", "{recovered}");
    let summary: Value = serde_json::from_slice(
        &fs::read(repo.join(format!(".ai/work-items/active/{wi}.summary.json"))).unwrap(),
    )
    .unwrap();
    assert_eq!(summary["checkpointCount"], 1);
    assert!(!position.exists());
}
