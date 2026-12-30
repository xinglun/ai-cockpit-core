#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;

use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static NEXT_REPOSITORY_ID: AtomicU64 = AtomicU64::new(0);

fn plan(binary: &str, repo: &std::path::Path, work_item_id: &str) {
    let context = tempfile::NamedTempFile::new().expect("resource context");
    fs::write(
        context.path(),
        serde_json::to_vec_pretty(&serde_json::json!({
            "branch": format!("feature/{work_item_id}"),
            "worktree": repo,
            "baseBranch": "main",
            "baseRemote": "origin",
            "provider": "github",
            "pullRequest": format!("https://github.com/example/ai-cockpit/pull/{work_item_id}")
        }))
        .expect("context JSON"),
    )
    .expect("write context");
    let output = Command::new(binary)
        .args([
            "work-item",
            "finalize-plan",
            "--id",
            work_item_id,
            "--input",
        ])
        .arg(context.path())
        .args(["--repo"])
        .arg(repo)
        .output()
        .expect("finalize plan");
    assert!(
        output.status.success(),
        "finalize plan stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn knowledge_query_projects_archived_work_item_records_deterministically() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let sequence = NEXT_REPOSITORY_ID.fetch_add(1, Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "cockpit-knowledge-cli-{}-{suffix}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory).expect("directory");
    Command::new("git")
        .args(["init", "-q"])
        .current_dir(&directory)
        .status()
        .expect("git init");
    for (key, value) in [
        ("user.email", "test@example.invalid"),
        ("user.name", "Test"),
    ] {
        assert!(
            Command::new("git")
                .args(["config", key, value])
                .current_dir(&directory)
                .status()
                .expect("git config")
                .success()
        );
    }
    fs::write(directory.join("README.md"), "fixture baseline\n").expect("baseline README");
    assert!(
        Command::new("git")
            .args(["add", "README.md"])
            .current_dir(&directory)
            .status()
            .expect("git add baseline")
            .success()
    );
    assert!(
        Command::new("git")
            .args(["commit", "-qm", "fixture baseline"])
            .current_dir(&directory)
            .status()
            .expect("git commit baseline")
            .success()
    );
    let runtime_fixture = tempfile::tempdir().expect("private knowledge Runtime directory");
    let pinned = pinned_fixture_cli::pin_fixture_cli(runtime_fixture.path());
    let binary = pinned.as_str();
    let attach = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&directory)
        .output()
        .expect("attach");
    assert!(attach.status.success());
    let knowledge_dir = directory.join(".ai/knowledge");
    assert!(knowledge_dir.is_dir());
    assert_eq!(
        fs::read_dir(&knowledge_dir).expect("knowledge dir").count(),
        0
    );
    let attach_again = Command::new(binary)
        .args(["attach", "--repo"])
        .arg(&directory)
        .output()
        .expect("idempotent attach");
    assert!(attach_again.status.success());
    assert_eq!(
        fs::read_dir(&knowledge_dir).expect("knowledge dir").count(),
        0
    );
    let start = Command::new(binary)
        .args(["start", "--deliverable", "repository_work", "--repo"])
        .arg(&directory)
        .args([
            "--id",
            "WI-K",
            "--intent",
            "orders projection",
            "--goal",
            "query",
            "--scope",
            ".ai/knowledge/**",
            "--out-of-scope",
            "target/**",
            "--acceptance",
            "query passes",
            "--verification",
            "true",
            "--authority",
            "authorized",
        ])
        .output()
        .expect("start");
    assert!(
        start.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&start.stderr)
    );
    let contract: serde_json::Value = serde_json::from_slice(
        &fs::read(directory.join(".ai/work-items/active/WI-K.contract.json"))
            .expect("active Contract"),
    )
    .expect("Contract JSON");
    let declarations = contract["verification"]
        .as_array()
        .expect("Contract verification declarations");
    assert_eq!(declarations.len(), 1);
    let declaration = &declarations[0];
    assert_eq!(
        declaration
            .as_str()
            .or_else(|| declaration["check"].as_str()),
        Some("true")
    );
    plan(binary, &directory, "WI-K");
    let preflight = Command::new(binary)
        .args(["preflight", "--repo"])
        .arg(&directory)
        .args(["--contract", ".ai/work-items/active/WI-K.contract.json"])
        .output()
        .expect("preflight");
    assert!(preflight.status.success());
    let checkpoint = Command::new(binary)
        .args(["checkpoint", "--repo"])
        .arg(&directory)
        .args(["--id", "WI-K"])
        .output()
        .expect("checkpoint");
    assert!(
        checkpoint.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&checkpoint.stderr)
    );
    let verify = Command::new(binary)
        .args(["verify", "--repo"])
        .arg(&directory)
        .args(["--work-item", "WI-K", "--command", "true"])
        .output()
        .expect("verify");
    assert!(
        verify.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&verify.stderr)
    );
    let evidence_path = directory.join(".ai/evidence/WI-K.verification.json");
    let evidence_bytes = fs::read(&evidence_path).expect("persisted verification evidence");
    let evidence: serde_json::Value =
        serde_json::from_slice(&evidence_bytes).expect("verification evidence JSON");
    assert_eq!(evidence["workItemId"], "WI-K");
    let receipt = evidence
        .get("receipt")
        .filter(|receipt| !receipt.is_null())
        .expect("persisted verification receipt");
    let receipt_digest = cockpit_protocol::digest_json(receipt).expect("receipt digest");
    assert_eq!(evidence["receiptDigest"], receipt_digest.to_string());
    let evidence_digest = cockpit_protocol::digest_json(&evidence).expect("evidence digest");
    for args in [
        vec!["finish", "--id", "WI-K"],
        vec!["archive", "--id", "WI-K"],
    ] {
        let mut command = Command::new(binary);
        command.args(&args).args(["--repo"]).arg(&directory);
        let output = command.output().expect("lifecycle");
        assert!(
            output.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    assert!(!knowledge_dir.join("index.json").exists());
    let manifest_path = directory.join(".ai/work-items/archive/WI-K.archive.json");
    let archive_before = fs::read(&manifest_path).unwrap();
    let archived_evidence_bytes = fs::read(&evidence_path).expect("archived verification evidence");
    assert_eq!(archived_evidence_bytes, evidence_bytes);
    let archived_evidence: serde_json::Value =
        serde_json::from_slice(&archived_evidence_bytes).expect("archived evidence JSON");
    assert_eq!(&archived_evidence["receipt"], receipt);
    let archived_outcome: serde_json::Value = serde_json::from_slice(
        &fs::read(directory.join(".ai/work-items/archive/WI-K.outcome.json"))
            .expect("archived Outcome"),
    )
    .expect("archived Outcome JSON");
    assert_eq!(
        archived_outcome["evidenceDigest"],
        evidence_digest.to_string()
    );
    let experience = |args: &[&str]| {
        Command::new(binary)
            .args(["knowledge", "query", "--repo"])
            .arg(&directory)
            .args(args)
            .output()
            .unwrap()
    };
    let opted_in = experience(&["--experience", "--work-item-id", "WI-K"]);
    assert!(
        opted_in.status.success(),
        "{}",
        String::from_utf8_lossy(&opted_in.stderr)
    );
    let facts: serde_json::Value = serde_json::from_slice(&opted_in.stdout).unwrap();
    assert_eq!(facts["records"][0]["workItemId"], "WI-K");
    assert_eq!(facts["records"][0]["archiveDisposition"], "archived");
    assert!(facts["records"][0]["historicalVerification"].is_object());
    assert_eq!(
        facts["records"][0]["historicalVerification"]["coverage"],
        "recorded_execution_only"
    );
    assert!(!experience(&["--experience", "--v2"]).status.success());
    assert_eq!(fs::read(&manifest_path).unwrap(), archive_before);
    assert_eq!(fs::read(&evidence_path).unwrap(), evidence_bytes);
    assert_eq!(fs::read_dir(&knowledge_dir).unwrap().count(), 0);
    let output = Command::new(binary)
        .args(["knowledge", "query", "--repo"])
        .arg(&directory)
        .args(["--state", "archived"])
        .output()
        .expect("query");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(json["matchCount"], 1);
    assert_eq!(json["projection"]["path"], ".ai/knowledge/index.json");
    assert_eq!(json["projection"]["materialization"], "created");
    assert_eq!(
        json["projection"]["writeBoundary"],
        "repository-local-derived"
    );
    assert_eq!(json["projection"]["authority"], "none");
    assert!(knowledge_dir.join("index.json").is_file());

    let repeated = Command::new(binary)
        .args(["knowledge", "query", "--repo"])
        .arg(&directory)
        .args(["--state", "archived"])
        .output()
        .expect("repeated query");
    assert!(repeated.status.success());
    let repeated_json: serde_json::Value =
        serde_json::from_slice(&repeated.stdout).expect("repeated JSON");
    assert_eq!(repeated_json["projection"]["materialization"], "reused");
    assert_eq!(repeated_json["schemaVersion"], json["schemaVersion"]);
    assert_eq!(repeated_json["matchCount"], json["matchCount"]);
    assert_eq!(repeated_json["results"], json["results"]);
    assert_eq!(repeated_json["results"][0]["workItemId"], "WI-K");
    assert_eq!(
        repeated_json["metrics"]["knowledgeQuery"]["candidateRecordAccessCount"],
        1
    );

    let v2 = Command::new(binary)
        .args(["knowledge", "query", "--repo"])
        .arg(&directory)
        .args(["--v2", "--work-item-id", "WI-K"])
        .output()
        .expect("v2 query");
    assert!(v2.status.success());
    let v2_json: serde_json::Value = serde_json::from_slice(&v2.stdout).expect("v2 JSON");
    assert_eq!(v2_json["schemaVersion"], 2);
    assert_eq!(v2_json["projection"]["path"], ".ai/knowledge/index.v2.json");
    assert_eq!(v2_json["projection"]["materialization"], "created");
    assert_eq!(
        v2_json["projection"]["writeBoundary"],
        "repository-local-derived"
    );
    assert_eq!(v2_json["projection"]["authority"], "none");
    assert!(knowledge_dir.join("index.v2.json").is_file());
    fs::remove_dir_all(directory).expect("cleanup");
}

#[test]
fn cli_kickoff_recommends_knowledge_once_without_querying() {
    for prepare in [true, false] {
        assert_cli_kickoff(prepare);
    }
}

fn assert_cli_kickoff(prepare: bool) {
    let root = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(root.path())
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "--allow-empty",
        "-qm",
        "baseline",
    ]);
    let runtime_fixture = tempfile::tempdir().expect("private kickoff Runtime directory");
    let binary = pinned_fixture_cli::pin_fixture_cli(runtime_fixture.path());
    let cli = |args: &[&str]| {
        Command::new(&binary)
            .args(args)
            .arg("--repo")
            .arg(root.path())
            .output()
            .unwrap()
    };
    assert!(cli(&["attach"]).status.success());
    let index = root.path().join(".ai/knowledge/index.json");
    fs::write(&index, "invalid but irrelevant").unwrap();
    let mut args = vec![
        "start",
        "--deliverable",
        "repository_work",
        "--id",
        "WI-KNOWLEDGE-KICKOFF",
        "--intent",
        "履歴参照",
        "--goal",
        "同じリポジトリの履歴を確認",
        "--scope",
        "src/api.py,packages/web/index.ts,Makefile",
        "--authority",
        "authorized",
        "--verification",
        "cargo test",
    ];
    if prepare {
        args.push("--prepare");
    }
    let result = cli(&args);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let json: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(
        json["state"],
        if prepare {
            "checkpointed"
        } else {
            "implementation_active"
        }
    );
    let start = if prepare { &json["start"] } else { &json };
    let hint = &start["startAdvisory"]["executionChecklist"]["knowledgeRecommendation"];
    assert_eq!(hint["priority"], "strong_recommendation");
    assert_eq!(hint["contextWorkItemId"], "WI-KNOWLEDGE-KICKOFF");
    assert_eq!(
        hint["initialQuery"]["mcp"]["arguments"]["contextWorkItemId"],
        "WI-KNOWLEDGE-KICKOFF"
    );
    assert!(
        hint["initialQuery"]["cli"]["argv"]
            .as_array()
            .unwrap()
            .windows(2)
            .any(|args| args == ["--context-work-item", "WI-KNOWLEDGE-KICKOFF"])
    );
    assert_eq!(hint["queryRequired"], false);
    assert_eq!(hint["widerFallbackLimit"], 1);
    assert_eq!(
        String::from_utf8_lossy(&result.stdout)
            .matches("\"knowledgeRecommendation\"")
            .count(),
        1
    );
    assert!(hint.get("widerQueryIfConfirmedEmpty").is_some());
    assert!(hint.get("widerQueryIfEmpty").is_none());
    assert_eq!(fs::read_to_string(index).unwrap(), "invalid but irrelevant");
    let focused = cli(&[
        "knowledge",
        "query",
        "--experience",
        "--context-work-item",
        "WI-KNOWLEDGE-KICKOFF",
    ]);
    assert!(
        focused.status.success(),
        "{}",
        String::from_utf8_lossy(&focused.stderr)
    );
    let facts: serde_json::Value = serde_json::from_slice(&focused.stdout).unwrap();
    assert_eq!(facts["contextWorkItemId"], "WI-KNOWLEDGE-KICKOFF");
    assert!(facts["contextContractDigest"].is_string());
    assert_eq!(facts["coverage"]["state"], "complete");
    if prepare {
        let amendment = tempfile::NamedTempFile::new().unwrap();
        fs::write(
            amendment.path(),
            br#"{"scopeAppend":["packages/new/readme.md"]}"#,
        )
        .unwrap();
        let response = cli(&[
            "work-item",
            "amend",
            "--id",
            "WI-KNOWLEDGE-KICKOFF",
            "--input",
            amendment.path().to_str().unwrap(),
            "--reason",
            "fixture pending scope",
        ]);
        assert!(
            response.status.success(),
            "{}",
            String::from_utf8_lossy(&response.stderr)
        );
        let response: serde_json::Value = serde_json::from_slice(&response.stdout).unwrap();
        assert_eq!(response["policyReviewRequired"], true);
        let pending = cli(&[
            "knowledge",
            "query",
            "--experience",
            "--context-work-item",
            "WI-KNOWLEDGE-KICKOFF",
        ]);
        assert!(
            pending.status.success(),
            "{}",
            String::from_utf8_lossy(&pending.stderr)
        );
        let pending: serde_json::Value = serde_json::from_slice(&pending.stdout).unwrap();
        assert_eq!(pending["coverage"]["state"], "partial");
        assert!(pending.get("contextContractDigest").is_none());
        let current = cli(&[
            "preflight",
            "--contract",
            ".ai/work-items/active/WI-KNOWLEDGE-KICKOFF.contract.json",
        ]);
        assert!(
            current.status.success(),
            "{}",
            String::from_utf8_lossy(&current.stderr)
        );
        let current: serde_json::Value = serde_json::from_slice(&current.stdout).unwrap();
        assert_eq!(
            current["humanDecisionRequest"]["status"],
            "needs_human_confirmation"
        );
        assert!(
            current["executionChecklist"]
                .get("knowledgeRecommendation")
                .is_none()
        );
        let summary: serde_json::Value = serde_json::from_slice(
            &fs::read(
                root.path()
                    .join(".ai/work-items/active/WI-KNOWLEDGE-KICKOFF.summary.json"),
            )
            .unwrap(),
        )
        .unwrap();
        let evidence = tempfile::NamedTempFile::new().unwrap();
        fs::write(evidence.path(), serde_json::to_vec(&serde_json::json!({
            "decisionEvidence": {
                "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
                "workItemId": "WI-KNOWLEDGE-KICKOFF", "repositoryId": summary["repositoryId"],
                "contractDigest": summary["preflightContractDigest"],
                "preflightDecisionDigest": summary["preflightDecisionDigest"],
                "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"],
                "recordedAt": "2026-01-01T00:00:00Z", "recordedBy": "human:Fixture",
                "reason": "synthetic approval for CLI regression"
            }
        })).unwrap()).unwrap();
        let accept = || {
            cli(&[
                "work-item",
                "controls",
                "--id",
                "WI-KNOWLEDGE-KICKOFF",
                "--input",
                evidence.path().to_str().unwrap(),
            ])
        };
        let accepted = accept();
        assert!(
            accepted.status.success(),
            "{}",
            String::from_utf8_lossy(&accepted.stderr)
        );
        let accepted: serde_json::Value = serde_json::from_slice(&accepted.stdout).unwrap();
        let notice = &accepted["knowledgeRecommendation"];
        assert_eq!(
            notice["contextWorkItemId"], "WI-KNOWLEDGE-KICKOFF",
            "{accepted:#}"
        );
        assert!(notice["scopeTransitionId"].is_string());
        assert_eq!(notice["queryRequired"], false);
        let replay = accept();
        if replay.status.success() {
            let replay: serde_json::Value = serde_json::from_slice(&replay.stdout).unwrap();
            assert!(replay.get("knowledgeRecommendation").is_none());
        }
        let queried = cli(&[
            "knowledge",
            "query",
            "--experience",
            "--context-work-item",
            "WI-KNOWLEDGE-KICKOFF",
        ]);
        assert!(
            queried.status.success(),
            "{}",
            String::from_utf8_lossy(&queried.stderr)
        );
        let queried: serde_json::Value = serde_json::from_slice(&queried.stdout).unwrap();
        assert_eq!(queried["coverage"]["state"], "complete", "{queried:#}");
        assert_eq!(
            queried["contextContractDigest"],
            summary["preflightContractDigest"]
        );
    }

    assert!(
        !cli(&[
            "knowledge",
            "query",
            "--context-work-item",
            "WI-KNOWLEDGE-KICKOFF"
        ])
        .status
        .success()
    );
    assert!(
        !cli(&[
            "knowledge",
            "query",
            "--experience",
            "--component",
            "example"
        ])
        .status
        .success()
    );
}
