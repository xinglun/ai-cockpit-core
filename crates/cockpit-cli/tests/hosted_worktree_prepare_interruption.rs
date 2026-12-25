#![cfg(unix)]

#[path = "support/native_fixture.rs"]
mod native_fixture;

use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

const GIT_ADD_CUT: &str = r#"
use std::{env, fs, os::unix::process::CommandExt, path::PathBuf, process::{self, Command}, time::{Duration, Instant}};

fn main() {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    let git = env::var_os("PREPARE_CUT_REAL_GIT").expect("real Git");
    if matches!(args.as_slice(), [change_dir, _, worktree, add, ..]
        if change_dir == "-C" && worktree == "worktree" && add == "add")
    {
        if env::var("PREPARE_CUT_PHASE").unwrap() == "after" {
            let status = Command::new(&git).args(&args).status().expect("real git worktree add");
            if !status.success() {
                process::exit(status.code().unwrap_or(1));
            }
        }
        fs::write(env::var_os("PREPARE_CUT_READY").unwrap(), b"ready").unwrap();
        let release = PathBuf::from(env::var_os("PREPARE_CUT_RELEASE").unwrap());
        let deadline = Instant::now() + Duration::from_secs(30);
        while fs::read(&release).ok().as_deref() != Some(b"release") {
            if Instant::now() >= deadline {
                process::exit(124);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        fs::write(env::var_os("PREPARE_CUT_SETTLED").unwrap(), b"settled").unwrap();
        return;
    }
    let error = Command::new(git).args(args).exec();
    eprintln!("{error}");
    process::exit(126);
}
"#;

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(root)
        .output()
        .expect("invoke real Git");
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

fn receipt(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("durable cleanup record")).unwrap()
}

fn wait_for(path: &Path, mut continue_waiting: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !path.exists() && Instant::now() < deadline && continue_waiting() {
        std::thread::sleep(Duration::from_millis(10));
    }
    path.exists()
}

struct PausedPrepare {
    child: Child,
    release: PathBuf,
}

impl Drop for PausedPrepare {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::write(&self.release, b"release");
    }
}

fn exercise_prepare_cut(phase: &str, shim_dir: &Path) {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    let source = root.join("source");
    let runner = root.join("runner");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&runner).unwrap();
    git(&source, &["init", "-q", "--template="]);
    fs::write(source.join("README.md"), b"synthetic source\n").unwrap();
    git(&source, &["add", "README.md"]);
    git(
        &source,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "preparation interruption fixture",
        ],
    );
    let head = git(&source, &["rev-parse", "HEAD"]);
    let record = root.join("cleanup.json");
    let creation_log = root.join("creation.log");
    let ready = root.join("prepare-ready");
    let release = root.join("prepare-release");
    let settled = root.join("prepare-settled");
    let sibling = runner.join("unrelated.txt");
    fs::write(&sibling, b"other resource").unwrap();
    let path = env::var_os("PATH").unwrap_or_default();
    let real_git = env::split_paths(&path)
        .map(|directory| directory.join("git"))
        .find(|path| path.is_file())
        .expect("locate real Git");
    let intercepted_path =
        env::join_paths(std::iter::once(shim_dir.to_owned()).chain(env::split_paths(&path)))
            .unwrap();
    let command = |mode: &str| {
        let mut cli = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        cli.arg(mode)
            .arg(&source)
            .arg(&record)
            .env("RUNNER_TEMP", &runner);
        cli
    };
    let child = command("__hosted-worktree-prepare")
        .arg(&creation_log)
        .env("PATH", intercepted_path)
        .env("PREPARE_CUT_REAL_GIT", real_git)
        .env("PREPARE_CUT_PHASE", phase)
        .env("PREPARE_CUT_READY", &ready)
        .env("PREPARE_CUT_RELEASE", &release)
        .env("PREPARE_CUT_SETTLED", &settled)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start native worktree preparer");
    let mut paused = PausedPrepare { child, release };
    assert!(
        wait_for(&ready, || paused.child.try_wait().unwrap().is_none()),
        "{phase}: missed prepare cut"
    );
    let pending_bytes = fs::read(&record).unwrap();
    let pending = receipt(&record);
    let isolated = PathBuf::from(pending["isolatedRepository"].as_str().unwrap());
    assert_eq!(pending["state"], "preparing");
    assert_eq!(pending["sourceHead"], head.trim());
    let registered =
        || git(&source, &["worktree", "list", "--porcelain"]).contains(isolated.to_str().unwrap());
    assert_eq!(registered(), phase == "after");
    assert_eq!(isolated.exists(), phase == "after");
    assert!(!creation_log.exists());

    paused.child.kill().expect("interrupt native prepare");
    assert!(!paused.child.wait().unwrap().success());
    fs::write(&paused.release, b"release").unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while fs::read(&settled).ok().as_deref() != Some(b"settled") {
        assert!(Instant::now() < deadline, "{phase}: add side not settled");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fs::read(&record).unwrap(), pending_bytes);

    let refused = command("__hosted-worktree-prepare")
        .arg(&creation_log)
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(2), "{phase}: {refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("retry cleanup before preparing again")
    );
    assert_eq!(fs::read(&record).unwrap(), pending_bytes);
    assert_eq!(registered(), phase == "after");

    let removed = command("__hosted-worktree-cleanup").output().unwrap();
    assert!(removed.status.success(), "{phase}: {removed:?}");
    let complete = receipt(&record);
    assert_eq!(complete["state"], "removed");
    assert_eq!(complete["cleanupExitCode"], 0);
    assert_eq!(complete["sourceHead"], pending["sourceHead"]);
    assert_eq!(
        complete["isolatedRepository"],
        pending["isolatedRepository"]
    );
    assert!(!registered());
    assert!(!isolated.parent().unwrap().exists());
    assert_eq!(fs::read(&sibling).unwrap(), b"other resource");
    assert_eq!(git(&source, &["rev-parse", "HEAD"]), head);
    let complete_bytes = fs::read(&record).unwrap();
    assert!(
        command("__hosted-worktree-cleanup")
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(fs::read(&record).unwrap(), complete_bytes);

    let restarted = command("__hosted-worktree-prepare")
        .arg(&creation_log)
        .output()
        .unwrap();
    assert!(restarted.status.success(), "{phase}: {restarted:?}");
    let next = receipt(&record);
    assert_eq!(next["state"], "created");
    assert_ne!(next["isolatedRepository"], pending["isolatedRepository"]);
    assert!(
        command("__hosted-worktree-cleanup")
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(fs::read(&sibling).unwrap(), b"other resource");
}

#[test]
fn interrupted_hosted_prepare_has_a_bound_cleanup_exit_after_the_add_side_is_settled() {
    let shim = tempfile::tempdir().unwrap();
    native_fixture::compile(shim.path(), "git", GIT_ADD_CUT);
    for phase in ["before", "after"] {
        exercise_prepare_cut(phase, shim.path());
    }
}

#[test]
fn witnessed_hosted_worktree_refuses_synchronized_head_drift_without_writes() {
    for deferred in [false, true] {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let source = root.join("source");
        let runner = root.join("runner");
        fs::create_dir(&source).unwrap();
        fs::create_dir(&runner).unwrap();
        git(&source, &["init", "-q", "--template="]);
        fs::write(source.join("README.md"), b"synthetic source\n").unwrap();
        git(&source, &["add", "README.md"]);
        let commit = |message: &str| {
            git(
                &source,
                &[
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "--allow-empty",
                    "-qm",
                    message,
                ],
            );
            git(&source, &["rev-parse", "HEAD"]).trim().to_owned()
        };
        let original = commit("original hosted snapshot");
        let record = root.join("cleanup.json");
        let command = |mode: &str, flag: Option<&str>| {
            let mut cli = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
            cli.arg(mode)
                .args(flag)
                .arg(&source)
                .arg(&record)
                .env("RUNNER_TEMP", &runner);
            cli
        };
        assert!(
            command("__hosted-worktree-prepare", None)
                .arg(root.join("creation.log"))
                .output()
                .unwrap()
                .status
                .success()
        );
        let isolated = PathBuf::from(receipt(&record)["isolatedRepository"].as_str().unwrap());
        if deferred {
            let publish = command("__hosted-worktree-cleanup", Some("--defer"))
                .output()
                .unwrap();
            assert!(publish.status.success(), "{publish:?}");
            let ready = command("__hosted-worktree-cleanup", Some("--resolve"))
                .output()
                .unwrap();
            assert!(ready.status.success(), "{ready:?}");
            assert_eq!(
                String::from_utf8(ready.stdout).unwrap().trim(),
                isolated.to_str().unwrap()
            );
        }
        let before = fs::read(&record).unwrap();
        assert_eq!(receipt(&record)["sourceHead"], original);
        let changed = commit("different current source snapshot");
        git(&isolated, &["checkout", "-q", "--detach", &changed]);
        assert_ne!(original, changed);

        let flag = if deferred { "--resolve" } else { "--defer" };
        for action in [Some(flag), None] {
            let rejected = command("__hosted-worktree-cleanup", action)
                .output()
                .unwrap();
            assert_eq!(rejected.status.code(), Some(2), "{action:?}: {rejected:?}");
            assert!(
                String::from_utf8_lossy(&rejected.stderr)
                    .contains("recorded hosted worktree source snapshot does not match")
            );
            assert_eq!(fs::read(&record).unwrap(), before);
            assert!(isolated.is_dir());
            assert_eq!(git(&isolated, &["rev-parse", "HEAD"]).trim(), changed);
        }
        git(&source, &["reset", "--hard", &original]);
        git(&isolated, &["checkout", "-q", "--detach", &original]);
        let finished = command("__hosted-worktree-cleanup", None).output().unwrap();
        assert!(finished.status.success(), "{finished:?}");
        assert_eq!(receipt(&record)["state"], "removed");
    }
}
