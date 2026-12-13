use serde_json::{Value, json};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs};

const ID: &str = "WI-CLEANUP-DEADLINE";

fn run(mut command: Command) -> Vec<u8> {
    let output = command.output().expect("start fixture command");
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn git_executable() -> PathBuf {
    env::split_paths(&env::var_os("PATH").unwrap())
        .map(|path| path.join(format!("git{}", env::consts::EXE_SUFFIX)))
        .find(|path| path.is_file())
        .expect("real Git executable")
        .canonicalize()
        .unwrap()
}

fn fixture(root: &Path, use_mcp: bool) -> Value {
    let repo = root.join("repo");
    let bin = root.join("bin");
    fs::create_dir(&repo).unwrap();
    fs::create_dir(&bin).unwrap();
    let git = git_executable();
    fs::write(repo.join("README.md"), "synthetic source\n").unwrap();
    for args in [
        &["init", "-q"][..],
        &["add", "README.md"][..],
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "synthetic baseline",
        ][..],
    ] {
        let mut command = Command::new(&git);
        command.current_dir(&repo).args(args);
        run(command);
    }
    let binary = env!("CARGO_BIN_EXE_ai-cockpit");
    let mut attach = Command::new(binary);
    attach.args(["attach", "--repo"]).arg(&repo);
    run(attach);
    fs::create_dir_all(repo.join(".ai/work-items/archive")).unwrap();
    let untouched = repo.join(".ai/work-items/archive/kept.txt");
    fs::write(&untouched, b"preserve this fixture").unwrap();

    let source = root.join("git.rs");
    fs::write(&source, include_str!("support/cleanup_deadline_git.rs")).unwrap();
    let mut compile = Command::new(env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()));
    compile
        .arg(&source)
        .arg("-o")
        .arg(bin.join(format!("git{}", env::consts::EXE_SUFFIX)));
    run(compile);
    let mut path = vec![bin.clone()];
    path.extend(env::split_paths(&env::var_os("PATH").unwrap()));
    let mut command = Command::new(binary);
    command
        .env("PATH", env::join_paths(path).unwrap())
        .env("COCKPIT_FIXTURE_REAL_GIT", &git)
        .env("COCKPIT_FIXTURE_GIT_ROOT", &repo)
        .env("COCKPIT_FIXTURE_GIT_STATE", &bin);
    let result = if use_mcp {
        let request = json!({
            "jsonrpc":"2.0", "id":1, "method":"tools/call",
            "params":{"name":"work_item_start","arguments":{"deliverable":"repository_work",
                "workItemId":ID, "intent":"start independently",
                "goal":"checkpoint even if optional cleanup discovery stalls",
                "scope":["README.md"],"authority":"authorized","prepare":true
            }}
        });
        let mut child = command
            .args(["mcp", "--repo"])
            .arg(&repo)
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
    } else {
        command
            .args([
                "start",
                "--deliverable",
                "repository_work",
                "--prepare",
                "--id",
                ID,
                "--intent",
                "start independently",
                "--goal",
                "checkpoint even if optional cleanup discovery stalls",
                "--scope",
                "README.md",
                "--authority",
                "authorized",
                "--repo",
            ])
            .arg(&repo);
        serde_json::from_slice(&run(command)).unwrap()
    };
    assert!(
        bin.join("entered").is_file(),
        "the real discovery command hit the injected Git delay"
    );
    assert!(
        !bin.join("completed").exists(),
        "startup waited for the stalled Git command to finish"
    );
    assert_eq!(fs::read(untouched).unwrap(), b"preserve this fixture");
    result
}

#[test]
fn stalled_cleanup_discovery_does_not_block_cli_or_mcp_checkpoint() {
    for use_mcp in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let result = fixture(root.path(), use_mcp);
        assert_eq!(result["state"], "checkpointed", "{result:#}");
        assert_eq!(
            result["cleanupRecheck"]["state"], "local_scan_unavailable",
            "{result:#}"
        );
        assert_eq!(
            result["cleanupRecheck"]["networkObservation"], "not_attempted",
            "{result:#}"
        );
        assert_eq!(
            result["cleanupRecheck"]["reason"], "cleanup_observation_budget_exhausted",
            "{result:#}"
        );
        assert!(
            result["cleanupRecheck"]["reasonText"]["zh"]
                .as_str()
                .is_some_and(|text| text.contains("当前工作项可以继续")),
            "{result:#}"
        );
    }
}
