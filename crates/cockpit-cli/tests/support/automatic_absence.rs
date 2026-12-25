use super::{Command, fs};
use serde_json::{Value, json};
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

const OLD_WI: &str = "WI-LOCAL-LIFECYCLE";

fn receipts(repo: &Path) -> Vec<Vec<u8>> {
    let mut files: Vec<_> = fs::read_dir(repo.join(".ai/decisions"))
        .unwrap()
        .map(|item| item.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_str().unwrap();
            name.starts_with(&format!("{OLD_WI}.cleanup.")) && name.ends_with(".json")
        })
        .map(|path| fs::read(path).unwrap())
        .collect();
    files.sort();
    files
}

fn prepared_start(binary: &str, repo: &Path, id: &str, use_mcp: bool) -> Value {
    if !use_mcp {
        return super::run(
            binary,
            &[
                "start",
                "--deliverable",
                "repository_work",
                "--prepare",
                "--id",
                id,
                "--intent",
                "observe older cleanup during regular start",
                "--goal",
                "keep independent WI going",
                "--scope",
                "README.md",
                "--authority",
                "authorized",
            ],
            repo,
        );
    }
    let request = json!({
        "jsonrpc":"2.0", "id":1, "method":"tools/call",
        "params": {"name":"work_item_start","arguments":{"deliverable":"repository_work",
            "workItemId":id, "intent":"observe older cleanup during regular start",
            "goal":"keep independent WI going", "scope":["README.md"],
            "authority":"authorized", "prepare":true
        }}
    });
    let mut child = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(repo)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    writeln!(child.stdin.take().unwrap(), "{request}").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["result"]["isError"], false, "{response}");
    response["result"]["structuredContent"].clone()
}

pub(super) fn exercise(
    binary: &str,
    fixture: &Path,
    repository: &Path,
    old_worktree: &str,
    base: &str,
    route: (bool, Option<bool>),
    git: impl Fn(&Path, &[&str]) -> String,
) {
    let (was_squashed, use_mcp) = route;
    let _trace = super::case_step_trace::Scope::new("ordinary_cleanup", "case");
    let _ = writeln!(
        std::io::stderr().lock(),
        "COCKPIT_CLEANUP_ROUTE:squash={was_squashed}:mcp={use_mcp:?}"
    );
    super::case_step_trace::step("ordinary_cleanup", "remove_worktree", || {
        git(repository, &["worktree", "remove", old_worktree])
    });
    let branch_flag = if was_squashed { "-D" } else { "-d" };
    let Some(use_mcp) = use_mcp else {
        git(repository, &["branch", branch_flag, "task/ordinary"]);
        return;
    };
    let next = |step: u8| {
        let checkout = fixture.join(format!("independent-cleanup-{step}"));
        let branch = format!("independent-cleanup-{step}");
        git(
            repository,
            &[
                "worktree",
                "add",
                "-qb",
                &branch,
                checkout.to_str().unwrap(),
                base,
            ],
        );
        let id = format!("WI-CLEANUP-AUTOMATIC-{step}");
        let result = prepared_start(binary, &checkout, &id, use_mcp);
        assert_eq!(result["state"], "checkpointed", "{result:#}");
        result
    };
    let first = next(1);
    assert!(receipts(repository).is_empty(), "{first:#}");
    assert_eq!(
        git(repository, &["branch", "--list", "task/ordinary"]).trim(),
        "task/ordinary"
    );
    let publish_by = Instant::now() + Duration::from_secs(30);
    let publication = repository.join(".git/cockpit-cleanup-backfill-v1/published");
    let expected_head = git(repository, &["rev-parse", "HEAD"]);
    while !fs::read_to_string(&publication).is_ok_and(|data| data.contains(&expected_head)) {
        assert!(
            Instant::now() < publish_by,
            "product scheduler did not publish archive inventory"
        );
        std::thread::sleep(Duration::from_millis(30));
    }
    let reconcile = || {
        for _ in 0..20 {
            let output = super::case_step_trace::step("ordinary_cleanup", "observe", || {
                Command::new(binary)
                    .args(["__refresh-local-cleanup-discovery"])
                    .arg(repository)
                    .arg("--observe")
                    .env("COCKPIT_TEST_CLEANUP_OBSERVATION_TRACE", "1")
                    .output()
                    .unwrap()
            });
            for line in String::from_utf8_lossy(&output.stderr)
                .lines()
                .filter(|line| line.starts_with("COCKPIT_CLEANUP_TRACE:"))
            {
                let _ = writeln!(std::io::stderr().lock(), "{line}");
            }
            assert!(output.status.success(), "{output:?}");
            let report: Value = serde_json::from_slice(&output.stdout).unwrap();
            let local = report["items"]
                .as_array()
                .and_then(|items| items.iter().find(|item| item["workItemId"] == OLD_WI))
                .map(|item| &item["localObservationReason"]);
            let _ = writeln!(
                std::io::stderr().lock(),
                "COCKPIT_CLEANUP_OBSERVATION:state={}:reason={}:local={local:?}",
                report["state"],
                report["reason"]
            );
            if report["state"] != "already_checking" {
                return json!({ "cleanupRecheck": report });
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("cleanup worker did not release its repository lock");
    };
    let reason = |report: &Value, expected: &str| {
        let item = report["cleanupRecheck"]["items"]
            .as_array()
            .and_then(|items| items.iter().find(|item| item["workItemId"] == OLD_WI));
        assert_eq!(
            item.map(|item| &item["localObservationReason"]),
            Some(&json!(expected)),
            "{report:#}"
        );
        let explanation = &item.unwrap()["localObservationReasonText"];
        for language in ["zh", "ja", "en"] {
            assert!(
                explanation[language]
                    .as_str()
                    .is_some_and(|text| !text.is_empty()),
                "{report:#}"
            );
        }
        assert!(receipts(repository).is_empty(), "{report:#}");
    };
    let observe = |first_step: u8, expected: &str| {
        for step in first_step..first_step + 3 {
            let _ = writeln!(
                std::io::stderr().lock(),
                "COCKPIT_CLEANUP_EXPECTED:step={step}:reason={expected}"
            );
            let result = reconcile();
            let exhausted = result["cleanupRecheck"]["reason"]
                == "cleanup_observation_budget_exhausted"
                || result["cleanupRecheck"]["items"]
                    .as_array()
                    .is_some_and(|items| {
                        items.iter().any(|item| {
                            item["workItemId"] == OLD_WI
                                && item["localObservationReason"]
                                    == "ordinary_cleanup_observation_budget_exhausted"
                        })
                    });
            assert!(receipts(repository).is_empty(), "{result:#}");
            if !exhausted || step == first_step + 2 {
                reason(&result, expected);
                return;
            }
        }
    };
    let unrelated_start = next(9);
    assert!(
        unrelated_start.get("cleanupRecheck").is_none(),
        "prepared start returned synchronous cleanup evidence for an unrelated Work Item: {unrelated_start:#}"
    );
    observe(10, "ordinary_cleanup_resources_still_present");
    let old_branch = git(repository, &["rev-parse", "refs/heads/task/ordinary"]);
    assert!(old_branch.len() >= 40);
    fs::create_dir(old_worktree).unwrap();
    observe(20, "ordinary_cleanup_identity_unconfirmed");
    assert_eq!(
        git(repository, &["rev-parse", "refs/heads/task/ordinary"]),
        old_branch
    );
    assert!(Path::new(old_worktree).is_dir());
    fs::remove_dir(old_worktree).unwrap();

    git(repository, &["branch", branch_flag, "task/ordinary"]);
    let lock_file = repository.join(format!(".ai/locks/{OLD_WI}.lifecycle.lock"));
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_file)
        .unwrap();
    lock.lock().unwrap();
    let mut contended = reconcile();
    for _ in [41, 42] {
        if contended["cleanupRecheck"]["reason"] != "cleanup_observation_budget_exhausted" {
            break;
        }
        contended = reconcile();
    }
    let candidate_lock_busy =
        contended["cleanupRecheck"]["items"]
            .as_array()
            .is_some_and(|items| {
                items.iter().any(|item| {
                    item["workItemId"] == OLD_WI
                        && item["localObservationReason"] == "ordinary_cleanup_writer_busy"
                })
            });
    assert!(
        contended["cleanupRecheck"]["reason"] == "candidate_observation_deferred"
            || candidate_lock_busy,
        "{contended:#}"
    );
    assert!(receipts(repository).is_empty());
    lock.unlock().unwrap();

    #[cfg(unix)]
    {
        let decisions = repository.join(".ai/decisions");
        let original = fs::metadata(&decisions).unwrap().permissions();
        let mut no_write = original.clone();
        no_write.set_readonly(true);
        fs::set_permissions(&decisions, no_write).unwrap();
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            observe(30, "ordinary_cleanup_receipt_not_recorded");
        }));
        fs::set_permissions(&decisions, original).unwrap();
        if let Err(error) = result {
            std::panic::resume_unwind(error);
        }
    }
    let draft_stem = repository
        .join(".ai/decisions")
        .join(format!("{OLD_WI}.cleanup.000001.{}", "a".repeat(64)));
    let drafts = [
        draft_stem.with_file_name(format!(
            "{}.json.receipt-tmp-123-0",
            draft_stem.file_name().unwrap().to_string_lossy()
        )),
        draft_stem.with_file_name(format!(
            "{}.tmp-123-1",
            draft_stem.file_name().unwrap().to_string_lossy()
        )),
    ];
    for draft in &drafts {
        fs::write(draft, b"interrupted before receipt publication").unwrap();
    }
    let started = next(6);
    assert!(started.get("cleanupRecheck").is_none(), "{started:#}");
    let worker_deadline = Instant::now() + Duration::from_secs(30);
    let evidence = loop {
        let evidence = receipts(repository);
        if !evidence.is_empty() {
            break evidence;
        }
        assert!(
            Instant::now() < worker_deadline,
            "checkpoint returned but its scheduled cleanup worker never published a receipt"
        );
        std::thread::sleep(Duration::from_millis(30));
    };
    assert_eq!(evidence.len(), 1);
    let receipt: Value = serde_json::from_slice(&evidence[0]).unwrap();
    assert_eq!(receipt["result"]["state"], "verified");
    assert_eq!(receipt["observationOrigin"], "observed_already_absent");
    assert_eq!(
        receipt["observation"],
        json!({"branch":"removed","worktree":"removed"})
    );
    next(7);
    assert_eq!(receipts(repository), evidence);
    for draft in &drafts {
        assert_eq!(
            fs::read(draft).unwrap(),
            b"interrupted before receipt publication"
        );
    }
    assert!(fixture.join("independent-cleanup-1").exists());
}

pub(super) fn existing_explicit_unchanged(
    binary: &str,
    fixture: &Path,
    repository: &Path,
    git: impl Fn(&Path, &[&str]) -> String,
) {
    let before = receipts(repository);
    let current: Value = serde_json::from_slice(before.last().unwrap()).unwrap();
    assert_eq!(current["result"]["state"], "verified");
    assert!(current.get("observationOrigin").is_none());
    let checkout = fixture.join("after-explicit-cleanup");
    git(
        repository,
        &[
            "worktree",
            "add",
            "-qb",
            "after-explicit-cleanup",
            checkout.to_str().unwrap(),
            "trunk",
        ],
    );
    let result = prepared_start(binary, &checkout, "WI-AFTER-EXPLICIT-CLEANUP", true);
    assert_eq!(result["state"], "checkpointed", "{result:#}");
    assert_eq!(
        receipts(repository),
        before,
        "ordinary auto observation cannot relabel earlier explicit deletion"
    );
}
