use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const A: &str = "WI-PARALLEL-A";
const B: &str = "WI-PARALLEL-B";
const SHARED_HEAD_REF: &str = "codex/parallel-shared";
const SHARED_PR: &str = "https://github.com/example/repo/pull/14";
const SEPARATE_HEAD_REF: &str = "codex/parallel-b";
const SEPARATE_PR: &str = "https://github.com/example/repo/pull/140";

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn resolve(repo: &Path, head: &str, branch: &str, url: &str) -> (Output, Value) {
    let receipt = repo.join("target/quality-selection.json");
    let output = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .args(["__resolve-work-item", "--repo"])
        .arg(repo)
        .args([
            "--event",
            "pull_request",
            "--head",
            head,
            "--pr-head-ref",
            branch,
            "--pr-url",
            url,
            "--output",
        ])
        .arg(&receipt)
        .output()
        .unwrap();
    let report = serde_json::from_slice(&fs::read(receipt).unwrap()).unwrap();
    (output, report)
}

fn contract(repo: &Path, id: &str, scope: &str, base: &str, branch: &str, url: &str) -> Vec<u8> {
    let bytes = serde_json::to_vec(&json!({
        "workItemId": id,
        "state": "implementation_active",
        "repositoryId": "fixture-repository",
        "baseRevision": base,
        "resourceContext": {"branch":branch,"pullRequest":url},
        "scope":[scope]
    }))
    .unwrap();
    fs::write(
        repo.join(format!(".ai/work-items/active/{id}.contract.json")),
        &bytes,
    )
    .unwrap();
    bytes
}

#[test]
fn same_pr_conflict_requires_human_and_keeps_distinct_contracts() {
    let temp = tempfile::tempdir().unwrap();
    let repo = temp.path();
    git(repo, &["init", "-q", "-b", "main"]);
    git(repo, &["config", "user.name", "Parallel fixture"]);
    git(repo, &["config", "user.email", "fixture@example.invalid"]);
    git(repo, &["commit", "-qm", "base", "--allow-empty"]);
    let base = git(repo, &["rev-parse", "HEAD"]);
    git(repo, &["commit", "-qm", "candidate", "--allow-empty"]);
    let head = git(repo, &["rev-parse", "HEAD"]);
    fs::create_dir_all(repo.join(".ai/work-items/active")).unwrap();
    fs::write(
        repo.join(".ai/agent-interface.json"),
        br#"{"repositoryId":"fixture-repository"}"#,
    )
    .unwrap();
    fs::create_dir_all(repo.join("tests/ci")).unwrap();
    fs::write(
        repo.join("tests/ci/repository_gate_manifest.json"),
        include_bytes!("../../../tests/ci/repository_gate_manifest.json"),
    )
    .unwrap();
    let original_a = contract(repo, A, "src/a/**", &base, SHARED_HEAD_REF, SHARED_PR);
    let original_b = contract(repo, B, "src/b/**", &base, SHARED_HEAD_REF, SHARED_PR);
    let (blocked, report) = resolve(repo, &head, SHARED_HEAD_REF, SHARED_PR);
    assert_eq!(blocked.status.code(), Some(2));
    assert_eq!(report["humanDecisionRequired"], true);
    assert_eq!(report["conflictingWorkItemIds"], json!([A, B]));
    assert_eq!(
        report["nextAction"],
        "prepare_separately_authorized_candidates"
    );
    assert_eq!(report["automaticRetry"], false);
    assert_eq!(report["automaticRebind"], false);
    assert_eq!(report["prHeadRef"], SHARED_HEAD_REF);
    assert_eq!(report["prUrl"], SHARED_PR);
    let instructions = report["remediation"].as_str().unwrap();
    assert!(instructions.contains("keep each Work Item's existing authorization"));
    assert!(String::from_utf8_lossy(&blocked.stderr).contains(instructions));
    let github_output = repo.join("target/receiver-output");
    fs::write(&github_output, "").unwrap();
    let consume = |head: &str| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .arg("__ci-quality-route")
            .env("GITHUB_WORKSPACE", repo)
            .env("GITHUB_EVENT_NAME", "pull_request")
            .env("ROUTE_BASE_REVISION", &base)
            .env("ROUTE_HEAD_REVISION", head)
            .env("GITHUB_OUTPUT", &github_output)
            .output()
            .unwrap()
    };
    let consumer = consume(&head);
    assert!(!consumer.status.success(), "{consumer:?}");
    let diagnostic = String::from_utf8_lossy(&consumer.stderr);
    assert!(
        diagnostic.contains("work_item_contract_ambiguous")
            && diagnostic.contains(B)
            && diagnostic.contains(instructions),
        "{diagnostic}"
    );
    let report_path = repo.join("target/quality-selection.json");
    for rejected in [
        json!([A, A]),
        json!([B, A]),
        json!(["WI-!", B]),
        json!([A, 2]),
        json!([A]),
    ] {
        let mut altered = report.clone();
        altered["conflictingWorkItemIds"] = rejected;
        fs::write(&report_path, serde_json::to_vec(&altered).unwrap()).unwrap();
        let rejected = consume(&head);
        assert!(!rejected.status.success());
        assert!(!String::from_utf8_lossy(&rejected.stderr).contains(instructions));
    }
    for (key, value) in [
        ("schemaVersion", json!("1")),
        ("failureCode", json!("other")),
        ("automaticRetry", json!(true)),
        ("automaticRebind", json!(true)),
    ] {
        let mut altered = report.clone();
        altered[key] = value;
        fs::write(&report_path, serde_json::to_vec(&altered).unwrap()).unwrap();
        let rejected = consume(&head);
        assert!(!rejected.status.success());
        assert!(!String::from_utf8_lossy(&rejected.stderr).contains(instructions));
    }
    fs::write(&report_path, serde_json::to_vec(&report).unwrap()).unwrap();
    let stale = consume(&base);
    assert!(!stale.status.success(), "{stale:?}");
    assert!(
        !String::from_utf8_lossy(&stale.stderr).contains(instructions),
        "{stale:?}"
    );
    assert_eq!(fs::read_to_string(&github_output).unwrap(), "");
    assert!(!repo.join("target/quality-route.json").is_file());
    let a_path = repo.join(format!(".ai/work-items/active/{A}.contract.json"));
    let b_path = repo.join(format!(".ai/work-items/active/{B}.contract.json"));
    assert_eq!(fs::read(&a_path).unwrap(), original_a);
    assert_eq!(fs::read(&b_path).unwrap(), original_b);
    let separated_b = contract(repo, B, "src/b/**", &base, SEPARATE_HEAD_REF, SEPARATE_PR);
    for (id, branch, pr) in [
        (A, SHARED_HEAD_REF, SHARED_PR),
        (B, SEPARATE_HEAD_REF, SEPARATE_PR),
    ] {
        let (accepted, own) = resolve(repo, &head, branch, pr);
        assert!(accepted.status.success(), "{accepted:?}");
        assert_eq!(own["state"], "ready");
        assert_eq!(own["workItemId"], id);
        assert!(own.get("humanDecisionRequired").is_none());
    }
    assert_eq!(fs::read(a_path).unwrap(), original_a);
    assert_eq!(fs::read(b_path).unwrap(), separated_b);
}
