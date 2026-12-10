use super::*;
use serde_json::json;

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
    let status = cockpit(&repo, &["work-item", "status", "--id", wi, "--json"]);
    assert_eq!(status["workItemId"], wi);
    let binary = fs::read(env!("CARGO_BIN_EXE_ai-cockpit")).unwrap();
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        runtime_digest: cockpit_core::Digest::sha256_bytes(&binary),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
    };
    let response = cockpit_mcp::handle_request_for_repo(
        &json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{
            "name":"work_item_start","arguments":{
                "workItemId":wi,"intent":"prepare an exact WI",
                "goal":"stop repeating an unchanged checkpoint","scope":["README.md"],
                "authority":"authorized","prepare":true
            }
        }}),
        &repo,
        &runtime,
    );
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
}
