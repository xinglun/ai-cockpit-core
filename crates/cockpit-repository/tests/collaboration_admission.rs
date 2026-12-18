use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::RuntimeContext;
use cockpit_protocol::{
    CollaborationDeclaration, CompositionBinding, ConsumedOutcome, CoordinationEvent,
    CoordinationEventKind, CoordinationIntent, CoordinationRequest, CoordinationRequestState,
    ENVIRONMENT_DRIFT_CAPABILITY, IntegrationResponsibility, OutcomeStage, ProvidedOutcome,
    RuntimeCapabilityBinding, WorktreeRegistration,
};
use cockpit_repository::{
    CollaborationAction, CollaborationActionKind, CoordinationError, CoordinationStore,
    WorkItemStartOptions, acknowledge_pause, admit_collaboration_action, attach,
    checkpoint_work_item, collaboration_outcome_projection, collaboration_projection,
    preflight_work_item, publish_outcome, record_verification, recover_impact,
    refresh_dependency_state, report_impact, repository_id, request_safe_pause,
    resume_and_re_evaluate, start_work_item_with_options,
};
use cockpit_verification::{
    CompositionCommand, CompositionIdentity, CompositionInput, CompositionPrecondition,
    VerificationCommand, VerificationReusePolicy, composition_commands_digest, execute_bounded,
};
use std::fs;
use std::io::Write as _;
use std::path::Path;
#[cfg(target_os = "linux")]
use std::path::PathBuf;
use std::process::Command;

fn digest(label: &str) -> Digest {
    Digest::sha256_bytes(label.as_bytes())
}

fn run(root: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .args(args)
            .current_dir(root)
            .status()
            .expect("git command")
            .success()
    );
}

fn repository() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("tempdir");
    run(root.path(), &["init", "-q"]);
    run(
        root.path(),
        &["config", "user.email", "test@example.invalid"],
    );
    run(root.path(), &["config", "user.name", "Test"]);
    fs::write(root.path().join("README.md"), "initial\n").expect("write");
    fs::create_dir_all(root.path().join("target")).expect("target directory");
    fs::write(root.path().join("target/outcome.json"), "{}\n").expect("outcome evidence");
    fs::write(root.path().join("target/impact.json"), "{}\n").expect("impact evidence");
    run(root.path(), &["add", "."]);
    run(root.path(), &["commit", "-qm", "initial"]);
    run(root.path(), &["branch", "-M", "main"]);
    root
}

fn runtime() -> RuntimeCapabilityBinding {
    RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        runtime_digest: runtime_digest(),
        capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
    }
}

fn runtime_digest() -> Digest {
    let executable = std::env::current_exe().expect("controlled test helper path");
    Digest::sha256_bytes(&fs::read(executable).expect("controlled test helper bytes"))
}

fn run_admitted_composition(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    input: CompositionInput,
) -> Result<cockpit_verification::CompositionAttempt, cockpit_repository::CollaborationExecutionError>
{
    run_admitted_composition_with_supervisor_mode(store, work_item_id, generation, input, "run")
}

fn run_admitted_composition_with_supervisor_mode(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    input: CompositionInput,
    mode: &str,
) -> Result<cockpit_verification::CompositionAttempt, cockpit_repository::CollaborationExecutionError>
{
    let executable = std::env::current_exe().expect("controlled test helper path");
    let mut extra_environment = vec![(
        "AI_COCKPIT_COMPOSITION_SUPERVISOR_TEST_HELPER".into(),
        mode.into(),
    )];
    if mode == "revoke-generation-before-ready" {
        extra_environment.push((
            "AI_COCKPIT_COMPOSITION_REVOKE_ROOT".into(),
            input.repository_root.to_string_lossy().into_owned(),
        ));
        extra_environment.push((
            "AI_COCKPIT_COMPOSITION_REVOKE_WORK_ITEM".into(),
            work_item_id.into(),
        ));
    }
    run_admitted_composition_with_supervisor_environment(
        store,
        work_item_id,
        generation,
        input,
        &executable,
        &extra_environment,
    )
}

fn run_admitted_composition_with_supervisor_environment(
    store: &CoordinationStore,
    work_item_id: &str,
    generation: u64,
    input: CompositionInput,
    executable: &Path,
    extra_environment: &[(String, String)],
) -> Result<cockpit_verification::CompositionAttempt, cockpit_repository::CollaborationExecutionError>
{
    cockpit_repository::run_admitted_composition_with_supervisor_executable(
        store,
        work_item_id,
        generation,
        input,
        executable,
        &[
            "--exact".into(),
            "composition_supervisor_test_helper_entry".into(),
            "--nocapture".into(),
        ],
        cockpit_repository::CompositionLaunchOptions {
            environment: extra_environment,
            retry_attempt: None,
        },
    )
}

#[cfg(target_os = "linux")]
struct WorktreeRemoveFault {
    repository_root: PathBuf,
    wrapper: PathBuf,
    supervisor_environment: Vec<(String, String)>,
    target_worktree_path_file: PathBuf,
    injected_worktree_path_file: PathBuf,
}

#[cfg(target_os = "linux")]
struct PreserveTempDirOnPanic(Option<tempfile::TempDir>);

#[cfg(target_os = "linux")]
impl PreserveTempDirOnPanic {
    fn new(tempdir: tempfile::TempDir) -> Self {
        Self(Some(tempdir))
    }

    fn path(&self) -> &Path {
        self.0.as_ref().expect("fixture owner retained").path()
    }
}

#[cfg(target_os = "linux")]
impl Drop for PreserveTempDirOnPanic {
    fn drop(&mut self) {
        if std::thread::panicking()
            && let Some(tempdir) = self.0.take()
        {
            let path = tempdir.keep();
            eprintln!("preserved_test_fixture_owner={}", path.display());
        }
    }
}

#[cfg(target_os = "linux")]
fn persist_composition_attempt_snapshot(
    repository_root: &Path,
    name: &str,
    attempt: &cockpit_verification::CompositionAttempt,
) -> PathBuf {
    let directory = repository_root
        .join("target")
        .join("collaboration-admission-attempts");
    fs::create_dir_all(&directory).expect("create composition attempt snapshot directory");
    let path = directory.join(format!("{name}.json"));
    fs::write(
        &path,
        serde_json::to_vec_pretty(attempt).expect("serialize complete composition attempt"),
    )
    .expect("persist complete composition attempt snapshot");
    path
}

#[cfg(target_os = "linux")]
fn fail_first_worktree_remove_environment(root: &Path) -> WorktreeRemoveFault {
    use std::os::unix::fs::PermissionsExt;

    let actual_git = std::env::split_paths(&std::env::var_os("PATH").expect("test PATH"))
        .map(|directory| directory.join("git"))
        .find(|path| path.is_file())
        .expect("resolve actual git executable");
    let wrapper_dir = root.join("test-bin");
    fs::create_dir_all(&wrapper_dir).expect("create Git wrapper directory");
    let wrapper = wrapper_dir.join("git");
    let target_worktree_path_file = root.join(".injected-worktree-remove-target");
    let failure_marker = root.join(".injected-worktree-remove-failure-used");
    let source = tempfile::tempdir().expect("isolated native Git wrapper source");
    let source_path = source.path().join("worktree-remove-fault.rs");
    fs::write(
        &source_path,
        r#"
        use std::{
            env, ffi::OsStr, fs::{self, OpenOptions}, io::{self, Write},
            os::unix::{ffi::OsStrExt, process::CommandExt}, path::Path,
            process::{self, Command},
        };

        fn record_once(file: &Path, worktree: &OsStr) -> io::Result<bool> {
            match OpenOptions::new().write(true).create_new(true).open(file) {
                Ok(mut opened) => {
                    opened.write_all(worktree.as_bytes())?;
                    opened.write_all(b"\n")?;
                    Ok(true)
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
                Err(error) => Err(error),
            }
        }

        fn record_or_fail(file: &Path, worktree: &OsStr) -> bool {
            match record_once(file, worktree) {
                Ok(recorded) => recorded,
                Err(error) => {
                    eprintln!("write injected worktree marker: {error}");
                    process::exit(98);
                }
            }
        }

        fn recorded_path_matches(file: &Path, worktree: &OsStr) -> bool {
            fs::read(file).is_ok_and(|mut bytes| {
                while bytes.last() == Some(&b'\n') {
                    bytes.pop();
                }
                bytes == worktree.as_bytes()
            })
        }

        fn main() {
            let target = Path::new(env!("AI_COCKPIT_TEST_WORKTREE_TARGET"));
            let failure = Path::new(env!("AI_COCKPIT_TEST_WORKTREE_FAILURE"));
            let args: Vec<_> = env::args_os().skip(1).collect();
            if let [change_dir, _, worktree, operation, option, path, ..] = args.as_slice()
                && change_dir == "-C" && worktree == "worktree"
            {
                if operation == "add" && option == "--detach" {
                    record_or_fail(target, path);
                }
                if operation == "remove"
                    && recorded_path_matches(target, path)
                    && record_or_fail(failure, path)
                {
                    eprintln!("injected one-time worktree cleanup refusal");
                    process::exit(1);
                }
            }

            let error = Command::new(env!("AI_COCKPIT_TEST_REAL_GIT")).args(args).exec();
            eprintln!("execute fixture Git: {error}");
            process::exit(if error.kind() == io::ErrorKind::NotFound { 127 } else { 126 });
        }
        "#,
    )
    .expect("write native worktree remove fault source");
    let output = Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
        .args(["--edition=2024", "-D", "warnings"])
        .env(
            "AI_COCKPIT_TEST_WORKTREE_TARGET",
            &target_worktree_path_file,
        )
        .env("AI_COCKPIT_TEST_WORKTREE_FAILURE", &failure_marker)
        .env("AI_COCKPIT_TEST_REAL_GIT", actual_git)
        .arg(&source_path)
        .arg("-o")
        .arg(&wrapper)
        .output()
        .expect("compile native worktree remove fault");
    assert!(output.status.success(), "{output:?}");
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755))
        .expect("make Git wrapper executable");
    let mut path_entries = vec![wrapper_dir];
    path_entries.extend(std::env::split_paths(
        &std::env::var_os("PATH").expect("test PATH"),
    ));
    let path = std::env::join_paths(path_entries)
        .expect("compose controlled supervisor PATH")
        .into_string()
        .expect("supervisor PATH UTF-8");
    WorktreeRemoveFault {
        repository_root: root.to_path_buf(),
        wrapper,
        supervisor_environment: vec![
            (
                "AI_COCKPIT_COMPOSITION_SUPERVISOR_TEST_HELPER".into(),
                "run".into(),
            ),
            ("PATH".into(), path),
        ],
        target_worktree_path_file,
        injected_worktree_path_file: failure_marker,
    }
}

#[cfg(target_os = "linux")]
fn wrapped_worktree_add(
    wrapper: &Path,
    repository: &Path,
    worktree: &Path,
    target_sha: &str,
) -> std::process::Output {
    Command::new(wrapper)
        .arg("-C")
        .arg(repository)
        .args(["worktree", "add", "--detach"])
        .arg(worktree)
        .arg(target_sha)
        .output()
        .expect("run controlled Git worktree add")
}

#[cfg(target_os = "linux")]
fn wrapped_worktree_remove(
    wrapper: &Path,
    repository: &Path,
    worktree: &Path,
) -> std::process::Output {
    Command::new(wrapper)
        .arg("-C")
        .arg(repository)
        .args(["worktree", "remove", "--force"])
        .arg(worktree)
        .output()
        .expect("run controlled Git worktree remove")
}

#[cfg(target_os = "linux")]
#[test]
fn worktree_remove_injection_is_consumed_once_for_old_worktree() {
    let root = PreserveTempDirOnPanic::new(repository());
    let fault = fail_first_worktree_remove_environment(root.path());
    let wrapper = &fault.wrapper;
    let head = GitRepository::discover(root.path())
        .expect("discover repository")
        .topology()
        .expect("repository topology")
        .head
        .expect("repository HEAD");
    let worktree_parent = root.path().join("worktrees");
    fs::create_dir_all(&worktree_parent).expect("worktree parent");
    let old_worktree = worktree_parent.join("old-worktree");
    let fresh_worktree = worktree_parent.join("fresh-worktree");

    let old_add = wrapped_worktree_add(wrapper, root.path(), &old_worktree, &head);
    assert!(
        old_add.status.success(),
        "old worktree add: {}",
        String::from_utf8_lossy(&old_add.stderr)
    );
    assert_eq!(
        fs::read_to_string(&fault.target_worktree_path_file)
            .expect("old add captures target path")
            .trim(),
        old_worktree.to_string_lossy()
    );
    let old_remove = wrapped_worktree_remove(wrapper, root.path(), &old_worktree);
    assert!(!old_remove.status.success());
    assert!(
        String::from_utf8_lossy(&old_remove.stderr)
            .contains("injected one-time worktree cleanup refusal")
    );
    assert_eq!(
        fs::read_to_string(&fault.injected_worktree_path_file)
            .expect("consumed injection marker")
            .trim(),
        old_worktree.to_string_lossy()
    );

    let fresh_add = wrapped_worktree_add(wrapper, root.path(), &fresh_worktree, &head);
    assert!(
        fresh_add.status.success(),
        "fresh worktree add: {}",
        String::from_utf8_lossy(&fresh_add.stderr)
    );
    let fresh_remove = wrapped_worktree_remove(wrapper, root.path(), &fresh_worktree);
    assert!(
        fresh_remove.status.success(),
        "fresh worktree must not receive the old worktree's injection: {}",
        String::from_utf8_lossy(&fresh_remove.stderr)
    );
    assert!(old_worktree.is_dir(), "the old worktree remains untouched");
    assert!(!fresh_worktree.exists(), "the fresh worktree was cleaned");

    run(
        root.path(),
        &[
            "worktree",
            "remove",
            "--force",
            old_worktree.to_str().expect("UTF-8 worktree path"),
        ],
    );
}

#[cfg(target_os = "linux")]
#[test]
fn unconsumed_worktree_remove_injection_does_not_move_to_fresh_worktree() {
    let root = PreserveTempDirOnPanic::new(repository());
    let fault = fail_first_worktree_remove_environment(root.path());
    let wrapper = &fault.wrapper;
    let head = GitRepository::discover(root.path())
        .expect("discover repository")
        .topology()
        .expect("repository topology")
        .head
        .expect("repository HEAD");
    let worktree_parent = root.path().join("worktrees");
    fs::create_dir_all(&worktree_parent).expect("worktree parent");
    let old_worktree = worktree_parent.join("old-worktree");
    let fresh_worktree = worktree_parent.join("fresh-worktree");

    let old_add = wrapped_worktree_add(wrapper, root.path(), &old_worktree, &head);
    assert!(
        old_add.status.success(),
        "old worktree add: {}",
        String::from_utf8_lossy(&old_add.stderr)
    );
    let fresh_add = wrapped_worktree_add(wrapper, root.path(), &fresh_worktree, &head);
    assert!(
        fresh_add.status.success(),
        "fresh worktree add: {}",
        String::from_utf8_lossy(&fresh_add.stderr)
    );
    assert_eq!(
        fs::read_to_string(&fault.target_worktree_path_file)
            .expect("old add captures target path")
            .trim(),
        old_worktree.to_string_lossy(),
        "adding a fresh attempt cannot retarget the reserved injection"
    );

    let fresh_remove = wrapped_worktree_remove(wrapper, root.path(), &fresh_worktree);
    assert!(
        fresh_remove.status.success(),
        "an unconsumed old-worktree injection must not reject the fresh worktree: {}",
        String::from_utf8_lossy(&fresh_remove.stderr)
    );
    assert!(old_worktree.is_dir(), "the old worktree remains untouched");
    assert!(!fresh_worktree.exists(), "the fresh worktree was cleaned");
    assert!(
        !fault.injected_worktree_path_file.exists(),
        "the fresh worktree must not consume the old worktree's injection"
    );

    run(
        root.path(),
        &[
            "worktree",
            "remove",
            "--force",
            old_worktree.to_str().expect("UTF-8 worktree path"),
        ],
    );
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum PeerFixtureCall {
    Spawn,
    Status,
    ProcMetadata,
    UidMatch,
    FixtureWrite,
    CompilerCall,
    CompilerStatus,
    CurrentExe,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
enum PeerFixtureEnd {
    Ok,
    Running,
    Exited,
    Matches,
    Mismatch,
    Nonzero,
    Signaled,
    ReadlinkatUnavailable,
    AtFdcwdUnavailable,
    NotFound,
    PermissionDenied,
    Interrupted,
    OtherIo,
}

#[cfg(target_os = "linux")]
impl PeerFixtureEnd {
    fn from_compiler_error(stderr: &[u8]) -> Self {
        let Ok(stderr) = std::str::from_utf8(stderr) else {
            return Self::Nonzero;
        };
        if stderr.len() > 16 * 1024 {
            return Self::Nonzero;
        }
        let mut errors = stderr
            .lines()
            .filter_map(|line| line.split_once(": error: ").map(|(_, reason)| reason));
        let Some(reason) = errors.next() else {
            return Self::Nonzero;
        };
        if errors.next().is_some() {
            return Self::Nonzero;
        }
        let reason = reason.replace(['‘', '’'], "'");
        if reason.starts_with("implicit declaration of function 'readlinkat'")
            || reason.starts_with("call to undeclared function 'readlinkat'")
            || reason == "use of undeclared identifier 'readlinkat'"
        {
            Self::ReadlinkatUnavailable
        } else if reason.starts_with("'AT_FDCWD' undeclared")
            || reason == "use of undeclared identifier 'AT_FDCWD'"
        {
            Self::AtFdcwdUnavailable
        } else {
            Self::Nonzero
        }
    }

    fn io<T>(value: &std::io::Result<T>) -> Self {
        use std::io::ErrorKind;
        match value {
            Ok(_) => Self::Ok,
            Err(error) => match error.kind() {
                ErrorKind::NotFound => Self::NotFound,
                ErrorKind::PermissionDenied => Self::PermissionDenied,
                ErrorKind::Interrupted => Self::Interrupted,
                _ => Self::OtherIo,
            },
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct PeerFixtureTrace {
    calls: Vec<(PeerFixtureCall, Option<PeerFixtureEnd>)>,
    complete: bool,
}

#[cfg(target_os = "linux")]
impl PeerFixtureTrace {
    fn observe<T>(
        &mut self,
        call: PeerFixtureCall,
        run: impl FnOnce() -> T,
        classify: impl FnOnce(&T) -> PeerFixtureEnd,
    ) -> T {
        let id = self.calls.len();
        self.calls.push((call, None));
        let result = run();
        self.calls[id].1 = Some(classify(&result));
        result
    }
}

#[cfg(target_os = "linux")]
impl Drop for PeerFixtureTrace {
    fn drop(&mut self) {
        if !self.complete
            && std::thread::panicking()
            && !self.calls.is_empty()
            && self.calls.len() <= 8
            && let Ok(frame) = serde_json::to_string(&self.calls)
        {
            let _ = std::io::Write::write_fmt(
                &mut std::io::stderr().lock(),
                format_args!("COCKPIT_COLLABORATION_PEER_V1:{frame}\n"),
            );
        }
    }
}

#[cfg(target_os = "linux")]
fn fail_first_proc_cwd_observation_environment(
    root: &Path,
    peer_pid: u32,
    trace: &mut PeerFixtureTrace,
) -> Vec<(String, String)> {
    let source = root.join("observer-fault.c");
    let library = root.join("observer-fault.so");
    let counter = root.join("observer-fault-count");
    trace
        .observe(
            PeerFixtureCall::FixtureWrite,
            || {
                fs::write(
                    &source,
                    r#"#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/file.h>
#include <unistd.h>

ssize_t readlink(const char *path, char *buffer, size_t size) {
    const char *marker = getenv("AI_COCKPIT_OBSERVER_FAULT_COUNTER");
    const char *peer = getenv("AI_COCKPIT_OBSERVER_FAULT_PID");
    char expected[80];
    int expected_size = peer ? snprintf(expected, sizeof(expected), "/proc/%s/cwd", peer) : -1;
    if (marker && peer && expected_size > 0 &&
        (size_t)expected_size < sizeof(expected) && strcmp(path, expected) == 0) {
        int fd = open(marker, O_RDWR | O_CREAT, 0600);
        if (fd >= 0) {
            if (flock(fd, LOCK_EX) == 0) {
                char current = '0';
                (void)read(fd, &current, 1);
                if (current < '0' || current > '9') current = '0';
                int count = current - '0';
                (void)lseek(fd, 0, SEEK_SET);
                char next = (char)('0' + count + 1);
                (void)write(fd, &next, 1);
                (void)flock(fd, LOCK_UN);
                (void)close(fd);
                if (count < 1) { errno = EIO; return -1; }
            } else (void)close(fd);
        }
    }
    return readlinkat(AT_FDCWD, path, buffer, size);
}
"#,
                )
            },
            PeerFixtureEnd::io,
        )
        .expect("write controlled procfs fault shim");
    let compile = trace
        .observe(
            PeerFixtureCall::CompilerCall,
            || {
                Command::new("cc")
                    .args(["-shared", "-fPIC", "-o"])
                    .arg(&library)
                    .arg(&source)
                    .output()
            },
            PeerFixtureEnd::io,
        )
        .expect("compile controlled procfs fault shim");
    let compiler_ok = trace.observe(
        PeerFixtureCall::CompilerStatus,
        || compile.status.success(),
        |ok| {
            if *ok {
                PeerFixtureEnd::Ok
            } else if compile.status.code().is_some() {
                PeerFixtureEnd::from_compiler_error(&compile.stderr)
            } else {
                PeerFixtureEnd::Signaled
            }
        },
    );
    assert!(
        compiler_ok,
        "C shim: {}",
        String::from_utf8_lossy(&compile.stderr)
    );
    vec![
        (
            "AI_COCKPIT_COMPOSITION_SUPERVISOR_TEST_HELPER".into(),
            "run".into(),
        ),
        ("LD_PRELOAD".into(), library.to_string_lossy().into_owned()),
        (
            "AI_COCKPIT_OBSERVER_FAULT_COUNTER".into(),
            counter.to_string_lossy().into_owned(),
        ),
        ("AI_COCKPIT_OBSERVER_FAULT_PID".into(), peer_pid.to_string()),
    ]
}

#[cfg(target_os = "linux")]
fn defer_successful_composition_cleanup(
    store: &CoordinationStore,
    input: CompositionInput,
    fault: &WorktreeRemoveFault,
) -> (
    cockpit_verification::CompositionAttempt,
    PathBuf,
    PathBuf,
    PathBuf,
) {
    let executable = std::env::current_exe().expect("controlled test helper path");
    let first = run_admitted_composition_with_supervisor_environment(
        store,
        "WI-CONSUMER",
        1,
        input.clone(),
        &executable,
        &fault.supervisor_environment,
    )
    .expect("first formal composition");
    persist_composition_attempt_snapshot(&fault.repository_root, "old-attempt", &first);
    let (attempt_path, attempt) = fs::read_dir(store.root().join("compositions"))
        .expect("composition attempts")
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if !path
                .extension()
                .is_some_and(|extension| extension == "json")
            {
                return None;
            }
            let bytes = fs::read(&path).ok()?;
            let value: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
            (value["attemptId"].as_str() == Some(first.attempt_id.as_str()))
                .then_some((path, value))
        })
        .next()
        .expect("persisted first attempt matches its exact ID");
    let diagnostic = format!(
        "first attempt diagnostics: fixture_owner={}\nfirst={first:#?}\npersisted={attempt:#}",
        fault.repository_root.display()
    );
    assert_eq!(
        first.execution_outcome,
        cockpit_verification::CompositionExecutionOutcome::Passed,
        "first execution must pass; {diagnostic}"
    );
    assert!(first.execution_evidence_complete, "{diagnostic}");
    assert_eq!(
        first.cleanup_disposition,
        cockpit_verification::CompositionCleanupDisposition::Deferred,
        "first attempt must be explicitly deferred; {diagnostic}"
    );
    assert!(
        !first.passed,
        "Deferred is not a passing terminal; {diagnostic}"
    );
    assert!(
        !first.is_coherent_successful_terminal(),
        "Deferred cannot be reused as a terminal result; {diagnostic}"
    );
    assert!(
        first
            .supervisor_receipt
            .as_ref()
            .is_some_and(|receipt| receipt.attempt_id == first.attempt_id),
        "old attempt must retain its exact supervisor termination binding; {diagnostic}"
    );
    assert!(
        first
            .supervisor_receipt
            .as_ref()
            .is_some_and(|receipt| receipt.descendants_reaped_to_echild),
        "old attempt must retain owned descendant termination proof; {diagnostic}"
    );
    assert_eq!(attempt["failure"], "composition_cleanup_deferred");
    assert_eq!(attempt["attemptId"], first.attempt_id);
    assert_eq!(attempt["executionOutcome"], "passed");
    assert_eq!(attempt["cleanupDisposition"], "deferred");
    assert_eq!(attempt["passed"], first.passed);

    let old_worktree = Path::new(
        attempt["isolatedWorktree"]
            .as_str()
            .expect("old worktree path"),
    )
    .to_path_buf();
    assert_eq!(first.isolated_worktree, old_worktree.to_string_lossy());
    assert!(
        old_worktree.is_dir(),
        "deferred worktree must remain on disk; {diagnostic}"
    );
    assert_eq!(
        fs::read_to_string(&fault.target_worktree_path_file)
            .expect("wrapper captured the first formal worktree")
            .trim(),
        old_worktree.to_string_lossy(),
        "injection target must bind to the old worktree; {diagnostic}"
    );
    let cleanup = first.cleanup.as_ref().expect("deferred cleanup evidence");
    assert_eq!(attempt["cleanup"]["attempted"], cleanup.attempted);
    assert_eq!(attempt["cleanup"]["removed"], cleanup.removed);
    assert_eq!(
        attempt["cleanup"]["error"].as_str(),
        cleanup.error.as_deref()
    );
    match cleanup.error.as_deref() {
        Some(error) if error.contains("injected one-time worktree cleanup refusal") => {
            assert!(
                cleanup.attempted,
                "injected Git refusal must be attempted; {diagnostic}"
            );
            assert_eq!(
                fs::read_to_string(&fault.injected_worktree_path_file)
                    .expect("injected old worktree path marker")
                    .trim(),
                old_worktree.to_string_lossy(),
                "injection marker must name the old worktree; {diagnostic}"
            );
        }
        Some(error) if error.starts_with("verifier_process_state_unknown:") => {
            assert!(
                !cleanup.attempted,
                "observer Err must defer before cleanup; {diagnostic}"
            );
            assert!(
                !fault.injected_worktree_path_file.exists(),
                "observer Err must not consume the Git cleanup injection; {diagnostic}"
            );
            assert!(
                first
                    .supervisor_receipt
                    .as_ref()
                    .is_some_and(|receipt| receipt.descendants_reaped_to_echild),
                "observer Err cannot stand in for owned termination proof; {diagnostic}"
            );
        }
        _ => panic!(
            "Deferred must name the injected Git refusal or a pre-cleanup observer Err; {diagnostic}"
        ),
    }
    let old_marker = old_worktree.join(".deferred-tree-marker");
    fs::write(&old_marker, "retain this deferred tree\n").expect("write old tree marker");
    let registered_worktrees = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(&fault.repository_root)
        .output()
        .expect("list deferred worktrees");
    assert!(registered_worktrees.status.success(), "{diagnostic}");
    assert!(
        String::from_utf8_lossy(&registered_worktrees.stdout)
            .lines()
            .any(|line| line == format!("worktree {}", old_worktree.display())),
        "old Deferred worktree registration must remain; {diagnostic}"
    );

    (first, attempt_path, old_worktree, old_marker)
}

#[test]
fn composition_supervisor_test_helper_entry() {
    let Ok(mode) = std::env::var("AI_COCKPIT_COMPOSITION_SUPERVISOR_TEST_HELPER") else {
        return;
    };
    if mode == "exit-before-ready" {
        const MAX_LAUNCH_BYTES: u64 = 8 * 1024 * 1024;
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        let reader = std::thread::spawn(move || {
            let stdin = std::io::stdin();
            let mut bounded = std::io::Read::take(stdin.lock(), MAX_LAUNCH_BYTES + 1);
            let mut frame = Vec::new();
            let result =
                std::io::BufRead::read_until(&mut bounded, b'\n', &mut frame).map(|_| frame);
            let _ = sender.send(result);
        });
        let mut frame = receiver
            .recv_timeout(std::time::Duration::from_secs(10))
            .expect("bounded before-Ready Launch read")
            .expect("read before-Ready Launch");
        reader.join().expect("Launch reader exited");
        assert!(frame.len() <= MAX_LAUNCH_BYTES as usize);
        assert_eq!(frame.pop(), Some(b'\n'), "complete Launch frame");
        let launch: cockpit_verification::CompositionSupervisorLaunch =
            serde_json::from_slice(&frame).expect("typed before-Ready Launch");
        fs::write(
            launch
                .repository_root
                .join("target/before-ready-launch.json"),
            serde_json::to_vec(&(std::process::id(), &launch)).expect("serialize consumed Launch"),
        )
        .expect("record consumed Launch and actual helper PID");
        return;
    }
    if mode == "revoke-generation-before-ready" {
        let root = std::env::var_os("AI_COCKPIT_COMPOSITION_REVOKE_ROOT")
            .expect("revocation test repository root");
        let work_item_id = std::env::var("AI_COCKPIT_COMPOSITION_REVOKE_WORK_ITEM")
            .expect("revocation test Work Item");
        let store = store(Path::new(&root));
        let mut registration = store
            .inspect()
            .expect("inspect registration before revocation")
            .registrations
            .into_iter()
            .find(|registration| registration.work_item_id == work_item_id)
            .expect("revoked Work Item registration");
        registration.generation += 1;
        store
            .register(registration)
            .expect("advance Work Item generation before Ready");
    }
    if mode == "identity-observation-error" {
        let path = std::env::var_os("AI_COCKPIT_SUPERVISOR_IDENTITY_PID_FILE")
            .expect("identity observer test PID file");
        fs::write(path, std::process::id().to_string()).expect("write supervisor PID marker");
    }
    #[cfg(target_os = "linux")]
    let interrupt = std::env::var_os("AI_COCKPIT_TEST_INTERRUPT_OBSERVATION")
        .filter(|path| !Path::new(path).exists())
        .map(|observation| {
            let on_start = mode == "interrupt-at-verifier-start";
            std::thread::spawn(move || {
                use std::time::{Duration, Instant};
                let observation = PathBuf::from(observation);
                let root = observation
                    .parent()
                    .and_then(Path::parent)
                    .expect("fixture repository");
                let directory = store(root).root().join("compositions");
                let deadline = Instant::now() + Duration::from_secs(15);
                loop {
                    let verifier = fs::read_dir(&directory)
                        .into_iter()
                        .flatten()
                        .filter_map(Result::ok)
                        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "json"))
                        .filter_map(|entry| fs::read(entry.path()).ok())
                        .filter_map(|bytes| {
                            serde_json::from_slice::<cockpit_verification::CompositionAttempt>(
                                &bytes,
                            )
                            .ok()
                        })
                        .filter(|attempt| attempt.owner_pid == Some(std::process::id()))
                        .find_map(|attempt| {
                            if on_start && attempt.active_execution_node.is_some() {
                                return Some("start".to_owned());
                            }
                            let identity = attempt.active_process_group_identity?;

                            let observed =
                                cockpit_verification::observe_composition_process_identity(
                                    identity.leader_pid,
                                )
                                .ok()?;
                            (observed.start_time_ticks == Some(identity.leader_start_time_ticks))
                                .then(|| identity.leader_pid.to_string())
                        });
                    if let Some(pid) = verifier {
                        fs::write(&observation, pid).expect("observe actual verifier PID");
                        assert!(
                            Command::new("kill")
                                .args(["-TERM", &std::process::id().to_string()])
                                .status()
                                .expect("signal this isolated supervisor")
                                .success()
                        );
                        break;
                    }
                    assert!(Instant::now() < deadline, "wait for fixture verifier");
                    if on_start {
                        std::thread::yield_now();
                    } else {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            })
        });
    #[cfg(target_os = "linux")]
    if let Some(release) = std::env::var_os("AI_COCKPIT_TEST_SUPERVISOR_START_GATE") {
        let release = PathBuf::from(release);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !release
            .try_exists()
            .expect("inspect supervisor fixture gate")
        {
            assert!(
                std::time::Instant::now() < deadline,
                "release fixture supervisor"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(b"\n")
        .expect("terminate supervisor helper test prefix");
    stdout.flush().expect("flush supervisor helper test prefix");
    drop(stdout);
    cockpit_repository::run_composition_supervisor_stdio()
        .expect("controlled composition supervisor protocol");
    #[cfg(target_os = "linux")]
    if let Some(interrupt) = interrupt {
        interrupt.join().expect("verifier interruption observed");
    }
}

fn store(root: &Path) -> CoordinationStore {
    CoordinationStore::open(&GitRepository::discover(root).unwrap(), runtime()).unwrap()
}

fn contract_digest(root: &Path, work_item_id: &str) -> Digest {
    if !root.join(".ai/cockpit.toml").exists() {
        attach(root).expect("attach repository");
    }
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    if !path.exists() {
        start_work_item_with_options(
            root,
            work_item_id,
            "collaboration test",
            "bind dependency admission to observed facts",
            &[".ai/**".into(), "README.md".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                out_of_scope: vec!["target/**".into()],
                acceptance_criteria: vec!["admission remains bounded".into()],
                ..WorkItemStartOptions::default()
            },
        )
        .expect("start test Work Item");
    }
    let value: serde_json::Value =
        serde_json::from_slice(&fs::read(path).expect("Contract bytes")).expect("Contract JSON");
    cockpit_protocol::digest_json(&value).expect("Contract digest")
}

fn declare_required_checks(root: &Path, work_item_id: &str, checks: &[String]) {
    contract_digest(root, work_item_id);
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("Contract bytes")).expect("Contract JSON");
    contract["verification"] = serde_json::Value::Array(
        checks
            .iter()
            .map(|check| serde_json::json!({"check": check, "required": true}))
            .collect(),
    );
    fs::write(
        path,
        serde_json::to_vec_pretty(&contract).expect("serialize typed Contract checks"),
    )
    .expect("write typed Contract checks");
}

#[cfg(not(target_os = "macos"))]
fn declare_required_check_coverage(
    root: &Path,
    work_item_id: &str,
    check: &str,
    scenarios: &[&str],
    constraints: &[&str],
) {
    contract_digest(root, work_item_id);
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let mut contract: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("Contract bytes")).expect("Contract JSON");
    contract["verification"] = serde_json::json!([{
        "check": check,
        "required": true,
        "coversScenarios": scenarios,
        "coversConstraints": constraints,
    }]);
    fs::write(
        path,
        serde_json::to_vec_pretty(&contract).expect("serialize coverage-bound check"),
    )
    .expect("write coverage-bound Contract check");
}

fn declaration(
    root: &Path,
    provided: &[(&str, OutcomeStage)],
    consumed: &[(&str, &str, OutcomeStage)],
) -> CollaborationDeclaration {
    let head = GitRepository::discover(root)
        .expect("discover")
        .topology()
        .expect("topology")
        .head
        .expect("head");
    CollaborationDeclaration {
        provided_outcomes: provided
            .iter()
            .map(|(outcome_id, stage)| ProvidedOutcome {
                outcome_id: (*outcome_id).into(),
                interface_contract: format!("{outcome_id}-interface"),
                behavior_contract: "stable behavior".into(),
                published_head: head.clone(),
                stage: *stage,
                evidence_refs: vec!["target/outcome.json".into()],
            })
            .collect(),
        consumed_outcomes: consumed
            .iter()
            .map(|(provider, outcome_id, minimum_stage)| ConsumedOutcome {
                provider_work_item_id: (*provider).into(),
                outcome_id: (*outcome_id).into(),
                minimum_stage: *minimum_stage,
                verification_required: false,
            })
            .collect(),
        resource_claims: Vec::new(),
        integration_responsibility: IntegrationResponsibility {
            responsible_work_item_id: "WI-CONSUMER".into(),
            target_branch: "main".into(),
            composition_order: Vec::new(),
            rationale: "test".into(),
        },
        composition_verification: Default::default(),
    }
}

#[test]
#[ignore = "spawned by the receipt regression"]
fn native_verification_receipt_child_entry() {}

fn native_verification_receipt_command(id: &str) -> VerificationCommand {
    let executable = std::env::current_exe().expect("native verification child");
    VerificationCommand::new(
        id,
        executable.to_str().expect("UTF-8 native child path"),
        [
            "--ignored",
            "--exact",
            "native_verification_receipt_child_entry",
        ]
        .map(str::to_owned)
        .into(),
        VerificationReusePolicy::NeverReuse,
    )
}

fn record_typed_verification(root: &Path, work_item_id: &str) {
    let evidence_path = root
        .join(".ai/evidence")
        .join(format!("{work_item_id}.verification.json"));
    if evidence_path.exists() {
        fs::remove_file(&evidence_path).expect("remove invalid placeholder evidence");
    }
    let contract = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    preflight_work_item(root, &contract).expect("preflight for verification evidence");
    checkpoint_work_item(root, work_item_id).expect("checkpoint for verification evidence");
    let receipt = execute_bounded(
        vec![native_verification_receipt_command(
            "collaboration-evidence",
        )],
        1,
    )
    .expect("execute evidence check");
    assert!(receipt.passed);
    assert_eq!(receipt.processes_spawned, 1);
    assert_eq!(receipt.results.len(), 1);
    assert_eq!(receipt.results[0].node_id, "collaboration-evidence");
    assert!(!receipt.results[0].reused);
    let receipt = serde_json::to_value(receipt).expect("serialize typed receipt");
    record_verification(
        root,
        work_item_id,
        &receipt,
        env!("CARGO_PKG_VERSION"),
        &runtime_digest(),
    )
    .expect("record typed verification evidence");
}

fn publish_verification_outcome(
    store: &CoordinationStore,
    _root: &Path,
    work_item_id: &str,
    generation: u64,
    outcome_id: &str,
) {
    publish_outcome(store, work_item_id, generation, outcome_id)
        .expect("publish generation-bound verification outcome");
}

fn registration(
    root: &Path,
    work_item_id: &str,
    generation: u64,
    mut declaration: CollaborationDeclaration,
) -> WorktreeRegistration {
    let contract_digest = contract_digest(root, work_item_id);
    let topology = GitRepository::discover(root)
        .expect("discover")
        .topology()
        .expect("topology");
    if declaration
        .integration_responsibility
        .responsible_work_item_id
        == "WI-CONSUMER"
        && work_item_id != "WI-CONSUMER"
    {
        declaration
            .integration_responsibility
            .responsible_work_item_id = work_item_id.into();
    }
    WorktreeRegistration {
        schema_version: 1,
        repository_id: repository_id(root),
        work_item_id: work_item_id.into(),
        contract_digest,
        worktree_path: topology.repository_root.to_string_lossy().into_owned(),
        branch: topology.branch.expect("branch"),
        head: topology.head.expect("head"),
        generation,
        declaration,
        runtime: runtime(),
        environment: None,
    }
}

fn impact(root: &Path, work_item_id: &str, generation: u64, id: &str) -> CoordinationEvent {
    CoordinationEvent {
        schema_version: 1,
        event_id: id.into(),
        repository_id: repository_id(root),
        work_item_id: work_item_id.into(),
        generation,
        kind: CoordinationEventKind::Impact,
        source: "provider-outcome-changed".into(),
        evidence_refs: vec!["target/impact.json".into()],
        evidence_digests: Default::default(),
        outcome_ids: Vec::new(),
        environment_change: None,
    }
}

fn composition_action(work_item_id: &str) -> CollaborationAction {
    CollaborationAction {
        kind: CollaborationActionKind::Composition,
        consumer_work_item_id: work_item_id.into(),
        outcomes: Vec::new(),
    }
}

fn outcome_action(work_item_id: &str, outcomes: &[(&str, &str)]) -> CollaborationAction {
    CollaborationAction {
        kind: CollaborationActionKind::Composition,
        consumer_work_item_id: work_item_id.into(),
        outcomes: outcomes
            .iter()
            .map(
                |(provider_work_item_id, outcome_id)| cockpit_protocol::ProviderOutcomeKey {
                    provider_work_item_id: (*provider_work_item_id).into(),
                    outcome_id: (*outcome_id).into(),
                },
            )
            .collect(),
    }
}

fn composition_input(root: &Path, marker: &Path) -> CompositionInput {
    let topology = GitRepository::discover(root)
        .expect("discover")
        .topology()
        .expect("topology");
    let head = topology.head.expect("head");
    let identity = CompositionIdentity {
        source_digest: digest("source"),
        dependency_digest: digest("dependency"),
        interface_digest: digest("interface"),
        configuration_digest: digest("configuration"),
        toolchain_digest: digest("toolchain"),
        lockfile_digest: digest("lockfile"),
        generated_input_digest: digest("generated"),
        environment_digest: digest("environment"),
        verifier_digest: digest("verifier"),
        command_digest: digest("command"),
    };
    CompositionInput {
        repository_root: root.to_path_buf(),
        state_dir: root.join("target/composition-state"),
        binding: CompositionBinding {
            schema_version: 1,
            repository_id: repository_id(root),
            binding_id: "pause-test".into(),
            target_branch: topology.branch.expect("branch"),
            target_sha: head.clone(),
            participant_work_items: vec!["WI-CONSUMER".into()],
            participant_heads: vec![head],
            contract_digests: vec![contract_digest(root, "WI-CONSUMER")],
            verifier: runtime(),
        },
        identity,
        commands: vec![CompositionCommand {
            node_id: "marker".into(),
            program: "touch".into(),
            args: vec![marker.to_string_lossy().into_owned()],
            depends_on: Vec::new(),
            environment: Default::default(),
            input_paths: vec!["README.md".into()],
            covered_scenarios: Vec::new(),
            covered_constraints: Vec::new(),
        }],
        reusable_node_ids: Vec::new(),
        preconditions: vec![CompositionPrecondition::satisfied("identity-bound")],
        timeout_seconds: 1,
    }
}

fn runtime_context() -> RuntimeContext {
    RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: 1,
        runtime_digest: runtime_digest(),
    }
}

#[test]
#[cfg(target_os = "macos")]
fn composition_requires_full_descendant_supervision_before_spawning_on_mac() {
    let root = repository();
    let store = store(root.path());
    let marker = root.path().join("mac-composition-must-not-run");
    declare_required_checks(
        root.path(),
        "WI-CONSUMER",
        &[format!("touch {}", marker.display())],
    );
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");
    let mut input = composition_input(root.path(), &marker);
    input.identity.command_digest = composition_commands_digest(&input.commands);
    let error = run_admitted_composition(&store, "WI-CONSUMER", 1, input)
        .expect_err("Mac cannot claim full descendant supervision");
    assert!(
        error
            .to_string()
            .contains("full-owned-descendant supervision is unsupported"),
        "unexpected refusal: {error}"
    );
    assert!(
        !marker.exists(),
        "refused composition must not spawn its command"
    );
}

#[test]
#[cfg(not(target_os = "macos"))]
fn shared_outcome_projects_composition_cleanup_and_actual_reuse() {
    let root = repository();
    #[cfg(target_os = "linux")]
    let root = PreserveTempDirOnPanic::new(root);
    let store = store(root.path());
    let marker = root.path().join("composition-marker");
    declare_required_checks(root.path(), "WI-CONSUMER", &["true".into()]);
    let mut consumer_declaration = declaration(root.path(), &[], &[]);
    consumer_declaration.composition_verification.reusable_nodes = vec!["marker".into()];
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            consumer_declaration,
        ))
        .expect("register consumer");
    let mut input = composition_input(root.path(), &marker);
    input.commands[0].program = "true".into();
    input.commands[0].args.clear();
    input.identity.command_digest = composition_commands_digest(&input.commands);

    let first = run_admitted_composition(&store, "WI-CONSUMER", 1, input.clone())
        .expect("first composition");
    assert!(first.passed, "first composition failed: {first:?}");
    assert_eq!(first.processes_spawned, 1, "initial verifier runs once");
    let first_projection =
        collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
    assert_eq!(first_projection.composition_state, "passed");
    assert_eq!(first_projection.target_merge_state, "merged");
    assert_eq!(first_projection.composition_applicability, "current");
    assert_eq!(first_projection.cleanup_state, "cleaned");
    assert!(first_projection.reusable_checks.is_empty());
    assert!(!first_projection.human_decision_required);

    drop(store);
    let store = crate::store(root.path());
    let second = run_admitted_composition(&store, "WI-CONSUMER", 1, input.clone())
        .expect("second composition");
    assert!(
        second.passed,
        "second composition failed: {second:#?}; first={first:#?}; input={input:#?}; fixture={}; store={}; projection={:#?}",
        root.path().display(),
        store.root().display(),
        collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context()),
    );
    assert_eq!(
        second.processes_spawned,
        if cfg!(unix) { 0 } else { 1 },
        "unexpected reuse spawn count: second={second:#?}; first={first:#?}; fixture={}",
        root.path().display(),
    );
    #[cfg(target_os = "linux")]
    {
        assert_eq!(second.binding, first.binding);
        assert_eq!(
            second.execution_records[0]
                .predecessor_attempt_id
                .as_deref(),
            Some(first.attempt_id.as_str())
        );
        assert!(second.supervisor_receipt.as_ref().is_some_and(|receipt| {
            receipt.attempt_id == second.attempt_id
                && receipt.execution_records_digest
                    == cockpit_verification::execution_records_digest(&second.execution_records)
        }));
    }
    let second_projection =
        collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
    assert_eq!(
        second_projection.reusable_checks,
        if cfg!(unix) {
            vec!["marker"]
        } else {
            Vec::new()
        }
    );
    assert!(!second_projection.human_decision_required);
}

#[cfg(target_os = "linux")]
fn composition_sleep_fixture(root: &Path, seconds: u64) -> CompositionInput {
    let store = store(root);
    declare_required_checks(root, "WI-CONSUMER", &[format!("sleep {seconds}")]);
    let mut declaration = declaration(root, &[], &[]);
    declaration.composition_verification.reusable_nodes = vec!["marker".into()];
    store
        .register(registration(root, "WI-CONSUMER", 1, declaration))
        .expect("register consumer");
    let mut input = composition_input(root, &root.join("not-used"));
    input.commands[0].program = "sleep".into();
    input.commands[0].args = vec![seconds.to_string()];
    input.identity.command_digest = composition_commands_digest(&input.commands);
    input.timeout_seconds = 10;
    input
}

#[cfg(target_os = "linux")]
#[test]
fn concurrent_composition_requests_run_the_same_verifier_once() {
    let root = repository();
    let input = composition_sleep_fixture(root.path(), 1);
    let barrier = std::sync::Barrier::new(2);
    let gate = root.path().join("target/allow-supervisor-ready");
    let executable = std::env::current_exe().expect("fixture supervisor executable");
    let (send, receive) = std::sync::mpsc::channel();
    let store = store(root.path());
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                let store = crate::store(root.path());
                barrier.wait();
                let result = run_admitted_composition_with_supervisor_environment(
                    &store,
                    "WI-CONSUMER",
                    1,
                    input.clone(),
                    &executable,
                    &[
                        (
                            "AI_COCKPIT_COMPOSITION_SUPERVISOR_TEST_HELPER".into(),
                            "run".into(),
                        ),
                        (
                            "AI_COCKPIT_TEST_SUPERVISOR_START_GATE".into(),
                            gate.to_string_lossy().into_owned(),
                        ),
                    ],
                );
                send.send(result).expect("report completed request");
            });
        }
        let racing = receive.recv_timeout(std::time::Duration::from_secs(10));
        fs::write(&gate, b"ready").expect("release the first supervisor");
        let racing = racing.expect("one caller returns while the first supervisor is held");
        let error = racing.expect_err("second request cannot race the pending registration");
        let cockpit_repository::CollaborationExecutionError::Coordination(
            cockpit_repository::CoordinationError::CompositionScopeConflict {
                owning_work_item_id,
                owning_attempt_id,
                subject,
                human_action_required,
                ..
            },
        ) = error
        else {
            panic!("the pending registered owner must supply an exact scope conflict: {error}");
        };
        assert_eq!(owning_work_item_id, "WI-CONSUMER");
        assert_eq!(subject, "participant WI-CONSUMER");
        assert!(!human_action_required, "the live owner is still running");
        let executed = receive
            .recv_timeout(std::time::Duration::from_secs(20))
            .expect("first caller returns")
            .expect("first request executes");
        assert_eq!(owning_attempt_id, executed.attempt_id);
        assert_eq!(executed.processes_spawned, 1);
        assert!(executed.is_coherent_successful_terminal());
        assert!(executed.supervisor_receipt.as_ref().is_some_and(|receipt| {
            receipt.attempt_id == executed.attempt_id
                && receipt.repository_id == executed.binding.repository_id
                && receipt.execution_records_digest
                    == cockpit_verification::execution_records_digest(&executed.execution_records)
        }));
        let directory = store.root().join("compositions");
        let attempt_count = |path: &Path| {
            fs::read_dir(path)
                .expect("durable records directory")
                .map(|entry| entry.expect("durable record").path())
                .filter(|path| {
                    path.extension()
                        .is_some_and(|extension| extension == "json")
                })
                .count()
        };
        assert_eq!(attempt_count(&directory), 1, "only one attempt is recorded");
        assert_eq!(
            attempt_count(&directory.join("supervisors")),
            1,
            "the competing caller never registered a supervisor"
        );
    });
}

#[cfg(target_os = "linux")]
#[test]
fn interrupted_started_verifier_remains_unknown_after_reopen() {
    use cockpit_verification::CompositionExecutionOutcome;

    let root = repository();
    let input = composition_sleep_fixture(root.path(), 1);
    let observation = root.path().join("target/started-verifier.pid");
    let store = store(root.path());
    let executable = std::env::current_exe().expect("fixture supervisor executable");
    let first = run_admitted_composition_with_supervisor_environment(
        &store,
        "WI-CONSUMER",
        1,
        input.clone(),
        &executable,
        &[
            (
                "AI_COCKPIT_COMPOSITION_SUPERVISOR_TEST_HELPER".into(),
                "run".into(),
            ),
            (
                "AI_COCKPIT_TEST_INTERRUPT_OBSERVATION".into(),
                observation.to_string_lossy().into_owned(),
            ),
        ],
    )
    .expect("real supervisor reports an interrupted result");
    let pid: u32 = fs::read_to_string(observation)
        .expect("independent start observation")
        .parse()
        .expect("observed process ID");
    assert!(pid > 0);
    assert_eq!(first.owner_termination_signal, Some(15));
    assert_eq!(first.processes_spawned, 1);
    assert_eq!(
        first.execution_outcome,
        CompositionExecutionOutcome::Unknown
    );
    assert!(!first.execution_evidence_complete);
    assert!(first.supervisor_receipt.as_ref().is_some_and(|receipt| {
        receipt.attempt_id == first.attempt_id
            && receipt.generation == 1
            && receipt.repository_id == first.binding.repository_id
    }));

    let directory = store.root().join("compositions");
    let first_path = fs::read_dir(&directory)
        .expect("composition state")
        .map(|entry| entry.expect("composition state entry").path())
        .find(|path| {
            cockpit_verification::composition_attempt_record_name_matches(path, &first.attempt_id)
        })
        .expect("original durable attempt");
    let original = fs::read(&first_path).expect("original attempt bytes");
    let persisted: cockpit_verification::CompositionAttempt =
        serde_json::from_slice(&original).expect("original durable result");
    assert_eq!(persisted.supervisor_receipt, first.supervisor_receipt);
    assert_eq!(persisted.processes_spawned, 1);

    drop(store);
    let reopened = crate::store(root.path());
    let projection =
        collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
    assert!(
        projection.next_action.contains("will not repeat"),
        "{projection:?}"
    );
    assert!(
        projection.next_action.contains(&first.attempt_id),
        "{projection:?}"
    );
    assert!(!projection.human_decision_required);
    let denied = cockpit_repository::run_admitted_composition_with_retry(
        &reopened,
        "WI-CONSUMER",
        1,
        input.clone(),
        Some(&first.attempt_id),
    )
    .expect_err("the exact interrupted predecessor cannot prove termination");
    assert!(
        matches!(
            denied,
            cockpit_repository::CollaborationExecutionError::Coordination(
                cockpit_repository::CoordinationError::RecoveryRequired(ref reason)
            ) if reason.contains(&first.attempt_id)
                && reason.contains("cannot prove that the original supervisor and its owned processes stopped")
        ),
        "{denied}"
    );
    for _ in 0..2 {
        let retry = run_admitted_composition(&reopened, "WI-CONSUMER", 1, input.clone());
        let error = retry
            .expect_err("a started verification with unknown result requires reconciliation")
            .to_string();
        assert!(error.contains(&first.attempt_id), "{error}");
        assert!(error.contains("unknown result"), "{error}");
    }
    assert_eq!(
        fs::read(first_path).expect("original attempt remains"),
        original
    );
    assert_eq!(
        fs::read_dir(directory.join("supervisors"))
            .expect("supervisor registrations")
            .count(),
        1,
        "unknown replay must not register another supervisor"
    );
    let (attempt_count, actual_starts) = fs::read_dir(directory)
        .expect("composition state after reopen")
        .map(|entry| entry.expect("composition state entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .map(|path| {
            let bytes = fs::read(path).expect("durable attempt");
            let attempt: cockpit_verification::CompositionAttempt =
                serde_json::from_slice(&bytes).expect("durable attempt JSON");
            attempt.processes_spawned
        })
        .fold((0, 0), |(attempts, starts), spawned| {
            (attempts + 1, starts + spawned)
        });
    assert_eq!(
        attempt_count, 1,
        "unknown replay must not record another attempt"
    );
    assert_eq!(
        actual_starts, 1,
        "interruption must not launch another verifier"
    );
}

#[test]
fn composition_tracking_uses_the_current_bound_receipt_without_starting_execution() {
    use cockpit_verification::composition::{
        CompositionCleanupDisposition, CompositionExecutionOutcome,
    };
    assert_bound_composition_tracking(
        CompositionExecutionOutcome::Unknown,
        CompositionCleanupDisposition::Deferred,
        true,
    );
}

#[test]
fn known_composition_failure_with_retained_cleanup_reuses_read_only_tracking() {
    use cockpit_verification::composition::{
        CompositionCleanupDisposition, CompositionExecutionOutcome,
    };
    assert_bound_composition_tracking(
        CompositionExecutionOutcome::Failed,
        CompositionCleanupDisposition::Retained,
        true,
    );
    assert_bound_composition_tracking(
        CompositionExecutionOutcome::Failed,
        CompositionCleanupDisposition::Cleaned,
        false,
    );
}

fn assert_bound_composition_tracking(
    execution_outcome: cockpit_verification::composition::CompositionExecutionOutcome,
    cleanup_disposition: cockpit_verification::composition::CompositionCleanupDisposition,
    needs_tracking: bool,
) {
    use cockpit_verification::composition::{
        CompositionCleanup, CompositionCleanupDisposition, CompositionExecutionOutcome,
        CompositionExecutionRecord, ReuseDecision, ReuseDecisionKind, execution_records_digest,
    };
    use cockpit_verification::{
        CompositionAttempt, CompositionProcessIdentity, CompositionSupervisorBackend,
        CompositionSupervisorReceipt, new_supervised_composition_attempt_id,
    };

    let root = repository();
    let store = store(root.path());
    let marker = root.path().join("tracking-does-not-start-the-verifier");
    declare_required_checks(root.path(), "WI-CONSUMER", &["true".into()]);
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            2,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register current generation");
    let input = composition_input(root.path(), &marker);
    let process_identity = CompositionProcessIdentity {
        process_id: 1,
        start_time_ticks: None,
        process_group_id: None,
        session_id: None,
    };
    let directory = store.root().join("compositions");
    fs::create_dir(&directory).unwrap();
    let outcome =
        || collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());

    let execution_known = execution_outcome == CompositionExecutionOutcome::Failed;
    let cleaned = cleanup_disposition == CompositionCleanupDisposition::Cleaned;
    let execution_records = if execution_known {
        let node = &input.commands[0];
        vec![CompositionExecutionRecord {
            node_id: node.node_id.clone(),
            program: node.program.clone(),
            args: node.args.clone(),
            identity_digest: digest("fixture node"),
            spawned: true,
            reused: false,
            passed: false,
            exit_code: Some(7),
            termination_signal: None,
            stdout: String::new(),
            stderr: String::new(),
            output_digest: digest("fixture output"),
            timed_out: false,
            predecessor_attempt_id: None,
        }]
    } else {
        Vec::new()
    };
    for (ordinal, generation) in [None, Some(1), Some(2)].into_iter().enumerate() {
        let nonce = format!("tracking-synthetic-{ordinal}");
        let attempt_id = new_supervised_composition_attempt_id(&input, &nonce);
        let supervisor_receipt = generation.map(|generation| CompositionSupervisorReceipt {
            schema_version: 1,
            backend: CompositionSupervisorBackend::LinuxSubreaper,
            attempt_id: attempt_id.clone(),
            run_nonce: nonce.clone(),
            generation,
            registered_scope: None,
            owner: process_identity.clone(),
            supervisor: process_identity.clone(),
            linux_boot_id: None,
            environment_digest: digest("synthetic process environment"),
            runtime_version: input.binding.verifier.runtime_version.clone(),
            runtime_digest: input.binding.verifier.runtime_digest.clone(),
            repository_id: input.binding.repository_id.clone(),
            target_sha: input.binding.target_sha.clone(),
            snapshot_digest: digest("synthetic snapshot"),
            command_plan_digest: composition_commands_digest(&input.commands),
            input_environment_digest: digest("synthetic input environment"),
            execution_records_digest: execution_records_digest(&execution_records),
            descendants_reaped_to_echild: false,
        });
        let child = CompositionAttempt {
            schema_version: 3,
            attempt_id: attempt_id.clone(),
            binding: input.binding.clone(),
            identity: input.identity.clone(),
            preconditions: input.preconditions.clone(),
            isolated_worktree: "synthetic-owned-worktree".into(),
            text_conflicts: Vec::new(),
            execution_records: execution_records.clone(),
            processes_spawned: 1,
            reuse_decision: ReuseDecision {
                kind: ReuseDecisionKind::Execute,
                reason: "synthetic uncertain result".into(),
                predecessor_attempt_id: None,
            },
            passed: false,
            failure: Some(if execution_known {
                "command_failed:exit=Some(7)".into()
            } else {
                "synthetic test fixture".into()
            }),
            execution_outcome,
            execution_evidence_complete: execution_known,
            supervisor_receipt,
            cleanup_disposition,
            owner_termination_signal: None,
            cleanup: execution_known.then(|| CompositionCleanup {
                attempted: cleaned,
                removed: cleaned,
                error: (!cleaned).then(|| "owned cleanup is unconfirmed".into()),
            }),
            recorded_at_unix_nanos: ordinal as u128 + 1,
            owner_pid: Some(1),
            process_observation_schema_version: 1,
            active_execution_node: (!cleaned).then(|| input.commands[0].node_id.clone()),
            active_process_group_id: None,
            active_process_group_identity: None,
            owned_tree_termination_unknown: !cleaned,
        };
        let mut filename = String::from("composition-");
        for byte in attempt_id.bytes() {
            use std::fmt::Write as _;
            write!(filename, "{byte:02x}").unwrap();
        }
        let record = directory.join(format!("{filename}.json"));
        let original = serde_json::to_vec(&child).unwrap();
        fs::write(&record, &original).unwrap();
        let observed = outcome();
        assert_eq!(observed.execution_outcome, execution_outcome);
        assert_eq!(observed.execution_evidence_complete, execution_known);
        assert_eq!(observed.cleanup_disposition, cleanup_disposition);
        assert!(!observed.human_decision_required, "{observed:#?}");
        if needs_tracking {
            assert!(observed.next_action.contains(&attempt_id), "{observed:#?}");
            assert!(
                observed
                    .next_action
                    .to_ascii_lowercase()
                    .contains("independent work can continue"),
                "{observed:#?}"
            );
            if execution_known {
                assert!(
                    observed.next_action.contains("recorded execution result"),
                    "{observed:#?}"
                );
                assert!(
                    observed.next_action.contains("cleanup is unconfirmed"),
                    "{observed:#?}"
                );
                assert!(
                    !observed.next_action.contains("unknown result"),
                    "{observed:#?}"
                );
                assert!(
                    !observed.next_action.contains("--retry-attempt"),
                    "{observed:#?}"
                );
            } else {
                assert!(
                    observed.next_action.contains("will not repeat"),
                    "{observed:#?}"
                );
            }
        } else {
            assert!(
                !observed.next_action.contains("track-unknown-composition"),
                "{observed:#?}"
            );
            assert!(
                !observed.next_action.contains("cleanup is unconfirmed"),
                "{observed:#?}"
            );
        }
        assert!(
            store.inspect().unwrap().requests.is_empty(),
            "Outcome does not write a request"
        );
        let result =
            cockpit_repository::track_unknown_composition(&store, "WI-CONSUMER", &attempt_id);
        if generation == Some(2) && needs_tracking {
            assert!(
                observed.next_action.contains("track-unknown-composition"),
                "{observed:#?}"
            );
            let tracked = result.expect("persist tracking for the exact current receipt");
            assert_eq!(tracked.target_generation, 2);
            assert_eq!(tracked.state, CoordinationRequestState::Requested);
            assert_eq!(store.inspect().unwrap().requests, vec![tracked]);
            let tracked_outcome = outcome();
            assert!(tracked_outcome.next_action.contains("Cockpit is tracking"));
            assert_eq!(tracked_outcome.execution_outcome, execution_outcome);
            assert_eq!(tracked_outcome.cleanup_disposition, cleanup_disposition);
            if execution_known {
                assert!(
                    tracked_outcome
                        .next_action
                        .contains("execution result is recorded")
                );
                assert!(
                    !tracked_outcome
                        .next_action
                        .contains("result remains unknown")
                );
            }
        } else {
            assert!(
                !observed.next_action.contains("track-unknown-composition"),
                "{observed:#?}"
            );
            if needs_tracking {
                assert!(
                    observed.next_action.contains("next normal Outcome read"),
                    "{observed:#?}"
                );
            }
            let refusal =
                result.expect_err("missing, stale or cleaned receipts cannot register tracking");
            assert!(
                refusal.to_string().contains("next normal Outcome read"),
                "{refusal}"
            );
            assert!(store.inspect().unwrap().requests.is_empty());
        }
        assert_eq!(fs::read(&record).unwrap(), original);
        assert!(!marker.exists());
        if generation == Some(2) && execution_known && needs_tracking {
            let requests = store.inspect().unwrap().requests;
            let mut cleaned_attempt = child;
            cleaned_attempt.cleanup_disposition = CompositionCleanupDisposition::Cleaned;
            cleaned_attempt.cleanup = Some(CompositionCleanup {
                attempted: true,
                removed: true,
                error: None,
            });
            cleaned_attempt.active_execution_node = None;
            cleaned_attempt.owned_tree_termination_unknown = false;
            let cleaned_bytes = serde_json::to_vec(&cleaned_attempt).unwrap();
            fs::write(&record, &cleaned_bytes).unwrap();
            let rechecked = outcome();
            assert_eq!(
                rechecked.execution_outcome,
                CompositionExecutionOutcome::Failed
            );
            assert_eq!(
                rechecked.cleanup_disposition,
                CompositionCleanupDisposition::Cleaned
            );
            assert!(
                rechecked.next_action.contains("has a recorded result"),
                "{rechecked:#?}"
            );
            assert!(
                !rechecked.next_action.contains("cleanup is unconfirmed"),
                "{rechecked:#?}"
            );
            assert_eq!(store.inspect().unwrap().requests, requests);
            assert_eq!(fs::read(record).unwrap(), cleaned_bytes);
            assert!(!marker.exists());
        }
    }
}

#[cfg(target_os = "linux")]
#[test]
fn composition_outcome_recheck_observes_running_and_later_completion() {
    use std::time::{Duration, Instant};

    let root = repository();
    let input = composition_sleep_fixture(root.path(), 6);
    let store = store(root.path());
    store
        .register(registration(
            root.path(),
            "WI-UNRELATED",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register independent Work Item");
    std::thread::scope(|scope| {
        let original =
            scope.spawn(|| run_admitted_composition(&store, "WI-CONSUMER", 1, input.clone()));
        let deadline = Instant::now() + Duration::from_secs(10);
        let observed = loop {
            let current =
                collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
            if current.next_action.contains("is still running") {
                break current;
            }
            assert!(
                Instant::now() < deadline,
                "wait for running attempt: {current:?}"
            );
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(
            observed
                .next_action
                .contains("Independent work can continue")
        );
        let attempt = observed
            .next_action
            .strip_prefix("Composition attempt ")
            .and_then(|text| text.split_whitespace().next())
            .expect("Outcome identifies the selected attempt");
        assert!(observed.next_action.contains("track-unknown-composition"));
        let stale = cockpit_repository::run_admitted_composition_with_retry(
            &store,
            "WI-CONSUMER",
            1,
            input.clone(),
            Some("selection-while-in-progress"),
        )
        .expect_err("a made-up predecessor cannot select the live attempt");
        assert!(
            matches!(stale, cockpit_repository::CollaborationExecutionError::Coordination(
                cockpit_repository::CoordinationError::RecoveryRequired(ref reason)
            ) if reason.contains("the selected attempt is no longer current")),
            "{stale}"
        );
        let refused = cockpit_repository::run_admitted_composition_with_retry(
            &store,
            "WI-CONSUMER",
            1,
            input.clone(),
            Some(attempt),
        )
        .expect_err("the exact running attempt cannot grant a retry");
        assert!(
            matches!(refused, cockpit_repository::CollaborationExecutionError::Coordination(
                cockpit_repository::CoordinationError::RecoveryRequired(ref reason)
            ) if reason.contains(attempt) && reason.contains("is still running") && reason.contains("cannot prove that the original supervisor and its owned processes stopped")),
            "{refused}"
        );
        let pause = cockpit_repository::pause_unknown_composition(&store, "WI-CONSUMER", attempt)
            .expect_err("the exact running attempt cannot be confirmed paused");
        assert!(
            matches!(pause, cockpit_repository::CoordinationError::RecoveryRequired(ref reason)
                if reason.contains(attempt)
                    && reason.contains("is still running")
                    && reason.contains("cannot prove that the original supervisor and its owned processes stopped")),
            "{pause}"
        );
        assert!(store.inspect().unwrap().requests.is_empty());
        let tracked = cockpit_repository::track_unknown_composition(&store, "WI-CONSUMER", attempt)
            .expect("persist tracking without stopping the verifier");
        assert_eq!(tracked.state, CoordinationRequestState::Requested);
        assert_eq!(
            cockpit_repository::track_unknown_composition(&store, "WI-CONSUMER", attempt)
                .expect("same tracking request"),
            tracked
        );
        assert_eq!(store.inspect().unwrap().requests, vec![tracked.clone()]);
        assert!(
            acknowledge_pause(
                &store,
                &tracked.request_id,
                CoordinationRequestState::Acknowledged
            )
            .is_err()
        );
        let pending =
            collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
        assert!(
            pending.next_action.contains("Cockpit is tracking"),
            "{pending:?}"
        );
        assert!(pending.next_action.contains("next normal Outcome read"));
        assert_eq!(
            pending.execution_outcome,
            cockpit_verification::CompositionExecutionOutcome::Unknown
        );
        assert!(
            admit_collaboration_action(
                &store,
                "WI-UNRELATED",
                1,
                composition_action("WI-UNRELATED")
            )
            .expect("independent admission")
            .allowed
        );
        let blocked = run_admitted_composition(&store, "WI-CONSUMER", 1, input.clone())
            .expect_err("tracking cannot release the running attempt");
        assert!(
            matches!(blocked, cockpit_repository::CollaborationExecutionError::Coordination(
                cockpit_repository::CoordinationError::RecoveryRequired(ref reason)
            ) if reason.contains(attempt) && reason.contains("is still running")),
            "{blocked}"
        );
        let completed = original.join().unwrap().expect("same attempt returned");
        assert!(observed.next_action.contains(&completed.attempt_id));
        assert_eq!(completed.processes_spawned, 1);
        let final_outcome =
            collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
        assert_eq!(
            final_outcome.execution_outcome,
            cockpit_verification::CompositionExecutionOutcome::Passed
        );
        assert!(final_outcome.execution_evidence_complete);
        assert!(
            final_outcome.next_action.contains("has a recorded result"),
            "{final_outcome:?}"
        );
        assert!(final_outcome.next_action.contains(&tracked.request_id));
    });
}

#[cfg(target_os = "linux")]
#[test]
fn stopped_safe_composition_retries_once_with_explicit_predecessor() {
    use cockpit_repository::CompositionLaunchOptions;

    let root = repository();
    let store = store(root.path());
    declare_required_checks(root.path(), "WI-CONSUMER", &["true".into()]);
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register isolated composition");
    let mut input = composition_input(root.path(), &root.path().join("unused"));
    input.commands[0].program = "true".into();
    input.commands[0].args.clear();
    input.commands[0].input_paths.clear();
    input.identity.command_digest = composition_commands_digest(&input.commands);

    let signal_observation = root.path().join("target/start-signal");
    let environment = [
        (
            "AI_COCKPIT_COMPOSITION_SUPERVISOR_TEST_HELPER".into(),
            "interrupt-at-verifier-start".into(),
        ),
        (
            "AI_COCKPIT_TEST_INTERRUPT_OBSERVATION".into(),
            signal_observation.to_string_lossy().into_owned(),
        ),
    ];
    let executable = std::env::current_exe().expect("isolated supervisor executable");
    let arguments = [
        "--exact".into(),
        "composition_supervisor_test_helper_entry".into(),
        "--nocapture".into(),
    ];
    let run = |store: &CoordinationStore, retry_attempt| {
        cockpit_repository::run_admitted_composition_with_supervisor_executable(
            store,
            "WI-CONSUMER",
            1,
            input.clone(),
            &executable,
            &arguments,
            CompositionLaunchOptions {
                environment: &environment,
                retry_attempt,
            },
        )
    };
    let prior = run(&store, None).expect("interrupted isolated composition");
    assert!(signal_observation.is_file());
    assert_eq!(prior.owner_termination_signal, Some(15), "{prior:#?}");
    assert_eq!(prior.processes_spawned, 1, "{prior:#?}");
    assert_eq!(
        prior.execution_outcome,
        cockpit_verification::CompositionExecutionOutcome::Unknown
    );
    let hint = collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
    assert!(hint.next_action.contains("--retry-attempt"), "{hint:?}");
    let directory = store.root().join("compositions");
    let records = || {
        fs::read_dir(&directory)
            .expect("attempt records")
            .map(|entry| entry.expect("record").path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .collect::<Vec<_>>()
    };
    let original = records().pop().expect("old attempt file");
    let original_bytes = fs::read(&original).expect("old attempt bytes");
    let mut different_input = input.clone();
    different_input.commands[0]
        .input_paths
        .push("README.md".into());
    different_input.identity.command_digest =
        composition_commands_digest(&different_input.commands);
    let mismatch = cockpit_repository::run_admitted_composition_with_supervisor_executable(
        &store,
        "WI-CONSUMER",
        1,
        different_input,
        &executable,
        &arguments,
        CompositionLaunchOptions {
            environment: &environment,
            retry_attempt: Some(&prior.attempt_id),
        },
    )
    .expect_err("a different composition input cannot claim this attempt's retry");
    assert!(
        mismatch.to_string().contains("Request refused:"),
        "{mismatch}"
    );
    assert_eq!(records().len(), 1);
    drop(store);

    let barrier = std::sync::Barrier::new(2);
    let results = std::thread::scope(|scope| {
        let retry = || {
            let reopened = crate::store(root.path());
            barrier.wait();
            run(&reopened, Some(prior.attempt_id.as_str()))
        };
        let one = scope.spawn(retry);
        let two = scope.spawn(retry);
        [one.join().unwrap(), two.join().unwrap()]
    });
    let successful = results
        .iter()
        .filter_map(|result| result.as_ref().ok())
        .collect::<Vec<_>>();
    assert_eq!(successful.len(), 1, "{results:#?}");
    let current = successful[0];
    assert_ne!(current.attempt_id, prior.attempt_id);
    assert_eq!(current.processes_spawned, 1);
    assert!(current.is_coherent_successful_terminal(), "{current:#?}");
    assert_eq!(
        current.reuse_decision.predecessor_attempt_id.as_deref(),
        Some(prior.attempt_id.as_str())
    );
    assert!(
        run(&crate::store(root.path()), Some(&prior.attempt_id))
            .expect_err("the exact old attempt cannot publish a second retry")
            .to_string()
            .contains("no longer current")
    );
    assert_eq!(records().len(), 2);
    assert_eq!(fs::read(original).unwrap(), original_bytes);
}

#[cfg(not(target_os = "macos"))]
fn assert_unreleased_parent_failure(
    store: &CoordinationStore,
    input: &CompositionInput,
    owner: &cockpit_verification::CompositionProcessIdentity,
    child_pid: u32,
    phase: &str,
    diagnostic: &str,
    error: &cockpit_repository::CollaborationExecutionError,
) -> cockpit_verification::CompositionParentView {
    use cockpit_verification::{
        CompositionAttempt, CompositionParentCatalog, CompositionParentEvent,
        CompositionParentObservation, CompositionSupervisorReceipt,
    };

    let read_records = |directory: &Path| {
        let entries = match fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
            Err(error) => panic!("read native fixture {}: {error}", directory.display()),
        };
        let mut records = entries
            .map(|entry| entry.expect("native fixture directory entry").path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .map(|path| {
                let bytes = fs::read(&path).expect("native fixture record bytes");
                (path, bytes)
            })
            .collect::<Vec<_>>();
        records.sort_by(|left, right| left.0.cmp(&right.0));
        records
    };
    let compositions = store.root().join("compositions");
    let child_records = read_records(&compositions);
    let parent_records = read_records(&compositions.join("parent-observations"));
    let registration_records = read_records(&compositions.join("supervisors"));
    assert!(
        child_records.len() <= 1,
        "at most one immutable child attempt"
    );
    assert_eq!(
        parent_records.len(),
        2,
        "exactly one Failure and one Cleanup"
    );
    assert!(
        registration_records.is_empty(),
        "failure precedes registration"
    );
    let observations = parent_records
        .iter()
        .map(|(path, bytes)| {
            let observation: CompositionParentObservation =
                serde_json::from_slice(bytes).expect("typed native parent observation");
            observation
                .validate()
                .expect("native observation identity and content digest");
            let digest = observation.observation_id.to_string();
            let filename = format!(
                "{}.json",
                digest.strip_prefix("sha256:").expect("SHA-256 ID")
            );
            assert_eq!(
                path.file_name().and_then(|name| name.to_str()),
                Some(filename.as_str())
            );
            let identity = &observation.facts.identity;
            assert_eq!(identity.binding, input.binding);
            assert_eq!(identity.launch_input_identity, input.identity);
            assert_eq!(identity.generation, 1);
            assert_eq!(&identity.owner, owner);
            assert_eq!(identity.child_pid, child_pid);
            assert!(identity.observed_supervisor.is_none());
            assert!(identity.registered_receipt.is_none());
            assert!(!identity.run_nonce.is_empty());
            assert_eq!(
                identity.attempt_id,
                cockpit_verification::new_supervised_composition_attempt_id(
                    input,
                    &identity.run_nonce,
                )
            );
            assert_eq!(
                identity.command_plan_digest,
                composition_commands_digest(&input.commands)
            );
            let environments = input
                .commands
                .iter()
                .map(|command| (&command.node_id, &command.environment))
                .collect::<Vec<_>>();
            assert_eq!(
                identity.input_environment_digest,
                Digest::sha256_bytes(
                    &serde_json::to_vec(&environments).expect("command environments")
                )
            );
            observation
        })
        .collect::<Vec<_>>();
    let failure = observations
        .iter()
        .find(|observation| {
            matches!(
                observation.facts.event,
                CompositionParentEvent::Failure { .. }
            )
        })
        .expect("one native Failure");
    let cleanup = observations
        .iter()
        .find(|observation| {
            matches!(
                observation.facts.event,
                CompositionParentEvent::Cleanup { .. }
            )
        })
        .expect("one native Cleanup");
    assert_eq!(failure.facts.identity, cleanup.facts.identity);
    assert_eq!(
        failure.facts.event,
        CompositionParentEvent::Failure {
            phase: phase.into(),
            diagnostic: diagnostic.into(),
            release_may_have_been_delivered: false,
        }
    );
    let CompositionParentEvent::Cleanup {
        failure_observation_id,
        facts,
    } = &cleanup.facts.event
    else {
        unreachable!("selected Cleanup")
    };
    assert_eq!(failure_observation_id, &failure.observation_id);
    assert_eq!(facts.child_reaped, Some(true));
    assert!(
        facts.diagnostic.is_none(),
        "cleanup must retain no diagnostic: {facts:?}"
    );
    assert!(
        failure.facts.observed_at_unix_nanos
            >= failure.facts.identity.attempt_started_at_unix_nanos
    );
    assert!(cleanup.facts.observed_at_unix_nanos >= failure.facts.observed_at_unix_nanos);
    let cockpit_repository::CollaborationExecutionError::Coordination(
        CoordinationError::RecoveryRequired(detail),
    ) = error
    else {
        panic!("native observations must publish successfully: {error:?}");
    };
    assert_eq!(
        detail,
        &format!(
            "{diagnostic}; cleanup pid={child_pid} reaped={:?} exit={:?} signal={:?} actions={:?} diagnostic={:?}; Composition attempt {} never released verifier execution, and the original supervisor was reaped. Cockpit can continue through the normal composition invocation for this Work Item and generation; no separate retry approval or new work item is needed.",
            facts.child_reaped,
            facts.exit_code,
            facts.termination_signal,
            facts.actions,
            facts.diagnostic,
            failure.facts.identity.attempt_id
        )
    );

    let attempts = child_records
        .iter()
        .map(|(path, bytes)| {
            let attempt: CompositionAttempt =
                serde_json::from_slice(bytes).expect("native child attempt");
            assert!(
                cockpit_verification::composition_attempt_record_name_matches(
                    path,
                    &attempt.attempt_id,
                )
            );
            assert_eq!(attempt.attempt_id, failure.facts.identity.attempt_id);
            assert_eq!(attempt.binding, input.binding);
            assert_eq!(attempt.owner_pid, Some(child_pid));
            assert!(!attempt.passed);
            assert_eq!(attempt.processes_spawned, 0);
            assert!(attempt.execution_records.is_empty());
            assert_eq!(
                attempt.execution_outcome,
                cockpit_verification::CompositionExecutionOutcome::Unknown
            );
            assert!(!attempt.execution_evidence_complete);
            assert!(!attempt.is_coherent_successful_terminal());
            attempt
        })
        .collect::<Vec<_>>();
    let registrations = registration_records
        .iter()
        .map(|(_, bytes)| {
            serde_json::from_slice::<CompositionSupervisorReceipt>(bytes)
                .expect("native registration")
        })
        .collect();
    let catalog =
        CompositionParentCatalog::from_native_observations(attempts.clone(), observations.clone())
            .expect("full native fixture catalog")
            .with_native_registrations(registrations)
            .expect("full native fixture registration catalog");
    let attempt_id = &failure.facts.identity.attempt_id;
    let view = catalog
        .view_for_attempt(attempt_id)
        .expect("exact parent view");
    for readback in [
        catalog
            .view_for_attempt(attempt_id)
            .expect("exact readback"),
        catalog
            .latest_for_work_item("WI-CONSUMER")
            .expect("latest Work Item readback"),
        catalog
            .latest_for_binding(&input.binding)
            .expect("latest binding readback"),
    ] {
        assert_eq!(&readback.attempt_id, attempt_id);
        assert_eq!(readback.binding, input.binding);
        assert!(readback.has_parent_failure());
        assert!(
            !readback.parent_context_valid,
            "full catalog must deny predecessor reuse"
        );
        assert_eq!(readback.parent_failures, vec![failure.clone()]);
        assert_eq!(readback.parent_cleanup, vec![cleanup.clone()]);
        assert_eq!(readback.child_attempt, attempts.first().cloned());
    }
    let projection =
        collaboration_outcome_projection(&input.repository_root, "WI-CONSUMER", &runtime_context());
    assert_eq!(projection.composition_state, "unknown");
    assert_eq!(
        projection.execution_outcome,
        cockpit_verification::CompositionExecutionOutcome::Unknown
    );
    assert!(!projection.execution_evidence_complete);
    assert!(projection.reusable_checks.is_empty());
    let expected_unknown = if view.child_attempt.is_some() {
        format!("composition_parent_observation:{attempt_id}")
    } else {
        format!("composition_parent_observation_without_child:{attempt_id}")
    };
    assert!(
        projection.unknowns.contains(&expected_unknown),
        "{projection:?}"
    );
    assert!(
        !projection
            .unknowns
            .iter()
            .any(|unknown| unknown.starts_with("composition_projection:"))
    );
    for (path, bytes) in child_records
        .iter()
        .chain(&parent_records)
        .chain(&registration_records)
    {
        assert_eq!(
            &fs::read(path).expect("readback preserves original native bytes"),
            bytes
        );
    }
    assert_eq!(read_records(&compositions), child_records);
    assert_eq!(
        read_records(&compositions.join("parent-observations")),
        parent_records
    );
    assert_eq!(
        read_records(&compositions.join("supervisors")),
        registration_records
    );
    view
}

#[cfg(not(target_os = "macos"))]
#[test]
fn supervisor_exit_before_ready_records_unknown_without_spawning_verifier() {
    let root = repository();
    let store = store(root.path());
    let marker = root.path().join("must-not-exist");
    declare_required_checks(
        root.path(),
        "WI-CONSUMER",
        &[format!("touch {}", marker.display())],
    );
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");
    let mut input = composition_input(root.path(), &marker);
    input.commands[0].program = "touch".into();
    input.commands[0].args = vec![marker.to_string_lossy().into_owned()];
    input.identity.command_digest = composition_commands_digest(&input.commands);

    let owner = cockpit_verification::current_composition_process_identity().expect("actual owner");
    let error = run_admitted_composition_with_supervisor_mode(
        &store,
        "WI-CONSUMER",
        1,
        input.clone(),
        "exit-before-ready",
    )
    .expect_err("a supervisor that exits before Ready must block verifier execution");
    assert!(
        !marker.exists(),
        "verifier command ran before supervisor release"
    );
    let launch_bytes = fs::read(root.path().join("target/before-ready-launch.json"))
        .expect("consumed native Launch snapshot");
    let (supervisor_pid, launch): (u32, cockpit_verification::CompositionSupervisorLaunch) =
        serde_json::from_slice(&launch_bytes).expect("typed consumed Launch and helper PID");
    assert_eq!(launch.work_item_id, "WI-CONSUMER");
    assert_eq!(launch.generation, 1);
    assert_eq!(launch.owner, owner);
    assert_eq!(launch.repository_root, input.repository_root);
    assert_eq!(
        launch.runtime_version,
        input.binding.verifier.runtime_version
    );
    assert_eq!(launch.runtime_digest, input.binding.verifier.runtime_digest);
    assert_eq!(launch.input.binding, input.binding);
    assert_eq!(launch.input.identity, input.identity);
    assert_eq!(launch.input.commands, input.commands);
    assert_eq!(launch.input.state_dir, store.root().join("compositions"));
    let diagnostic = CoordinationError::RecoveryRequired(
        "composition protocol closed before a complete message".into(),
    )
    .to_string();
    let view = assert_unreleased_parent_failure(
        &store,
        &input,
        &owner,
        supervisor_pid,
        "ready_read",
        &diagnostic,
        &error,
    );
    assert_eq!(view.attempt_id, launch.attempt_id);
    assert_eq!(
        view.parent_failures[0].facts.identity.run_nonce,
        launch.run_nonce
    );
    assert!(
        view.child_attempt.is_none(),
        "helper exited before recording a child attempt"
    );
    let cockpit_verification::CompositionParentEvent::Cleanup { facts, .. } =
        &view.parent_cleanup[0].facts.event
    else {
        unreachable!("typed Cleanup")
    };
    assert_eq!(facts.exit_code, Some(0));
    assert!(facts.termination_signal.is_none());
    assert!(
        facts.actions.is_empty(),
        "before-Ready cleanup facts: {facts:?}"
    );
    #[cfg(unix)]
    {
        let mut status = 0;
        let waited =
            unsafe { libc::waitpid(supervisor_pid as libc::pid_t, &mut status, libc::WNOHANG) };
        let wait_error = std::io::Error::last_os_error().raw_os_error();
        assert_eq!(waited, -1, "before-Ready supervisor must already be reaped");
        assert_eq!(wait_error, Some(libc::ECHILD));
    }

    #[cfg(target_os = "linux")]
    {
        drop(store);
        let reopened = crate::store(root.path());
        let recovered = run_admitted_composition(&reopened, "WI-CONSUMER", 1, input)
            .expect("safe unreleased retry");
        assert!(
            recovered.is_coherent_successful_terminal(),
            "safe retry must complete: {recovered:#?}"
        );
        assert_eq!(recovered.processes_spawned, 1);
        assert!(marker.is_file());
        assert_ne!(recovered.attempt_id, launch.attempt_id);
        assert!(
            recovered
                .supervisor_receipt
                .as_ref()
                .is_some_and(|receipt| receipt.attempt_id == recovered.attempt_id)
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn supervisor_identity_observation_error_reaps_before_return() {
    const INNER: &str = "AI_COCKPIT_SUPERVISOR_IDENTITY_TEST_INNER";
    if std::env::var_os(INNER).is_some() {
        let root = repository();
        let store = store(root.path());
        let marker = root.path().join("identity-observation-must-not-run");
        declare_required_checks(
            root.path(),
            "WI-CONSUMER",
            &[format!("touch {}", marker.display())],
        );
        store
            .register(registration(
                root.path(),
                "WI-CONSUMER",
                1,
                declaration(root.path(), &[], &[]),
            ))
            .expect("register consumer");
        let mut input = composition_input(root.path(), &marker);
        input.commands[0].program = "touch".into();
        input.commands[0].args = vec![marker.to_string_lossy().into_owned()];
        input.identity.command_digest = composition_commands_digest(&input.commands);

        let owner =
            cockpit_verification::current_composition_process_identity().expect("actual owner");
        let result = run_admitted_composition_with_supervisor_mode(
            &store,
            "WI-CONSUMER",
            1,
            input.clone(),
            "identity-observation-error",
        );
        let pid_file = std::env::var_os("AI_COCKPIT_SUPERVISOR_IDENTITY_PID_FILE")
            .expect("supervisor PID file path");
        let supervisor_pid = fs::read_to_string(pid_file)
            .expect("supervisor PID marker")
            .trim()
            .parse::<libc::pid_t>()
            .expect("supervisor PID");
        let error = result.expect_err("identity observer error must block verifier execution");

        let mut status = 0;
        let waited = unsafe { libc::waitpid(supervisor_pid, &mut status, libc::WNOHANG) };
        let reaped_before_return =
            waited == -1 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ECHILD);
        if !reaped_before_return && waited == 0 {
            unsafe {
                libc::kill(supervisor_pid, libc::SIGKILL);
                libc::waitpid(supervisor_pid, &mut status, 0);
            }
        }
        assert!(
            reaped_before_return,
            "supervisor {supervisor_pid} must be reaped before returning the observer error"
        );
        assert!(error.to_string().contains("Permission denied"), "{error:?}");
        assert!(
            !marker.exists(),
            "verifier command ran after supervisor identity observation failed"
        );

        let diagnostic = CoordinationError::RecoveryRequired(format!(
            "read Linux process identity for {supervisor_pid}: {}",
            std::io::Error::from_raw_os_error(libc::EACCES),
        ))
        .to_string();
        let view = assert_unreleased_parent_failure(
            &store,
            &input,
            &owner,
            supervisor_pid as u32,
            "ready_identity",
            &diagnostic,
            &error,
        );
        let cockpit_verification::CompositionParentEvent::Cleanup { facts, .. } =
            &view.parent_cleanup[0].facts.event
        else {
            unreachable!("typed Cleanup")
        };
        let sigint = format!("SIGINT(pid={supervisor_pid})");
        match (facts.exit_code, facts.termination_signal) {
            (Some(101), None) => assert!(
                facts.actions.is_empty() || facts.actions == vec![sigint],
                "normal helper failure must retain its actual cleanup actions: {facts:?}"
            ),
            (None, Some(libc::SIGINT)) => assert_eq!(facts.actions, vec![sigint]),
            _ => panic!("unexpected identity-observer helper cleanup: {facts:?}"),
        }
        if let Some(attempt) = view.child_attempt {
            assert_eq!(
                attempt.failure.as_deref(),
                Some("composition supervisor control channel closed before release"),
                "the child's original cause must remain independent of the parent observer error"
            );
            assert!(attempt.supervisor_receipt.is_none());
            assert_eq!(
                attempt.reuse_decision.kind,
                cockpit_verification::ReuseDecisionKind::Unknown
            );
        }
        return;
    }

    let fixture = tempfile::tempdir().expect("fault shim directory");
    let source = fixture.path().join("identity-observer-fault.c");
    let library = fixture.path().join("identity-observer-fault.so");
    let pid_file = fixture.path().join("supervisor.pid");
    fs::write(
        &source,
        r#"#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/syscall.h>
#include <sys/types.h>
#include <unistd.h>

static int injected_failure = 0;

static pid_t marked_supervisor_pid(void) {
    const char *path = getenv("AI_COCKPIT_SUPERVISOR_IDENTITY_PID_FILE");
    if (!path) return -1;
    int fd = (int)syscall(SYS_openat, AT_FDCWD, path, O_RDONLY, 0);
    if (fd < 0) return -1;
    char value[32] = {0};
    ssize_t size = syscall(SYS_read, fd, value, sizeof(value) - 1);
    syscall(SYS_close, fd);
    return size > 0 ? (pid_t)strtol(value, NULL, 10) : -1;
}

static int injected_openat(int dirfd, const char *path, int flags, mode_t mode) {
    pid_t target = marked_supervisor_pid();
    char expected[80];
    int size = target > 0 ? snprintf(expected, sizeof(expected), "/proc/%ld/stat", (long)target) : -1;
    if (target > 0 && getpid() != target && size > 0 &&
        (size_t)size < sizeof(expected) && strcmp(path, expected) == 0 &&
        __sync_bool_compare_and_swap(&injected_failure, 0, 1)) {
        errno = EACCES;
        return -1;
    }
    return (int)syscall(SYS_openat, dirfd, path, flags, mode);
}

int openat(int dirfd, const char *path, int flags, ...) {
    mode_t mode = 0;
    if (flags & O_CREAT) { va_list args; va_start(args, flags); mode = va_arg(args, mode_t); va_end(args); }
    return injected_openat(dirfd, path, flags, mode);
}
int openat64(int dirfd, const char *path, int flags, ...) {
    mode_t mode = 0;
    if (flags & O_CREAT) { va_list args; va_start(args, flags); mode = va_arg(args, mode_t); va_end(args); }
    return injected_openat(dirfd, path, flags, mode);
}
int open(const char *path, int flags, ...) {
    mode_t mode = 0;
    if (flags & O_CREAT) { va_list args; va_start(args, flags); mode = va_arg(args, mode_t); va_end(args); }
    return injected_openat(AT_FDCWD, path, flags, mode);
}
int open64(const char *path, int flags, ...) {
    mode_t mode = 0;
    if (flags & O_CREAT) { va_list args; va_start(args, flags); mode = va_arg(args, mode_t); va_end(args); }
    return injected_openat(AT_FDCWD, path, flags, mode);
}
"#,
    )
    .expect("write controlled identity-observer fault shim");
    let compile = Command::new("cc")
        .args(["-shared", "-fPIC", "-o"])
        .arg(&library)
        .arg(&source)
        .output()
        .expect("compile controlled identity-observer fault shim");
    assert!(
        compile.status.success(),
        "C shim: {}",
        String::from_utf8_lossy(&compile.stderr)
    );
    let output = Command::new(std::env::current_exe().expect("test executable"))
        .args([
            "--exact",
            "supervisor_identity_observation_error_reaps_before_return",
            "--nocapture",
        ])
        .env(INNER, "1")
        .env("AI_COCKPIT_SUPERVISOR_IDENTITY_PID_FILE", &pid_file)
        .env("LD_PRELOAD", &library)
        .output()
        .expect("run isolated identity-observer fault test");
    assert!(
        output.status.success(),
        "isolated fault test failed\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[cfg(not(target_os = "macos"))]
fn legacy_incomplete_composition_attempts_project_unknown_execution() {
    let root = repository();
    let store = store(root.path());
    let marker = root.path().join("legacy-composition-marker");
    declare_required_checks(root.path(), "WI-CONSUMER", &["true".into()]);
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");
    let mut input = composition_input(root.path(), &marker);
    input.commands[0].program = "true".into();
    input.commands[0].args.clear();
    input.commands[0].input_paths.clear();
    input.identity.command_digest = composition_commands_digest(&input.commands);
    let attempt =
        run_admitted_composition(&store, "WI-CONSUMER", 1, input).expect("create source attempt");
    let attempt_path = fs::read_dir(store.root().join("compositions"))
        .expect("composition attempts")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
                && fs::read(path)
                    .ok()
                    .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
                    .is_some_and(|value| value["attemptId"] == attempt.attempt_id)
        })
        .expect("persisted composition attempt");

    for failure in [
        "in_progress",
        "verifier_process_state_unknown:cannot inspect process identity",
    ] {
        let mut legacy: serde_json::Value =
            serde_json::from_slice(&fs::read(&attempt_path).expect("attempt bytes"))
                .expect("attempt JSON");
        legacy["schemaVersion"] = serde_json::json!(2);
        legacy["passed"] = serde_json::json!(false);
        legacy["failure"] = serde_json::json!(failure);
        for field in [
            "executionOutcome",
            "executionEvidenceComplete",
            "supervisorReceipt",
            "cleanupDisposition",
        ] {
            legacy
                .as_object_mut()
                .expect("attempt object")
                .remove(field);
        }
        fs::write(
            &attempt_path,
            serde_json::to_vec_pretty(&legacy).expect("serialize legacy attempt"),
        )
        .expect("write legacy attempt");

        let projection =
            collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
        assert_eq!(
            projection.execution_outcome,
            cockpit_verification::CompositionExecutionOutcome::Unknown,
            "legacy failure {failure:?} must not be promoted to an execution failure"
        );
        assert!(!projection.execution_evidence_complete);
        assert_eq!(
            projection.composition_state,
            if failure == "in_progress" {
                "in_progress"
            } else {
                "unknown"
            }
        );
    }
}

#[test]
#[cfg(not(target_os = "macos"))]
fn revoked_admission_after_registration_persists_receipt_and_allows_a_later_retry() {
    let root = repository();
    let store = store(root.path());
    let marker = root.path().join("revoked-composition-must-not-run");
    declare_required_checks(
        root.path(),
        "WI-CONSUMER",
        &[format!("touch {}", marker.display())],
    );
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");
    let mut input = composition_input(root.path(), &marker);
    input.commands[0].program = "touch".into();
    input.commands[0].args = vec![marker.to_string_lossy().into_owned()];
    input.identity.command_digest = composition_commands_digest(&input.commands);

    let error = run_admitted_composition_with_supervisor_mode(
        &store,
        "WI-CONSUMER",
        1,
        input.clone(),
        "revoke-generation-before-ready",
    )
    .expect_err("revoked generation must abort before verifier execution");
    assert!(error.to_string().contains("WI-CONSUMER"), "{error:?}");
    assert!(
        !marker.exists(),
        "verifier spawned after admission revocation"
    );

    let attempt_path = fs::read_dir(store.root().join("compositions"))
        .expect("composition attempt records")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .expect("durable aborted attempt");
    let attempt: cockpit_verification::CompositionAttempt =
        serde_json::from_slice(&fs::read(&attempt_path).expect("aborted attempt bytes"))
            .expect("aborted attempt JSON");
    assert_eq!(attempt.processes_spawned, 0);
    assert!(attempt.execution_records.is_empty());
    assert!(
        attempt
            .failure
            .as_deref()
            .is_some_and(|failure| failure.starts_with("supervisor_aborted_before_release:")),
        "revocation failure must remain auditable: {attempt:?}"
    );
    assert_eq!(
        attempt.execution_outcome,
        cockpit_verification::CompositionExecutionOutcome::Unknown
    );
    let receipt = attempt
        .supervisor_receipt
        .as_ref()
        .expect("aborted attempt keeps its registered supervisor receipt");
    let registration_dir = store.root().join("compositions/supervisors");
    let registered_receipt: cockpit_verification::CompositionSupervisorReceipt =
        fs::read_dir(&registration_dir)
            .expect("supervisor registration directory")
            .flatten()
            .map(|entry| entry.path())
            .find(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .map(|path| {
                serde_json::from_slice(&fs::read(path).expect("registration bytes"))
                    .expect("registration JSON")
            })
            .expect("durable registration");
    assert_eq!(receipt, &registered_receipt);

    let retry = run_admitted_composition(&store, "WI-CONSUMER", 2, input)
        .expect("a later admitted attempt reconciles the aborted registration");
    assert!(retry.passed, "later retry failed: {retry:?}");
    assert_ne!(retry.attempt_id, attempt.attempt_id);
}

#[cfg(target_os = "linux")]
#[test]
fn deferred_execution_projection_keeps_execution_and_cleanup_distinct() {
    let root = PreserveTempDirOnPanic::new(repository());
    let store = store(root.path());
    let marker = root.path().join("deferred-projection-marker");
    declare_required_checks(root.path(), "WI-CONSUMER", &["true".into()]);
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");
    let mut input = composition_input(root.path(), &marker);
    input.commands[0].program = "true".into();
    input.commands[0].args.clear();
    input.commands[0].input_paths.clear();
    input.identity.command_digest = composition_commands_digest(&input.commands);
    let fault = fail_first_worktree_remove_environment(root.path());
    let (attempt, _, _, _) = defer_successful_composition_cleanup(&store, input, &fault);

    assert_eq!(
        attempt.execution_outcome,
        cockpit_verification::CompositionExecutionOutcome::Passed
    );
    let projection =
        collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
    assert_eq!(projection.composition_state, "passed");
    assert_eq!(projection.cleanup_state, "deferred");
    assert_eq!(
        projection.execution_outcome,
        cockpit_verification::CompositionExecutionOutcome::Passed
    );
    assert!(projection.execution_evidence_complete);
    assert_eq!(
        projection.cleanup_disposition,
        cockpit_verification::CompositionCleanupDisposition::Deferred
    );
    assert!(projection.reusable_checks.is_empty());
}

#[cfg(target_os = "linux")]
#[test]
fn deferred_cleanup_retry_uses_a_fresh_attempt_and_preserves_the_old_tree() {
    let root = PreserveTempDirOnPanic::new(repository());
    let store = store(root.path());
    let marker = root.path().join("deferred-retry-marker");
    declare_required_checks(root.path(), "WI-CONSUMER", &["true".into()]);
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");
    let mut input = composition_input(root.path(), &marker);
    input.commands[0].program = "true".into();
    input.commands[0].args.clear();
    input.commands[0].input_paths.clear();
    input.identity.command_digest = composition_commands_digest(&input.commands);
    let fault = fail_first_worktree_remove_environment(root.path());
    let (first, old_attempt_path, old_worktree, old_marker) =
        defer_successful_composition_cleanup(&store, input.clone(), &fault);

    let active_scope_count = || {
        fs::read_dir(store.root().join("composition-scopes/active"))
            .expect("read active composition scope directory")
            .map(|entry| entry.expect("scope entry"))
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".scope.json"))
            .count()
    };
    assert_eq!(active_scope_count(), 1);
    let executable = std::env::current_exe().expect("controlled test helper path");
    let mut unsafe_input = input.clone();
    unsafe_input.commands[0]
        .input_paths
        .push("README.md".into());
    unsafe_input.identity.command_digest = composition_commands_digest(&unsafe_input.commands);
    let refusal = run_admitted_composition_with_supervisor_environment(
        &store,
        "WI-CONSUMER",
        1,
        unsafe_input,
        &executable,
        &fault.supervisor_environment,
    )
    .expect_err("wrong command effects are denied before acquisition");
    assert_deferred_command_refusal(refusal, &first.attempt_id);
    assert_eq!(
        active_scope_count(),
        1,
        "rejected request retains the original custody"
    );
    let second = run_admitted_composition_with_supervisor_environment(
        &store,
        "WI-CONSUMER",
        1,
        input,
        &executable,
        &fault.supervisor_environment,
    )
    .expect("safe retry creates a fresh formal attempt");
    assert_eq!(
        active_scope_count(),
        if second.is_coherent_successful_terminal() {
            0
        } else {
            2
        },
        "an unconfirmed fresh outcome must not drop custody of either claim"
    );
    let fresh_attempt_path =
        persist_composition_attempt_snapshot(root.path(), "fresh-attempt", &second);
    let diagnostic = format!(
        "fixture_owner={}\nold_attempt_snapshot={}\nfresh_attempt_snapshot={}\nold={first:#?}\nfresh={second:#?}",
        root.path().display(),
        old_attempt_path.display(),
        fresh_attempt_path.display(),
    );
    assert_ne!(
        first.attempt_id, second.attempt_id,
        "fresh attempt identity; {diagnostic}"
    );
    assert_ne!(
        first
            .supervisor_receipt
            .as_ref()
            .map(|receipt| &receipt.run_nonce),
        second
            .supervisor_receipt
            .as_ref()
            .map(|receipt| &receipt.run_nonce),
        "fresh nonce; {diagnostic}"
    );
    assert_eq!(
        second.identity, first.identity,
        "same bound source identity; {diagnostic}"
    );
    assert_eq!(
        second
            .supervisor_receipt
            .as_ref()
            .map(|receipt| receipt.attempt_id.as_str()),
        Some(second.attempt_id.as_str()),
        "fresh receipt must bind the fresh attempt; {diagnostic}"
    );
    assert_eq!(
        second.processes_spawned, 1,
        "no prior node result is reused; {diagnostic}"
    );
    assert_eq!(
        second.execution_records.len(),
        1,
        "one fresh command record; {diagnostic}"
    );
    assert!(
        second.execution_records[0].spawned,
        "fresh attempt spawned the command; {diagnostic}"
    );
    assert!(
        !second.execution_records[0].reused,
        "predecessor result was not reused; {diagnostic}"
    );
    assert!(
        second.execution_records[0].passed,
        "fresh command passed; {diagnostic}"
    );
    assert_eq!(
        second.execution_records[0].exit_code,
        Some(0),
        "fresh command exit; {diagnostic}"
    );
    assert_eq!(
        second.execution_outcome,
        cockpit_verification::CompositionExecutionOutcome::Passed,
        "execution evidence remains complete independent of cleanup; {diagnostic}"
    );
    assert!(
        second.execution_evidence_complete,
        "fresh execution evidence must be complete; {diagnostic}"
    );
    assert_eq!(
        second.reuse_decision.kind,
        cockpit_verification::ReuseDecisionKind::Execute,
        "deferred retry must execute; {diagnostic}"
    );
    assert_eq!(
        second.reuse_decision.predecessor_attempt_id.as_deref(),
        Some(first.attempt_id.as_str()),
        "fresh execution binds the old attempt as predecessor without reusing results; {diagnostic}"
    );
    assert_ne!(
        second.isolated_worktree, first.isolated_worktree,
        "fresh attempt must use a distinct worktree; {diagnostic}"
    );
    assert!(
        old_marker.is_file(),
        "deferred old tree must remain untouched; {diagnostic}"
    );
    let worktrees = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(root.path())
        .output()
        .expect("list worktrees");
    assert!(worktrees.status.success(), "{diagnostic}");
    let worktrees = String::from_utf8(worktrees.stdout).expect("worktree list UTF-8");
    assert!(
        worktrees
            .lines()
            .any(|line| line == format!("worktree {}", old_worktree.display())),
        "old deferred worktree registration must remain; {diagnostic}"
    );
    let old_cleanup_was_injected = fs::read_to_string(&fault.injected_worktree_path_file)
        .ok()
        .map(|path| path.trim().to_owned());
    if let Some(path) = old_cleanup_was_injected.as_deref() {
        assert_eq!(
            path,
            old_worktree.to_string_lossy(),
            "only the old attempt may consume the injection; {diagnostic}"
        );
    }
    let fresh_worktree = PathBuf::from(&second.isolated_worktree);
    let fresh_cleanup = second.cleanup.as_ref().expect("fresh cleanup record");
    match second.cleanup_disposition {
        cockpit_verification::CompositionCleanupDisposition::Cleaned => {
            assert!(second.passed, "cleaned fresh attempt passes; {diagnostic}");
            assert!(
                fresh_cleanup.attempted && fresh_cleanup.removed,
                "fresh cleanup record must prove cleanup; {diagnostic}"
            );
            assert!(
                fresh_cleanup.error.is_none(),
                "cleaned attempt has no cleanup error; {diagnostic}"
            );
            assert!(
                !fresh_worktree.exists(),
                "fresh worktree was cleaned; {diagnostic}"
            );
        }
        cockpit_verification::CompositionCleanupDisposition::Deferred => {
            assert!(
                !second.passed,
                "Deferred fresh attempt cannot pass; {diagnostic}"
            );
            assert!(
                !fresh_cleanup.attempted && !fresh_cleanup.removed,
                "observer Err must stop before cleanup; {diagnostic}"
            );
            assert!(
                fresh_cleanup
                    .error
                    .as_deref()
                    .is_some_and(|error| error.starts_with("verifier_process_state_unknown:")),
                "fresh Deferred must report the actual observer Err, never the old injection; {diagnostic}"
            );
            assert!(
                fresh_worktree.is_dir(),
                "fresh Deferred tree remains on disk; {diagnostic}"
            );
            assert!(
                worktrees
                    .lines()
                    .any(|line| line == format!("worktree {}", fresh_worktree.display())),
                "fresh Deferred worktree remains registered; {diagnostic}"
            );
            assert!(
                !second.is_coherent_successful_terminal(),
                "fresh Deferred result cannot be terminal or reusable; {diagnostic}"
            );
            let projection =
                collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
            assert_eq!(
                projection.composition_state, "passed",
                "Deferred fresh attempt retains its proved execution result; {diagnostic}"
            );
            assert_eq!(
                projection.cleanup_state, "deferred",
                "cleanup stays Deferred; {diagnostic}"
            );
            assert_eq!(
                projection.execution_outcome,
                cockpit_verification::CompositionExecutionOutcome::Passed,
                "execution remains separately observable; {diagnostic}"
            );
            assert!(
                projection.execution_evidence_complete,
                "complete execution evidence is retained; {diagnostic}"
            );
            assert!(
                projection.reusable_checks.is_empty(),
                "Deferred attempt cannot contribute reusable checks; {diagnostic}"
            );
        }
        other => panic!("fresh attempt has unexpected cleanup disposition {other:?}; {diagnostic}"),
    }
}

#[cfg(target_os = "linux")]
#[test]
fn external_observer_error_allows_only_a_fresh_safe_formal_retry() {
    enum FixtureStage {
        Setup,
        Peer,
        FirstExecution,
        FirstCleanup,
        FirstProjection,
        SecondExecution,
        FreshIdentity,
        RetainedWorktree,
        SecondCleanup,
    }

    struct FixturePhase(FixtureStage);

    impl Drop for FixturePhase {
        fn drop(&mut self) {
            if std::thread::panicking() {
                let _ = std::io::Write::write_all(&mut std::io::stderr().lock(), self.0.frame());
            }
        }
    }

    impl FixtureStage {
        fn frame(&self) -> &'static [u8] {
            match self {
                Self::Setup => b"COCKPIT_FIXTURE_UNWIND_V1:collaboration:setup\n",
                Self::Peer => b"COCKPIT_FIXTURE_UNWIND_V1:collaboration:peer\n",
                Self::FirstExecution => {
                    b"COCKPIT_FIXTURE_UNWIND_V1:collaboration:first_execution\n"
                }
                Self::FirstCleanup => b"COCKPIT_FIXTURE_UNWIND_V1:collaboration:first_cleanup\n",
                Self::FirstProjection => {
                    b"COCKPIT_FIXTURE_UNWIND_V1:collaboration:first_projection\n"
                }
                Self::SecondExecution => {
                    b"COCKPIT_FIXTURE_UNWIND_V1:collaboration:second_execution\n"
                }
                Self::FreshIdentity => b"COCKPIT_FIXTURE_UNWIND_V1:collaboration:fresh_identity\n",
                Self::RetainedWorktree => {
                    b"COCKPIT_FIXTURE_UNWIND_V1:collaboration:retained_worktree\n"
                }
                Self::SecondCleanup => b"COCKPIT_FIXTURE_UNWIND_V1:collaboration:second_cleanup\n",
            }
        }
    }

    let mut fixture_phase = FixturePhase(FixtureStage::Setup);
    use std::os::unix::fs::MetadataExt;

    struct ObserverPeer(std::process::Child);
    impl Drop for ObserverPeer {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    let root = PreserveTempDirOnPanic::new(repository());
    let store = store(root.path());
    let marker = root.path().join("observer-error-marker");
    declare_required_checks(root.path(), "WI-CONSUMER", &["true".into()]);
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");
    let mut input = composition_input(root.path(), &marker);
    input.commands[0].program = "true".into();
    input.commands[0].args.clear();
    input.commands[0].input_paths.clear();
    input.identity.command_digest = composition_commands_digest(&input.commands);
    fixture_phase.0 = FixtureStage::Peer;
    let mut trace = PeerFixtureTrace::default();
    let mut peer = ObserverPeer(
        trace
            .observe(
                PeerFixtureCall::Spawn,
                || Command::new("sleep").arg("30").spawn(),
                PeerFixtureEnd::io,
            )
            .expect("spawn bounded same-UID observer peer"),
    );
    let status = trace.observe(
        PeerFixtureCall::Status,
        || peer.0.try_wait(),
        |status| match status {
            Ok(None) => PeerFixtureEnd::Running,
            Ok(Some(_)) => PeerFixtureEnd::Exited,
            Err(_) => PeerFixtureEnd::io(status),
        },
    );
    assert!(status.expect("observer peer status").is_none());
    let metadata = trace
        .observe(
            PeerFixtureCall::ProcMetadata,
            || fs::metadata(format!("/proc/{}", peer.0.id())),
            PeerFixtureEnd::io,
        )
        .expect("observer peer proc metadata");
    let (peer_uid, uid) = trace.observe(
        PeerFixtureCall::UidMatch,
        || (metadata.uid(), unsafe { libc::getuid() }),
        |(peer_uid, uid)| {
            if peer_uid == uid {
                PeerFixtureEnd::Matches
            } else {
                PeerFixtureEnd::Mismatch
            }
        },
    );
    assert_eq!(peer_uid, uid);
    let environment =
        fail_first_proc_cwd_observation_environment(root.path(), peer.0.id(), &mut trace);
    let executable = trace
        .observe(
            PeerFixtureCall::CurrentExe,
            std::env::current_exe,
            PeerFixtureEnd::io,
        )
        .expect("controlled test helper path");
    trace.complete = true;
    fixture_phase.0 = FixtureStage::FirstExecution;
    let first = run_admitted_composition_with_supervisor_environment(
        &store,
        "WI-CONSUMER",
        1,
        input.clone(),
        &executable,
        &environment,
    )
    .expect("first formal result remains representable");
    let old_attempt_path = persist_composition_attempt_snapshot(root.path(), "old-attempt", &first);
    let first_diagnostic = format!(
        "fixture_owner={}\nold_attempt_snapshot={}\nold={first:#?}",
        root.path().display(),
        old_attempt_path.display(),
    );
    assert!(
        !first.passed,
        "Deferred old attempt cannot pass; {first_diagnostic}"
    );
    assert_eq!(first.processes_spawned, 1, "{first_diagnostic}");
    assert_eq!(first.execution_records.len(), 1, "{first_diagnostic}");
    assert!(first.execution_records[0].spawned, "{first_diagnostic}");
    assert!(!first.execution_records[0].reused, "{first_diagnostic}");
    assert_eq!(
        first.execution_records[0].exit_code,
        Some(0),
        "{first_diagnostic}"
    );
    assert!(first.execution_records[0].passed, "{first_diagnostic}");
    assert_eq!(
        first.execution_outcome,
        cockpit_verification::CompositionExecutionOutcome::Passed,
        "observer failure must preserve the completed execution outcome; {first_diagnostic}"
    );
    assert!(first.execution_evidence_complete, "{first_diagnostic}");
    fixture_phase.0 = FixtureStage::FirstCleanup;
    assert_eq!(
        first.cleanup_disposition,
        cockpit_verification::CompositionCleanupDisposition::Deferred,
        "{first_diagnostic}"
    );
    assert_eq!(
        first.failure.as_deref(),
        Some("composition_cleanup_deferred"),
        "{first_diagnostic}"
    );
    assert!(
        first
            .supervisor_receipt
            .as_ref()
            .is_some_and(|receipt| receipt.attempt_id == first.attempt_id
                && receipt.descendants_reaped_to_echild),
        "old Deferred attempt retains exact receipt and owned termination proof; {first_diagnostic}"
    );
    assert!(
        !first.is_coherent_successful_terminal(),
        "Deferred old attempt is not terminal; {first_diagnostic}"
    );
    let cleanup = first.cleanup.as_ref().expect("deferred cleanup evidence");
    assert!(
        !cleanup.attempted && !cleanup.removed,
        "no deletion was attempted after observer error; {first_diagnostic}"
    );
    assert!(
        cleanup
            .error
            .as_deref()
            .is_some_and(|error| error.starts_with("verifier_process_state_unknown:")),
        "Deferred cause must be the actual observer Err; {first_diagnostic}"
    );
    assert!(
        first
            .supervisor_receipt
            .as_ref()
            .is_some_and(|receipt| receipt.descendants_reaped_to_echild)
    );
    let old_worktree = PathBuf::from(&first.isolated_worktree);
    assert!(old_worktree.is_dir(), "{first_diagnostic}");
    let old_marker = old_worktree.join(".observer-error-preserve");
    fs::write(&old_marker, "old deferred tree\n").expect("mark old worktree");
    fixture_phase.0 = FixtureStage::FirstProjection;
    let projection =
        collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
    assert_eq!(projection.composition_state, "passed");
    assert_eq!(projection.cleanup_state, "deferred");
    assert_eq!(
        projection.execution_outcome,
        cockpit_verification::CompositionExecutionOutcome::Passed
    );
    assert!(projection.reusable_checks.is_empty(), "{first_diagnostic}");
    assert_eq!(
        fs::read_to_string(root.path().join("observer-fault-count"))
            .expect("first observer fault count"),
        "1"
    );

    fixture_phase.0 = FixtureStage::SecondExecution;
    let second = run_admitted_composition_with_supervisor_environment(
        &store,
        "WI-CONSUMER",
        1,
        input,
        &executable,
        &environment,
    )
    .expect("second formal result remains representable");
    let fresh_attempt_path =
        persist_composition_attempt_snapshot(root.path(), "fresh-attempt", &second);
    let diagnostic = format!(
        "fixture_owner={}\nold_attempt_snapshot={}\nfresh_attempt_snapshot={}\nold={first:#?}\nfresh={second:#?}",
        root.path().display(),
        old_attempt_path.display(),
        fresh_attempt_path.display(),
    );
    assert_eq!(
        second.execution_outcome,
        cockpit_verification::CompositionExecutionOutcome::Passed,
        "fresh execution result remains separate from cleanup: {diagnostic}"
    );
    assert!(second.execution_evidence_complete, "{diagnostic}");
    assert_eq!(second.processes_spawned, 1, "{diagnostic}");
    assert_eq!(second.execution_records.len(), 1, "{diagnostic}");
    assert!(second.execution_records[0].spawned, "{diagnostic}");
    assert!(second.execution_records[0].passed, "{diagnostic}");
    assert_eq!(
        second.execution_records[0].exit_code,
        Some(0),
        "{diagnostic}"
    );
    assert!(!second.execution_records[0].reused, "{diagnostic}");
    fixture_phase.0 = FixtureStage::FreshIdentity;
    assert_ne!(second.attempt_id, first.attempt_id, "{diagnostic}");
    assert_eq!(
        second.identity, first.identity,
        "same bound source identity on fresh attempt; {diagnostic}"
    );
    assert_eq!(
        second.reuse_decision.kind,
        cockpit_verification::ReuseDecisionKind::Execute,
        "fresh attempt must execute; {diagnostic}"
    );
    assert_eq!(
        second.reuse_decision.predecessor_attempt_id.as_deref(),
        Some(first.attempt_id.as_str()),
        "fresh attempt binds predecessor without reusing its result; {diagnostic}"
    );
    assert_ne!(
        second.isolated_worktree, first.isolated_worktree,
        "fresh retry worktree; {diagnostic}"
    );
    assert_eq!(
        second
            .supervisor_receipt
            .as_ref()
            .map(|receipt| receipt.attempt_id.as_str()),
        Some(second.attempt_id.as_str()),
        "fresh supervisor receipt identity; {diagnostic}"
    );
    assert_ne!(
        second
            .supervisor_receipt
            .as_ref()
            .map(|receipt| &receipt.run_nonce),
        first
            .supervisor_receipt
            .as_ref()
            .map(|receipt| &receipt.run_nonce)
    );
    fixture_phase.0 = FixtureStage::RetainedWorktree;
    assert!(
        old_marker.is_file(),
        "old tree marker remains; {diagnostic}"
    );
    let worktrees = Command::new("git")
        .args(["worktree", "list", "--porcelain"])
        .current_dir(root.path())
        .output()
        .expect("inspect retained worktree registration");
    assert!(worktrees.status.success(), "{diagnostic}");
    let worktree_list = String::from_utf8_lossy(&worktrees.stdout);
    assert!(
        worktree_list
            .lines()
            .any(|line| line == format!("worktree {}", old_worktree.display())),
        "old worktree registration retained; {diagnostic}"
    );
    let fresh_worktree = PathBuf::from(&second.isolated_worktree);
    let fresh_cleanup = second.cleanup.as_ref().expect("fresh cleanup record");
    fixture_phase.0 = FixtureStage::SecondCleanup;
    match second.cleanup_disposition {
        cockpit_verification::CompositionCleanupDisposition::Cleaned => {
            assert!(second.passed, "cleaned fresh attempt passes; {diagnostic}");
            assert!(
                fresh_cleanup.attempted && fresh_cleanup.removed,
                "fresh cleanup must prove removal; {diagnostic}"
            );
            assert!(
                fresh_cleanup.error.is_none(),
                "clean fresh cleanup has no error; {diagnostic}"
            );
            assert!(
                !fresh_worktree.exists(),
                "fresh worktree removed; {diagnostic}"
            );
        }
        cockpit_verification::CompositionCleanupDisposition::Deferred => {
            assert!(
                !second.passed,
                "Deferred fresh attempt cannot pass; {diagnostic}"
            );
            assert!(
                !fresh_cleanup.attempted && !fresh_cleanup.removed,
                "observer Err must stop before deletion; {diagnostic}"
            );
            assert!(
                fresh_cleanup
                    .error
                    .as_deref()
                    .is_some_and(|error| error.starts_with("verifier_process_state_unknown:")),
                "fresh Deferred must name actual observer Err; {diagnostic}"
            );
            assert!(
                fresh_worktree.is_dir(),
                "fresh Deferred tree retained; {diagnostic}"
            );
            assert!(
                worktree_list
                    .lines()
                    .any(|line| line == format!("worktree {}", fresh_worktree.display())),
                "fresh Deferred worktree registration retained; {diagnostic}"
            );
            assert!(
                !second.is_coherent_successful_terminal(),
                "Deferred attempt is not terminal or reusable; {diagnostic}"
            );
            let projection =
                collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());
            assert_eq!(
                projection.composition_state, "passed",
                "Deferred attempt retains its proved execution result; {diagnostic}"
            );
            assert_eq!(
                projection.cleanup_state, "deferred",
                "Deferred cleanup remains visible; {diagnostic}"
            );
            assert_eq!(
                projection.execution_outcome,
                cockpit_verification::CompositionExecutionOutcome::Passed,
                "execution remains separately visible; {diagnostic}"
            );
            assert!(
                projection.execution_evidence_complete,
                "complete execution evidence retained; {diagnostic}"
            );
            assert!(
                projection.reusable_checks.is_empty(),
                "Deferred checks are not reusable; {diagnostic}"
            );
        }
        other => panic!("fresh attempt has unexpected cleanup disposition {other:?}; {diagnostic}"),
    }
    assert!(
        fs::read_to_string(root.path().join("observer-fault-count"))
            .expect("observer counter")
            .parse::<u32>()
            .expect("numeric counter")
            >= 1,
        "the fault shim ran at least once; {diagnostic}"
    );
    run(
        root.path(),
        &[
            "worktree",
            "remove",
            "--force",
            old_worktree.to_str().expect("UTF-8 worktree path"),
        ],
    );
}

#[cfg(target_os = "linux")]
#[test]
fn deferred_cleanup_retry_blocks_unbound_command_effects_before_verifier_spawn() {
    let root = PreserveTempDirOnPanic::new(repository());
    let store = store(root.path());
    let marker = root.path().join("unsafe-deferred-retry-marker");
    declare_required_checks(root.path(), "WI-CONSUMER", &["true".into()]);
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");
    let mut input = composition_input(root.path(), &marker);
    input.commands[0].program = "true".into();
    input.commands[0].args.clear();
    input.commands[0].input_paths.clear();
    input.identity.command_digest = composition_commands_digest(&input.commands);
    let fault = fail_first_worktree_remove_environment(root.path());
    let (first, attempt_path, old_worktree, old_marker) =
        defer_successful_composition_cleanup(&store, input.clone(), &fault);

    let mut unsafe_input = input;
    unsafe_input.commands[0]
        .input_paths
        .push("README.md".into());
    unsafe_input.identity.command_digest = composition_commands_digest(&unsafe_input.commands);
    let executable = std::env::current_exe().expect("controlled test helper path");
    let state_dir = unsafe_input.state_dir.clone();
    let counts = || {
        ["", "supervisors", "parent-observations"].map(|relative| {
            match fs::read_dir(state_dir.join(relative)) {
                Ok(entries) => entries
                    .map(|entry| entry.expect("formal evidence entry").file_name())
                    .collect::<std::collections::BTreeSet<_>>(),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    std::collections::BTreeSet::new()
                }
                Err(error) => panic!("cannot inspect formal evidence directory: {error}"),
            }
        })
    };
    let before = counts();
    let blocked = run_admitted_composition_with_supervisor_environment(
        &store,
        "WI-CONSUMER",
        1,
        unsafe_input.clone(),
        &executable,
        &fault.supervisor_environment,
    )
    .expect_err("unsafe repeat cannot acquire a supervisor");
    assert_deferred_command_refusal(blocked, &first.attempt_id);
    assert!(
        old_marker.is_file(),
        "unsafe retry must preserve the old tree"
    );
    let old_attempt: serde_json::Value =
        serde_json::from_slice(&fs::read(&attempt_path).expect("old attempt evidence"))
            .expect("old attempt JSON");
    assert_eq!(old_attempt["failure"], "composition_cleanup_deferred");
    let third = run_admitted_composition_with_supervisor_environment(
        &store,
        "WI-CONSUMER",
        1,
        unsafe_input,
        &executable,
        &fault.supervisor_environment,
    )
    .expect_err("same unsafe repeat remains refused");
    assert_deferred_command_refusal(third, &first.attempt_id);
    assert_eq!(
        counts(),
        before,
        "denial must not launch or register a successor"
    );
    assert!(old_worktree.is_dir());
    assert!(old_marker.is_file());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(&attempt_path).unwrap()).unwrap(),
        old_attempt
    );
}

#[cfg(target_os = "linux")]
fn assert_deferred_command_refusal(
    error: cockpit_repository::CollaborationExecutionError,
    original_attempt: &str,
) {
    use cockpit_repository::{CollaborationExecutionError::Coordination, CoordinationError};
    use cockpit_verification::composition::DeferredRetryRefusal;
    let exact_refusal = match &error {
        Coordination(CoordinationError::RecoveryRequired(reason)) => {
            reason.contains(original_attempt)
                && reason.contains("command effects are outside the safe retry allowlist")
        }
        Coordination(CoordinationError::CompositionScopeConflict {
            owning_attempt_id,
            deferred_retry_refusal: Some(DeferredRetryRefusal::CommandEffectsOutsideAllowlist),
            ..
        }) => owning_attempt_id == original_attempt,
        _ => false,
    };
    assert!(exact_refusal, "{error}");
}

#[test]
#[cfg(not(target_os = "macos"))]
fn shared_outcome_does_not_trust_a_tampered_composition_pass_flag() {
    let root = repository();
    let store = store(root.path());
    let marker = root.path().join("tampered-composition-marker");
    declare_required_checks(root.path(), "WI-CONSUMER", &["false".into()]);
    store
        .register(registration(
            root.path(),
            "WI-CONSUMER",
            1,
            declaration(root.path(), &[], &[]),
        ))
        .expect("register consumer");
    let mut input = composition_input(root.path(), &marker);
    input.commands[0].program = "false".into();
    input.commands[0].args.clear();
    input.identity.command_digest = composition_commands_digest(&input.commands);
    let attempt =
        run_admitted_composition(&store, "WI-CONSUMER", 1, input).expect("failed composition");
    assert!(!attempt.passed);

    let attempt_path = fs::read_dir(store.root().join("compositions"))
        .expect("composition records")
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.extension()
                .is_some_and(|extension| extension == "json")
        })
        .expect("persisted attempt");
    let mut tampered: serde_json::Value =
        serde_json::from_slice(&fs::read(&attempt_path).expect("attempt bytes"))
            .expect("attempt JSON");
    tampered["passed"] = serde_json::json!(true);
    fs::write(
        &attempt_path,
        serde_json::to_vec_pretty(&tampered).expect("serialize tampered attempt"),
    )
    .expect("persist tampering");

    let projection =
        collaboration_outcome_projection(root.path(), "WI-CONSUMER", &runtime_context());

    assert_ne!(
        projection.composition_state, "passed",
        "a contradictory terminal record must not project as a successful composition"
    );
    assert!(
        projection.reusable_checks.is_empty(),
        "incoherent attempts must not project reusable checks"
    );
}

#[path = "collaboration_admission/dependencies_and_outcomes.rs"]
mod dependencies_and_outcomes;
