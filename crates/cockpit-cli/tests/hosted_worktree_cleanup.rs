#![cfg(unix)]

#[path = "support/native_fixture.rs"]
mod native_fixture;

use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

struct Fixture {
    _scratch: tempfile::TempDir,
    source: PathBuf,
    runner: PathBuf,
    linked: PathBuf,
    record: PathBuf,
}

fn git(repository: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(repository)
        .output()
        .unwrap();
    assert!(output.status.success(), "{arguments:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn synthetic_hosted_runner_uses_native_prepare_and_cleanup() {
    let fixture = Fixture::source_only();
    let contract_directory = fixture.source.join(".ai/work-items/active");
    fs::create_dir_all(&contract_directory).unwrap();
    fs::write(
        contract_directory.join("WI-SYNTH.contract.json"),
        r#"{"workItemId":"WI-SYNTH","verification":["synthetic check"]}"#,
    )
    .unwrap();
    git(&fixture.source, &["add", ".ai"]);
    git(
        &fixture.source,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "hosted runner source",
        ],
    );

    let scratch = fixture._scratch.path();
    let runtime = native_fixture::compile(
        scratch,
        "synthetic-runtime",
        r##"
    use std::{env, fs, path::PathBuf, process::{self, Command}};

    fn main() {
        let args: Vec<_> = env::args().skip(1).collect();
        let first = args.first().map(String::as_str);
        let second = args.get(1).map(String::as_str);
        match (first, second) {
            (Some("__hosted-worktree-prepare" | "__hosted-worktree-cleanup" | "__hosted-runtime-command" | "__hosted-runtime-artifacts"), _) => {
                let status = Command::new(env::var_os("AI_COCKPIT_NATIVE_BIN").unwrap())
                    .args(&args).status().unwrap();
                process::exit(status.code().unwrap_or(1));
            }
            (Some("work-item"), Some("status")) => {
                let path = PathBuf::from(env::var_os("FAKE_STATUS_COUNT").unwrap());
                let count = if path.exists() { fs::read_to_string(&path).unwrap().parse::<u32>().unwrap() } else { 0 } + 1;
                fs::write(path, count.to_string()).unwrap();
                let actions = if count < 3 { r#"["run_preflight"]"# } else { "[]" };
                println!(r#"{{"workItemId":"WI-SYNTH","safeActions":{actions},"blockers":[]}}"#);
            }
            (Some("work-item"), Some("validate")) => println!(r#"{{"state":"ready","unknowns":[],"findings":[]}}"#),
            (Some("preflight"), _) => {}
            _ => {
                eprintln!("unexpected synthetic Runtime command: {args:?}");
                process::exit(97);
            }
        }
    }
    "##,
    );
    let artifact_directory = scratch.join("artifacts");
    let result = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__hosted-runtime-verification")
        .arg(&runtime)
        .arg(&fixture.source)
        .arg(
            fixture
                .source
                .join(".ai/work-items/active/WI-SYNTH.contract.json"),
        )
        .arg(&artifact_directory)
        .env("AI_COCKPIT_NATIVE_BIN", env!("CARGO_BIN_EXE_ai-cockpit"))
        .env("FAKE_STATUS_COUNT", scratch.join("status-count"))
        .env("RUNNER_TEMP", &fixture.runner)
        .output()
        .unwrap();

    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("no longer admits run_verification"));
    assert_eq!(fs::read_dir(&fixture.runner).unwrap().count(), 0);
    assert_eq!(
        git(&fixture.source, &["worktree", "list", "--porcelain"])
            .lines()
            .filter(|line| line.starts_with("worktree "))
            .count(),
        1
    );
    let cleanup: Value = serde_json::from_slice(
        &fs::read(artifact_directory.join("hosted-runtime-worktree-cleanup.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(cleanup["state"], "removed");
    assert_eq!(cleanup["cleanupExitCode"], 0);
    let prepared: Value = serde_json::from_slice(
        &fs::read(artifact_directory.join("hosted-runtime-worktree-prepare.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(prepared["state"], "created");
    assert!(
        artifact_directory
            .join("hosted-runtime-worktree-create.log")
            .is_file()
    );
}

impl Fixture {
    fn source_only() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().canonicalize().unwrap();
        let source = root.join("source repository");
        let runner = root.join("runner temp");
        let parent = runner.join("ai-cockpit-hosted-runtime.fixture");
        let linked = parent.join("source");
        let record = root.join("cleanup.json");
        for directory in [&source, &runner] {
            fs::create_dir_all(directory).unwrap();
        }
        git(&source, &["init", "-q", "--template="]);
        fs::write(
            source.join("README.md"),
            "synthetic hosted Runtime source\n",
        )
        .unwrap();
        git(&source, &["add", "README.md"]);
        git(
            &source,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-a",
                "-qm",
                "isolated test source",
            ],
        );
        Self {
            _scratch: scratch,
            source,
            runner,
            linked,
            record,
        }
    }

    fn new() -> Self {
        let fixture = Self::source_only();
        fs::create_dir_all(fixture.linked.parent().unwrap()).unwrap();
        git(
            &fixture.source,
            &[
                "worktree",
                "add",
                "--detach",
                fixture.linked.to_str().unwrap(),
            ],
        );
        fixture.write_record(&json!({
            "schemaVersion": 1,
            "state": "deferred_for_consumer",
            "cleanupExitCode": 0,
            "sourceRepository": fixture.source,
            "isolatedRepository": fixture.linked,
            "requiredEvidence": "preserve unknown record facts",
        }));
        fixture
    }

    fn write_record(&self, content: &Value) {
        fs::write(&self.record, serde_json::to_vec(content).unwrap()).unwrap();
    }

    fn read_record(&self) -> Value {
        serde_json::from_slice(&fs::read(&self.record).unwrap()).unwrap()
    }

    fn invoke(&self, resolve: bool) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command.arg("__hosted-worktree-cleanup");
        if resolve {
            command.arg("--resolve");
        }
        command
            .arg(&self.source)
            .arg(&self.record)
            .env("RUNNER_TEMP", &self.runner)
            .output()
            .unwrap()
    }

    fn invoke_prepare(&self, git_bin: Option<&Path>, residue: bool) -> Output {
        let log = self.record.parent().unwrap().join("worktree-create.log");
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command
            .arg("__hosted-worktree-prepare")
            .arg(&self.source)
            .arg(&self.record)
            .arg(log)
            .env("RUNNER_TEMP", &self.runner);
        if let Some(git_bin) = git_bin {
            let original_path = env::var_os("PATH").unwrap_or_default();
            let paths = env::split_paths(&original_path).collect::<Vec<_>>();
            let real_git = paths
                .iter()
                .map(|directory| directory.join("git"))
                .find(|candidate| candidate.is_file())
                .unwrap();
            let mut search_path = vec![git_bin.to_path_buf()];
            search_path.extend(env::split_paths(&original_path));
            command
                .env("PATH", env::join_paths(search_path).unwrap())
                .env("AI_COCKPIT_TEST_REAL_GIT", real_git)
                .env(
                    "AI_COCKPIT_TEST_RESIDUE",
                    if residue { "yes" } else { "no" },
                );
        }
        command.output().unwrap()
    }

    fn invoke_defer(&self) -> Output {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .arg("__hosted-worktree-cleanup")
            .arg("--defer")
            .arg(&self.source)
            .arg(&self.record)
            .env("RUNNER_TEMP", &self.runner)
            .output()
            .unwrap()
    }

    fn assert_still_registered(&self) {
        assert!(self.linked.is_dir());
        assert!(
            git(&self.source, &["worktree", "list", "--porcelain"])
                .contains(self.linked.to_str().unwrap())
        );
    }
}

#[test]
fn synthetic_prepare_creates_a_bound_worktree_that_the_native_entry_cleans() {
    let fixture = Fixture::source_only();
    let source_head = git(&fixture.source, &["rev-parse", "HEAD"]);

    let prepared = fixture.invoke_prepare(None, false);
    assert_eq!(prepared.status.code(), Some(0), "{prepared:?}");
    let response: Value = serde_json::from_slice(&prepared.stdout).unwrap();
    let isolated = PathBuf::from(response["isolatedRepository"].as_str().unwrap());
    let parent = isolated.parent().unwrap();
    assert!(isolated.is_absolute());
    assert_eq!(isolated.file_name().unwrap(), "source");
    assert!(parent.starts_with(&fixture.runner));
    assert!(
        parent
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("ai-cockpit-hosted-runtime.")
    );
    assert_eq!(response["sourceHead"], source_head.trim());
    assert_eq!(git(&isolated, &["rev-parse", "HEAD"]), source_head);
    assert!(
        git(&fixture.source, &["worktree", "list", "--porcelain"])
            .contains(isolated.to_str().unwrap())
    );

    let record = fixture.read_record();
    assert_eq!(record["state"], "created");
    assert_eq!(record["sourceRepository"], fixture.source.to_str().unwrap());
    assert_eq!(record["isolatedRepository"], isolated.to_str().unwrap());
    assert_eq!(record["cleanupExitCode"], 0);

    let removed = fixture.invoke(false);
    assert_eq!(removed.status.code(), Some(0), "{removed:?}");
    assert!(!parent.exists());
    assert!(
        !git(&fixture.source, &["worktree", "list", "--porcelain"])
            .contains(isolated.to_str().unwrap())
    );
    assert_eq!(fixture.read_record()["state"], "removed");
}

#[test]
fn synthetic_prepare_preserves_the_deferred_record_transition_and_resolution() {
    let fixture = Fixture::source_only();
    let prepared = fixture.invoke_prepare(None, false);
    assert_eq!(prepared.status.code(), Some(0), "{prepared:?}");
    let isolated = fixture.read_record()["isolatedRepository"]
        .as_str()
        .unwrap()
        .to_owned();

    let deferred = fixture.invoke_defer();
    assert_eq!(deferred.status.code(), Some(0), "{deferred:?}");
    assert_eq!(fixture.read_record()["state"], "deferred_for_consumer");
    let resolved = fixture.invoke(true);
    assert_eq!(resolved.status.code(), Some(0), "{resolved:?}");
    assert_eq!(String::from_utf8(resolved.stdout).unwrap().trim(), isolated);
    assert!(Path::new(&isolated).is_dir());

    let removed = fixture.invoke(false);
    assert_eq!(removed.status.code(), Some(0), "{removed:?}");
    assert_eq!(fixture.read_record()["state"], "removed");
}

#[test]
fn synthetic_prepare_rejects_tracked_and_untracked_source_changes() {
    for tracked in [true, false] {
        let fixture = Fixture::source_only();
        if tracked {
            fs::write(
                fixture.source.join("README.md"),
                "changed tracked hosted Runtime source\n",
            )
            .unwrap();
        } else {
            fs::write(fixture.source.join("untracked.txt"), "untracked fixture\n").unwrap();
        }

        let rejected = fixture.invoke_prepare(None, false);
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        let message = String::from_utf8_lossy(&rejected.stderr);
        if tracked {
            assert!(
                message.contains("source checkout has tracked changes"),
                "{message}"
            );
        } else {
            assert!(
                message.contains("source checkout has untracked files"),
                "{message}"
            );
        }
        assert_eq!(fixture.read_record()["state"], "failed_precondition");
        assert_eq!(fixture.read_record()["isolatedRepository"], Value::Null);
        assert_eq!(fixture.read_record()["cleanupExitCode"], 0);
        assert_eq!(fs::read_dir(&fixture.runner).unwrap().count(), 0);
        assert_eq!(
            git(&fixture.source, &["worktree", "list", "--porcelain"])
                .lines()
                .filter(|line| line.starts_with("worktree "))
                .count(),
            1
        );
    }
}

fn install_partial_worktree_git(fixture: &Fixture) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;

    let git_bin = fixture.record.parent().unwrap().join("bin");
    fs::create_dir_all(&git_bin).unwrap();
    let wrapper = native_fixture::compile(
        &git_bin,
        "git",
        r#"
        use std::{env, fs, os::unix::process::CommandExt, path::Path, process::{self, Command}};

        fn main() {
            let args: Vec<_> = env::args_os().skip(1).collect();
            if matches!(args.as_slice(), [change_dir, _, worktree, add, ..]
                if change_dir == "-C" && worktree == "worktree" && add == "add")
            {
                let path = args.get(5).map(Path::new).expect("worktree add path");
                if let Err(error) = fs::create_dir_all(path) {
                    eprintln!("synthetic partial worktree: {error}");
                }
                if env::var_os("AI_COCKPIT_TEST_RESIDUE").is_some_and(|value| value == "yes") {
                    if let Err(error) = fs::write(path.join("keep.txt"), b"fixture residue\n") {
                        eprintln!("synthetic residue: {error}");
                    }
                }
                eprintln!("synthetic git worktree add failure");
                process::exit(23);
            }

            let real_git = env::var_os("AI_COCKPIT_TEST_REAL_GIT").expect("real Git executable");
            let error = Command::new(real_git).args(args).exec();
            eprintln!("synthetic Git could not execute real Git: {error}");
            process::exit(if error.kind() == std::io::ErrorKind::NotFound { 127 } else { 126 });
        }
        "#,
    );
    fs::set_permissions(wrapper, fs::Permissions::from_mode(0o700)).unwrap();
    git_bin
}

#[test]
fn synthetic_prepare_narrowly_removes_an_empty_partial_add_directory() {
    let fixture = Fixture::source_only();
    let git_bin = install_partial_worktree_git(&fixture);
    let failed = fixture.invoke_prepare(Some(&git_bin), false);
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(
        String::from_utf8_lossy(&failed.stderr)
            .contains("git worktree add failed: exit status: 23")
    );
    let record = fixture.read_record();
    assert_eq!(record["state"], "removed");
    assert_eq!(record["cleanupExitCode"], 0);
    let isolated = PathBuf::from(record["isolatedRepository"].as_str().unwrap());
    assert!(!isolated.parent().unwrap().exists());
    assert_eq!(fs::read_dir(&fixture.runner).unwrap().count(), 0);
    assert!(
        fs::read_to_string(fixture.record.parent().unwrap().join("worktree-create.log"))
            .unwrap()
            .contains("synthetic git worktree add failure")
    );
}

#[test]
fn synthetic_prepare_preserves_nonempty_partial_add_directory() {
    let fixture = Fixture::source_only();
    let git_bin = install_partial_worktree_git(&fixture);
    let failed = fixture.invoke_prepare(Some(&git_bin), true);
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(
        String::from_utf8_lossy(&failed.stderr)
            .contains("git worktree add failed: exit status: 23")
    );
    let record = fixture.read_record();
    assert_eq!(record["state"], "failed");
    assert_eq!(record["cleanupExitCode"], 1);
    let isolated = PathBuf::from(record["isolatedRepository"].as_str().unwrap());
    assert_eq!(
        fs::read_to_string(isolated.join("keep.txt")).unwrap(),
        "fixture residue\n"
    );
    assert!(isolated.parent().unwrap().exists());
}

#[test]
fn synthetic_resolve_then_cleanup_preserves_exact_binding_and_record() {
    let fixture = Fixture::new();
    let original = fs::read(&fixture.record).unwrap();
    let resolve = fixture.invoke(true);
    assert_eq!(resolve.status.code(), Some(0), "{resolve:?}");
    assert_eq!(
        String::from_utf8(resolve.stdout)
            .unwrap()
            .trim_end_matches(['\r', '\n']),
        fixture.linked.to_str().unwrap()
    );
    assert_eq!(fs::read(&fixture.record).unwrap(), original);
    fixture.assert_still_registered();

    let removed = fixture.invoke(false);
    assert_eq!(removed.status.code(), Some(0), "{removed:?}");
    assert!(!fixture.linked.parent().unwrap().exists());
    assert!(
        !git(&fixture.source, &["worktree", "list", "--porcelain"])
            .contains(fixture.linked.to_str().unwrap())
    );
    assert_eq!(fixture.read_record()["state"], "removed");
    assert_eq!(fixture.read_record()["cleanupExitCode"], 0);
    assert_eq!(
        fixture.read_record()["requiredEvidence"],
        "preserve unknown record facts"
    );
    let post_cleanup = fixture.invoke(true);
    assert_eq!(post_cleanup.status.code(), Some(0), "{post_cleanup:?}");
    assert_eq!(
        String::from_utf8(post_cleanup.stdout)
            .unwrap()
            .trim_end_matches(['\r', '\n']),
        fixture.source.to_str().unwrap()
    );
}

#[test]
fn synthetic_created_worktree_cleanup_uses_the_bound_native_entry() {
    let fixture = Fixture::new();
    let mut record = fixture.read_record();
    record["state"] = json!("created");
    fixture.write_record(&record);

    let removed = fixture.invoke(false);
    assert_eq!(removed.status.code(), Some(0), "{removed:?}");
    assert!(!fixture.linked.parent().unwrap().exists());
    assert!(
        !git(&fixture.source, &["worktree", "list", "--porcelain"])
            .contains(fixture.linked.to_str().unwrap())
    );
    let finalized = fixture.read_record();
    assert_eq!(finalized["state"], "removed");
    assert_eq!(finalized["cleanupExitCode"], 0);
    assert_eq!(
        finalized["requiredEvidence"],
        "preserve unknown record facts"
    );
}

#[test]
fn synthetic_wrong_head_or_outside_temporary_parent_never_removes_worktree() {
    let fixture = Fixture::new();
    let mut record = fixture.read_record();
    let outside = fixture.runner.join("unowned/source");
    fs::create_dir_all(&outside).unwrap();
    record["isolatedRepository"] = json!(outside);
    fixture.write_record(&record);
    let rejected = fixture.invoke(false);
    assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr)
            .contains("outside its dedicated hosted Runtime temporary parent")
    );
    assert_eq!(fixture.read_record(), record);
    assert!(outside.is_dir());
    fixture.assert_still_registered();

    record["isolatedRepository"] = json!(fixture.linked);
    fixture.write_record(&record);
    git(
        &fixture.linked,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "different synthetic snapshot",
        ],
    );
    let rejected = fixture.invoke(false);
    assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("not the source checkout snapshot"));
    assert_eq!(fixture.read_record(), record);
    fixture.assert_still_registered();
}

#[test]
fn synthetic_parent_leftovers_are_preserved_and_reported_as_failure() {
    let fixture = Fixture::new();
    let leftovers = fixture.linked.parent().unwrap().join("leftover.txt");
    fs::write(&leftovers, b"untouched fixture").unwrap();
    let failed = fixture.invoke(false);
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(!fixture.linked.exists());
    assert_eq!(fs::read(leftovers).unwrap(), b"untouched fixture");
    assert_eq!(fixture.read_record()["state"], "failed");
    assert_eq!(fixture.read_record()["cleanupExitCode"], 1);
    assert!(
        String::from_utf8_lossy(&failed.stderr)
            .contains("temporary parent contains unexpected leftovers")
    );
}

#[cfg(unix)]
#[test]
fn synthetic_symlink_record_is_rejected_before_resolve_or_cleanup() {
    let fixture = Fixture::new();
    let original = fixture.record.with_extension("original");
    fs::rename(&fixture.record, &original).unwrap();
    std::os::unix::fs::symlink(&original, &fixture.record).unwrap();
    let bytes = fs::read(&original).unwrap();
    for resolve in [true, false] {
        let rejected = fixture.invoke(resolve);
        assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
        assert!(rejected.stdout.is_empty());
        assert_eq!(fs::read(&original).unwrap(), bytes);
        fixture.assert_still_registered();
    }
}

#[test]
fn interrupted_cleanup_reopens_after_the_real_git_removal() {
    let fixture = Fixture::new();
    let root = fixture.record.parent().unwrap();
    let tools = root.join("cut-tools");
    let marker = root.join("remove-completed");
    let release = root.join("release-wrapper");
    let settled = root.join("wrapper-release-observed");
    let removal_ready = || fs::read(&marker).is_ok_and(|bytes| bytes == b"removed");
    fs::write(&marker, b"rem").unwrap();
    assert!(!removal_ready(), "partial removal marker is not ready");
    fs::remove_file(&marker).unwrap();
    fs::create_dir(&tools).unwrap();
    native_fixture::compile(
        &tools,
        "git",
        r#"
        use std::{env, fs, os::unix::process::CommandExt, process::{self, Command}, time::{Duration, Instant}};

        fn main() {
            let args: Vec<_> = env::args_os().skip(1).collect();
            let git = env::var_os("WORKTREE_CUT_REAL_GIT").expect("test Git path");
            if matches!(args.as_slice(), [change_dir, _, worktree, remove, ..]
                if change_dir == "-C" && worktree == "worktree" && remove == "remove")
            {
                let status = Command::new(git).args(&args).status().expect("remove owned worktree");
                if !status.success() {
                    process::exit(status.code().unwrap_or(1));
                }
                fs::write(env::var_os("WORKTREE_CUT_MARKER").unwrap(), b"removed").unwrap();
                let release = std::path::PathBuf::from(env::var_os("WORKTREE_CUT_RELEASE").unwrap());
                let deadline = Instant::now() + Duration::from_secs(30);
                while fs::read(&release).ok().as_deref() != Some(b"done") {
                    if Instant::now() >= deadline {
                        process::exit(124);
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                fs::write(env::var_os("WORKTREE_CUT_SETTLED").unwrap(), b"settled").unwrap();
                return;
            }
            let error = Command::new(git).args(args).exec();
            eprintln!("{error}");
            process::exit(126);
        }
        "#,
    );
    let path = env::var_os("PATH").unwrap_or_default();
    let real_git = env::split_paths(&path)
        .map(|directory| directory.join("git"))
        .find(|path| path.is_file())
        .expect("real Git");
    let path = env::join_paths(std::iter::once(tools).chain(env::split_paths(&path))).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        .arg("__hosted-worktree-cleanup")
        .arg(&fixture.source)
        .arg(&fixture.record)
        .env("RUNNER_TEMP", &fixture.runner)
        .env("PATH", path)
        .env("WORKTREE_CUT_REAL_GIT", real_git)
        .env("WORKTREE_CUT_MARKER", &marker)
        .env("WORKTREE_CUT_RELEASE", &release)
        .env("WORKTREE_CUT_SETTLED", &settled)
        .spawn()
        .expect("start synthetic cleanup");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while !removal_ready() && std::time::Instant::now() < deadline {
        if child.try_wait().unwrap().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let cut_reached = removal_ready();
    let _ = child.kill();
    let status = child.wait().unwrap();
    fs::write(release, b"done").unwrap();
    assert!(
        cut_reached && !status.success(),
        "did not reach process cut: {status}"
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while fs::read(&settled).ok().as_deref() != Some(b"settled") {
        assert!(
            std::time::Instant::now() < deadline,
            "removed worktree wrapper did not observe release"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(!fixture.linked.exists());
    assert!(
        !git(&fixture.source, &["worktree", "list", "--porcelain"])
            .contains(fixture.linked.to_str().unwrap())
    );
    let pending = fixture.read_record();
    assert_eq!(pending["state"], "removing");
    let mut wrong = pending.clone();
    wrong["isolatedRepository"] = json!(
        fixture
            .runner
            .join("ai-cockpit-hosted-runtime.other/source")
    );
    fixture.write_record(&wrong);
    let refused = fixture.invoke(false);
    assert_eq!(refused.status.code(), Some(2), "{refused:?}");
    assert_eq!(fixture.read_record(), wrong);
    for (field, replacement) in [
        ("commonDirectory", json!("other")),
        ("sourceHead", json!("other")),
        ("isolatedRepository", json!("other")),
        ("unknown", json!("unsafe")),
    ] {
        let mut incorrect = pending.clone();
        incorrect["removalBinding"][field] = replacement;
        fixture.write_record(&incorrect);
        let refused = fixture.invoke(false);
        assert_eq!(refused.status.code(), Some(2), "{field}: {refused:?}");
        assert_eq!(fixture.read_record(), incorrect);
        assert!(fixture.linked.parent().unwrap().exists());
    }
    let mut malformed_snapshot = pending.clone();
    malformed_snapshot["sourceHead"] = Value::Null;
    fixture.write_record(&malformed_snapshot);
    assert_eq!(fixture.invoke(false).status.code(), Some(2));
    assert_eq!(fixture.read_record(), malformed_snapshot);

    fixture.write_record(&pending);
    let resumed = fixture.invoke(false);
    assert!(resumed.status.success(), "{resumed:?}");
    let complete = fixture.read_record();
    assert_eq!(complete["state"], "removed");
    assert_eq!(complete["cleanupExitCode"], 0);
    assert_eq!(
        complete["requiredEvidence"],
        "preserve unknown record facts"
    );
    assert!(!fixture.linked.parent().unwrap().exists());
    assert!(fixture.invoke(false).status.success());
    assert_eq!(fixture.read_record(), complete);
}

#[test]
fn prepare_retry_keeps_an_existing_worktree_and_its_cleanup_record() {
    let fixture = Fixture::new();
    let original = fs::read(&fixture.record).unwrap();
    let rejected = fixture.invoke_prepare(None, false);
    assert_eq!(rejected.status.code(), Some(2), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("retry cleanup"));
    assert_eq!(fs::read(&fixture.record).unwrap(), original);
    fixture.assert_still_registered();
    assert_eq!(fs::read_dir(&fixture.runner).unwrap().count(), 1);
}
