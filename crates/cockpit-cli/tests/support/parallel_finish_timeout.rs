use std::{collections::BTreeMap, fs, path::Path, process::Command};

use serde_json::{Value, json};

fn invoke(root: &Path, args: &[&str], passed: bool) -> Value {
    let output = Command::new(crate::stable_fixture_cli::path())
        .args(args)
        .arg("--repo")
        .arg(root)
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert_eq!(
        output.status.success(),
        passed,
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{args:?}: {}", String::from_utf8_lossy(&output.stdout)))
}

fn git(root: &Path, args: &[&str]) {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn prepare(root: &Path, id: &str, controls_path: &Path) {
    let scope = format!("{id}.txt");
    invoke(
        root,
        &[
            "start",
            "--deliverable",
            "repository_work",
            "--id",
            id,
            "--intent",
            "synthetic linked Work Item",
            "--goal",
            "verify independent closeout",
            "--scope",
            &scope,
            "--authority",
            "authorized",
            "--acceptance",
            "A1: verification passed",
            "--required-evidence",
            "verification",
        ],
        true,
    );
    let contract = format!(".ai/work-items/active/{id}.contract.json");
    invoke(root, &["preflight", "--contract", &contract], true);
    invoke(root, &["checkpoint", "--id", id], true);
    fs::write(
        controls_path,
        serde_json::to_vec(&json!({
            "acceptanceEvidence": [{
                "acceptanceId": "A1",
                "evidence": [{"type":"test", "path":scope, "locator":"synthetic fixture",
                              "verification":"passed"}]
            }],
            "intentAlignment": {"state":"resolved", "evidence":[scope]}
        }))
        .unwrap(),
    )
    .unwrap();
    invoke(
        root,
        &[
            "work-item",
            "controls",
            "--id",
            id,
            "--input",
            controls_path.to_str().unwrap(),
        ],
        true,
    );
}

fn evidence(root: &Path, id: &str) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(root.join(".ai/evidence"))
        .unwrap()
        .map(Result::unwrap)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().unwrap();
            (name.starts_with(&format!("{id}.")) && entry.file_type().unwrap().is_file())
                .then(|| (name, fs::read(entry.path()).unwrap()))
        })
        .collect()
}

#[test]
fn timeout_custody_is_local_and_does_not_block_an_independent_archive() {
    let fixture = tempfile::tempdir().unwrap();
    let origin = fixture.path().join("origin");
    let a = fixture.path().join("a");
    let b = fixture.path().join("b");
    let first = "WI-TEST-A";
    let second = "WI-TEST-B";
    fs::create_dir_all(origin.join(".ai")).unwrap();
    git(&origin, &["init", "-q", "-b", "main"]);
    git(&origin, &["config", "user.name", "Test"]);
    git(&origin, &["config", "user.email", "test@example.invalid"]);
    git(&origin, &["config", "commit.gpgsign", "false"]);
    fs::write(origin.join(format!("{first}.txt")), b"A").unwrap();
    fs::write(origin.join(format!("{second}.txt")), b"B").unwrap();
    let policy = json!({"schemaVersion":1,"project":{"policyId":"parallel-finish-fixture","layer":"project","rules":[{
        "operation":"modify_source","approvalMode":"no_human_approval_for_low_risk","requiredEvidence":[],
        "verificationRequirement":{"schemaVersion":1,"requiredTier":"T0","requiredAssurance":"self_declared",
                                   "policyRefs":["parallel-finish-fixture"],"stageRefs":["task"],"gateRefs":[],
                                   "reason":"verify the bounded synthetic timeout","maxTimeoutSeconds":15}
    }]}});
    fs::write(
        origin.join(".ai/policy.json"),
        serde_json::to_vec(&policy).unwrap(),
    )
    .unwrap();
    git(&origin, &["add", "."]);
    git(&origin, &["commit", "-qm", "synthetic baseline"]);
    let primary = invoke(&origin, &["attach", "--non-interactive"], true);
    for (branch, path) in [("topic/a", &a), ("topic/b", &b)] {
        git(
            &origin,
            &[
                "worktree",
                "add",
                "-qb",
                branch,
                path.to_str().unwrap(),
                "main",
            ],
        );
        let attached = invoke(path, &["attach", "--non-interactive"], true);
        assert_eq!(attached["repositoryId"], primary["repositoryId"]);
    }
    prepare(&a, first, &fixture.path().join("controls-a.json"));
    prepare(&b, second, &fixture.path().join("controls-b.json"));

    let source = fixture.path().join("wait.rs");
    let waiter = fixture.path().join(if cfg!(windows) {
        "waiter.exe"
    } else {
        "waiter"
    });
    fs::write(
        &source,
        r#"fn main() {
    let marker = std::env::args_os().nth(1).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while !std::path::Path::new(&marker).exists() {
        if std::time::Instant::now() >= deadline { std::process::exit(17); }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}"#,
    )
    .unwrap();
    assert!(
        Command::new("rustc")
            .args(["--edition=2024", "-o"])
            .arg(&waiter)
            .arg(&source)
            .status()
            .unwrap()
            .success()
    );
    let release = fixture.path().join("release");
    let verify = [
        "verify",
        "--work-item",
        first,
        "--command",
        waiter.to_str().unwrap(),
        "--args",
        release.to_str().unwrap(),
        "--timeout-seconds",
        "1",
    ];
    let timed_out = invoke(&a, &verify, false);
    assert_eq!(timed_out["passed"], false);
    assert_eq!(timed_out["executionRecords"][0]["spawned"], true);
    assert_eq!(timed_out["executionRecords"][0]["timedOut"], true);
    let local = invoke(&a, &["work-item", "process-cleanup", "--id", first], true);
    let known_local_wait = cfg!(target_os = "linux");
    assert_eq!(
        local["state"],
        if known_local_wait {
            "direct_children_reaped"
        } else {
            "unknown"
        }
    );
    assert_eq!(local["descendantClosure"], "unknown");
    assert_eq!(local["ownersContacted"], 0);
    let originals = evidence(&a, first);
    assert!(!originals.is_empty());

    invoke(
        &b,
        &[
            "verify",
            "--work-item",
            second,
            "--command",
            "git",
            "--args=--version",
        ],
        true,
    );
    invoke(&b, &["finish", "--id", second], true);
    let archived_b = invoke(&b, &["archive", "--id", second], true);
    assert!(
        archived_b
            .to_string()
            .contains("Unrelated work can continue")
    );
    assert_eq!(evidence(&a, first), originals);
    let b_manifest = b.join(format!(".ai/work-items/archive/{second}.archive.json"));
    let b_bytes = fs::read(&b_manifest).unwrap();
    let portable_b = invoke(&b, &["work-item", "process-cleanup", "--id", second], true);
    assert_eq!(portable_b["evidenceScope"], "archived_local_observation");
    assert_eq!(portable_b["ownersContacted"], 0);
    assert_eq!(portable_b["descendantClosure"], "unknown");

    if !known_local_wait {
        assert_eq!(local["unresolvedCount"], 1);
        return;
    }
    fs::write(&release, b"resume").unwrap();
    let success = invoke(&a, &verify, true);
    assert_eq!(
        success["executionRecords"][0]["commandDigest"],
        timed_out["executionRecords"][0]["commandDigest"]
    );
    assert_eq!(success["executionRecords"][0]["timedOut"], false);
    let summary_path = a.join(format!(".ai/work-items/active/{first}.summary.json"));
    let summary_before: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert!(summary_before["verificationRecoveryReconciled"].is_null());
    fs::remove_file(&release).unwrap();
    let second_timeout = invoke(&a, &verify, false);
    assert_eq!(second_timeout["executionRecords"][0]["timedOut"], true);
    assert_eq!(fs::read(&b_manifest).unwrap(), b_bytes);
    fs::write(&release, b"resume again").unwrap();
    let second_success = invoke(&a, &verify, true);
    assert_eq!(second_success["executionRecords"][0]["timedOut"], false);
    let summary_after: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
    assert!(summary_after["verificationRecoveryReconciled"].is_null());
    invoke(&a, &["finish", "--id", first], true);
    let archived_a = invoke(&a, &["archive", "--id", first], true);
    assert!(archived_a.to_string().contains("Ask an authorized person"));
    let portable = invoke(&a, &["work-item", "process-cleanup", "--id", first], true);
    assert_eq!(portable["evidenceScope"], "archived_local_observation");
    assert_eq!(portable["ownersContacted"], 0);
    assert_eq!(portable["descendantClosure"], "unknown");
    let final_evidence = evidence(&a, first);
    for (name, bytes) in originals {
        assert_eq!(final_evidence.get(&name), Some(&bytes), "{name}");
    }
    assert_eq!(fs::read(b_manifest).unwrap(), b_bytes);
    let summary: Value = serde_json::from_slice(
        &fs::read(a.join(format!(".ai/work-items/archive/{first}.summary.json"))).unwrap(),
    )
    .unwrap();
    let entries = summary["processCleanup"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 4);
    let unique_ids = entries
        .iter()
        .map(|entry| entry["executionId"].as_str().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(unique_ids.len(), 4);
    assert_eq!(
        entries[0]["executionId"],
        local["entries"][0]["executionId"]
    );
}
