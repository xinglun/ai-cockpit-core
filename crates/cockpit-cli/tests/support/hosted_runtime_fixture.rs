use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{self, Command},
};

fn fail(code: i32, message: &str) -> ! {
    eprintln!("{message}");
    process::exit(code);
}

fn json_file(path: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn option<'a>(args: &'a [String], name: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map(|pair| pair[1].as_str())
}

fn digest(bytes: &[u8]) -> String {
    format!("sha256:{:x}", Sha256::digest(bytes))
}

fn head(repository: &Path) -> String {
    let result = Command::new("git")
        .arg("-C")
        .arg(repository)
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    assert!(result.status.success(), "{result:?}");
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

fn contract_digest(repository: &Path, work_item: &str) -> String {
    let contract =
        json_file(repository.join(format!(".ai/work-items/active/{work_item}.contract.json")));
    digest(&serde_json::to_vec(&contract).unwrap())
}

fn orchestrate(args: &[String], mode: &str) {
    let first = args.first().map(String::as_str);
    let second = args.get(1).map(String::as_str);
    if matches!(
        first,
        Some(
            "__hosted-worktree-prepare"
                | "__hosted-worktree-cleanup"
                | "__hosted-runtime-command"
                | "__hosted-runtime-artifacts"
        )
    ) {
        let status = Command::new(env::var_os("AI_COCKPIT_NATIVE_BIN").unwrap())
            .args(args)
            .status()
            .unwrap();
        process::exit(status.code().unwrap_or(1));
    }
    let mut log = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(env::var_os("FAKE_CALL_LOG").unwrap())
        .unwrap();
    writeln!(log, "{}", json!(args)).unwrap();
    if matches!(first, Some("preflight" | "verify")) {
        let caller = env::var("EXPECTED_TASK_CALLER").unwrap();
        if option(args, "--task-caller") != Some(caller.as_str()) {
            fail(91, "synthetic caller was not forwarded unchanged");
        }
        if mode == "caller-mismatch" && first == Some("preflight") {
            let caller = json_file(caller);
            if caller["actor"] != "agent:fixture"
                || caller["authoritySource"] != "fixture:explicit-owner"
            {
                fail(1, "task_authorization_caller_mismatch");
            }
        }
    }
    let repository_id = format!("sha256:{}", "2".repeat(64));
    let snapshot_digest = format!("sha256:{}", "4".repeat(64));
    match (first, second) {
        (Some("work-item"), Some("status")) => {
            let count_path = PathBuf::from(env::var_os("FAKE_STATUS_COUNT").unwrap());
            let count = if count_path.exists() {
                fs::read_to_string(&count_path)
                    .unwrap()
                    .parse::<usize>()
                    .unwrap()
            } else {
                0
            } + 1;
            fs::write(count_path, count.to_string()).unwrap();
            let repository = Path::new(option(args, "--repo").unwrap());
            let work_item = option(args, "--id").unwrap();
            let actions: &[&str] = match count {
                ..=2 => &["run_preflight"],
                3 => &["run_verification"],
                _ => &[],
            };
            let mut status = json!({
                "workItemId": work_item, "repositoryId": repository_id, "baseCommit": head(repository),
                "sourceDigests": {"contract": contract_digest(repository, work_item), "repositorySnapshot": snapshot_digest},
                "safeActions": actions, "blockers": []
            });
            if matches!(
                (mode, count),
                ("prepared-held-source", 1)
                    | ("prepared-held-isolated", 2)
                    | ("prepared-held-after", 3)
            ) {
                status["blockers"] = json!(["prepared_start_retry_held"]);
            }
            if matches!(
                (mode, count),
                ("incomplete-status-source", 1)
                    | ("incomplete-status-isolated", 2)
                    | ("incomplete-status-after", 3)
            ) {
                status.as_object_mut().unwrap().remove("blockers");
            }
            if count >= 4 {
                status["verification"] = json!("verified");
                status["evidenceFreshness"] = json!({"state": "fresh"});
            }
            println!("{status}");
        }
        (Some("work-item"), Some("validate")) => println!(
            "{}",
            json!({"state": "ready", "unknowns": [], "findings": []})
        ),
        (Some("preflight"), _) => {
            if mode == "preflight-failure" {
                fail(23, "synthetic preflight failure");
            }
            println!("{}", json!({"kind":"preflight", "state":"passed"}));
        }
        (Some("verify"), _) => {
            if mode == "verify-failure" {
                fail(37, "synthetic verification failure");
            }
            let timeout = option(args, "--timeout-seconds");
            if mode == "timeout-unrelated" {
                if args.iter().any(|arg| arg == "--timeout-seconds") {
                    fail(94, "unrelated policy timeout was forwarded");
                }
            } else if timeout.is_none()
                || timeout != env::var("FAKE_EXPECTED_TIMEOUT").ok().as_deref()
            {
                fail(92, "synthetic timeout was not forwarded");
            }
            if option(args, "--workers") != Some("1") {
                fail(93, "synthetic worker bound changed");
            }
            let repository = Path::new(option(args, "--repo").unwrap());
            let work_item = option(args, "--work-item").unwrap();
            let runtime_digest = digest(&fs::read(env::current_exe().unwrap()).unwrap());
            let receipt = json!({
                "workItemId": work_item, "passed": true, "runtimeDigest": runtime_digest,
                "runtimeVersion": "ai-cockpit synthetic", "repositoryId": repository_id,
                "nodesPlanned": 1, "nodesExecuted": 1, "nodesReused": 0,
                "results": [{"nodeId":"synthetic-node","passed":true}],
                "planReceipt": {"workItemId": work_item, "repositoryId": repository_id,
                    "repositorySnapshotDigest": snapshot_digest, "baseRevision": head(repository),
                    "stage": "task", "executedNodes": ["synthetic-node"], "reusedNodes": [],
                    "coverageManifest": {"nodeIds": ["synthetic-node"]}}
            });
            let formal = json!({
                "workItemId": work_item, "passed": true, "runtimeDigest": runtime_digest,
                "runtimeVersion": "ai-cockpit synthetic", "repositoryId": repository_id,
                "contractDigest": contract_digest(repository, work_item), "repositorySnapshotDigest": snapshot_digest,
                "receipt": receipt
            });
            fs::write(
                repository.join(format!(".ai/evidence/{work_item}.verification.json")),
                format!("{formal}\n"),
            )
            .unwrap();
            let mut output = receipt;
            output["plannedNodes"] = json!(["synthetic-node"]);
            println!("{output}");
        }
        _ => fail(
            97,
            &format!("unexpected synthetic Runtime command: {args:?}"),
        ),
    }
}

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    if let Ok(mode) = env::var("FAKE_MODE") {
        orchestrate(&args, &mode);
    } else if let Some(path) = env::var_os("FAKE_RUNTIME_LOG") {
        fs::write(path, serde_json::to_vec(&args).unwrap()).unwrap();
        print!("synthetic stdout\n");
        eprint!("synthetic stderr\n");
        process::exit(env::var("FAKE_RUNTIME_EXIT").unwrap().parse().unwrap());
    } else {
        process::exit(97);
    }
}
