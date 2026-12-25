use super::capture_worktree_query;
use std::io::Write;
use std::process::Command;
use std::time::{Duration, Instant};

struct QueryFixtureDirectory(std::path::PathBuf);

impl QueryFixtureDirectory {
    fn new() -> Self {
        let path = super::unique_composition_parent();
        super::create_private_composition_parent(&path)
            .expect("exclusive private fixture directory");
        Self(path)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for QueryFixtureDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn compile_raw_fixture(directory: &QueryFixtureDirectory) -> std::path::PathBuf {
    let source = directory.path().join("native_worktree_query.rs");
    std::fs::write(
        &source,
        include_str!("../../tests/fixtures/native_worktree_query.rs"),
    )
    .expect("write native query fixture");
    let executable = directory.path().join("native-worktree-query");
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(compiler)
        .args(["--edition=2024", "-o"])
        .arg(&executable)
        .arg(source)
        .output()
        .expect("compile native query fixture");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    executable
}

fn fixture(mode: &str) -> Command {
    let mut command = Command::new(std::env::current_exe().expect("test executable"));
    command
        .args([
            "--exact",
            "composition::worktree_query_execution_tests::worktree_query_child",
            "--nocapture",
        ])
        .env("AI_COCKPIT_WORKTREE_QUERY_TEST_CHILD", mode);
    command
}

#[test]
fn worktree_query_child() {
    let Ok(mode) = std::env::var("AI_COCKPIT_WORKTREE_QUERY_TEST_CHILD") else {
        return;
    };
    #[cfg(target_os = "linux")]
    if let Some(detached) = match mode.as_str() {
        "pipe_owner_same_group" => Some(false),
        "pipe_owner_detached" => Some(true),
        _ => None,
    } {
        pipe_holder_owner(detached);
        return;
    }
    #[cfg(target_os = "linux")]
    if let Some(detached) = match mode.as_str() {
        "pipe_holder_same_group" => Some(false),
        "pipe_holder_detached" => Some(true),
        _ => None,
    } {
        pipe_holder_child(detached);
        return;
    }
    match mode.as_str() {
        "timeout" => std::thread::sleep(Duration::from_millis(1500)),
        "oversize" => std::io::stdout()
            .write_all(&vec![b'x'; 128 * 1024])
            .expect("fixture stdout"),
        "stderr_oversize" => std::io::stderr()
            .write_all(&vec![b'x'; 128 * 1024])
            .expect("fixture stderr"),
        "nonzero" => {
            std::io::stderr()
                .write_all(b"query fixture denied\n")
                .expect("fixture stderr");
            std::process::exit(7);
        }
        "no_match" => std::process::exit(1),
        "complete" => std::io::stdout()
            .write_all(b"query fixture complete\n")
            .expect("fixture stdout"),
        other => panic!("unknown test fixture mode {other}"),
    }
    std::io::stdout().flush().expect("fixture flush");
}

#[test]
fn worktree_query_timeout_is_not_complete_output() {
    let started = Instant::now();
    let result = capture_worktree_query(&mut fixture("timeout"), Duration::from_millis(80));
    let error = result.expect_err("a timed-out query must remain unknown");
    assert!(error.contains("execution deadline"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn worktree_query_output_limit_is_not_complete_output() {
    for mode in ["oversize", "stderr_oversize"] {
        let result = capture_worktree_query(&mut fixture(mode), Duration::from_secs(2));
        let error = result.expect_err("an oversized query must remain unknown");
        assert!(error.contains("capture limit"), "{mode}: {error}");
    }
}

#[test]
fn worktree_query_budget_covers_both_streams_together() {
    let directory = QueryFixtureDirectory::new();
    let mut command = Command::new(compile_raw_fixture(&directory));
    command.arg("dual-oversize");
    let error = capture_worktree_query(&mut command, Duration::from_secs(2))
        .map(|output| {
            (
                output.status.code(),
                output.stdout.len(),
                output.stderr.len(),
            )
        })
        .expect_err("two individually small streams must share the capture budget");
    assert!(error.contains("capture limit"), "{error}");
}

#[test]
fn worktree_query_accepts_the_exact_combined_budget() {
    let directory = QueryFixtureDirectory::new();
    let mut command = Command::new(compile_raw_fixture(&directory));
    command.arg("dual-exact");
    let output = capture_worktree_query(&mut command, Duration::from_secs(2))
        .expect("complete output exactly at the combined limit");
    assert!(output.status.success());
    assert_eq!(output.stdout, vec![b'x'; 32 * 1024]);
    assert_eq!(output.stderr, vec![b'y'; 32 * 1024]);
}

#[test]
fn worktree_query_preserves_primary_and_unreaped_cleanup_facts() {
    let mut owned_child = None;
    let result = super::capture_worktree_query_with_reaper(
        &mut fixture("timeout"),
        Duration::from_millis(80),
        |child| {
            owned_child = Some(child.id());
            Ok(None)
        },
    );
    let owned_child = owned_child.expect("real child held by the cleanup observer");
    let mut status = 0;
    let waited = unsafe { libc::waitpid(owned_child as libc::pid_t, &mut status, libc::WNOHANG) };
    assert_eq!(waited, owned_child as libc::pid_t);
    assert!(libc::WIFSIGNALED(status));
    assert_eq!(libc::WTERMSIG(status), libc::SIGKILL);
    let error = result.expect_err("unobserved cleanup must remain unknown");
    assert!(error.contains("execution deadline"), "{error}");
    assert!(
        error.contains(&format!("ownedChild={owned_child}")),
        "{error}"
    );
    assert!(error.contains("reaped=false"), "{error}");
    assert!(error.contains("stdoutNaturalEof="), "{error}");
    assert!(error.contains("stderrNaturalEof="), "{error}");
    assert!(error.contains("groupSignal="), "{error}");
}

#[cfg(target_os = "linux")]
#[test]
fn leader_exit_before_same_group_pipe_holder_is_not_a_complete_query() {
    let directory = QueryFixtureDirectory::new();
    let output = fixture("pipe_owner_same_group")
        .env(
            "AI_COCKPIT_QUERY_PIPE_FIXTURE_LEADER",
            compile_raw_fixture(&directory),
        )
        .output()
        .expect("isolated pipe-holder test owner");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn leader_exit_before_detached_pipe_holder_is_not_a_complete_query() {
    let directory = QueryFixtureDirectory::new();
    let output = fixture("pipe_owner_detached")
        .env(
            "AI_COCKPIT_QUERY_PIPE_FIXTURE_LEADER",
            compile_raw_fixture(&directory),
        )
        .output()
        .expect("isolated pipe-holder test owner");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(target_os = "linux")]
fn pipe_holder_child(detached: bool) {
    use std::fs;
    let root = std::path::PathBuf::from(
        std::env::var_os("AI_COCKPIT_QUERY_PIPE_FIXTURE_ROOT").expect("private fixture root"),
    );
    let nonce = std::env::var("AI_COCKPIT_QUERY_PIPE_FIXTURE_NONCE").expect("private nonce");
    if detached {
        assert!(unsafe { libc::setsid() } > 0, "fixture setsid");
    }
    let identity = super::current_composition_process_identity().expect("holder identity");
    let ready = serde_json::json!({"nonce":nonce,"identity":identity,"parentProcessId":unsafe {libc::getppid()}});
    fs::write(
        root.join("ready.pending"),
        serde_json::to_vec(&ready).unwrap(),
    )
    .expect("complete ready marker");
    fs::rename(root.join("ready.pending"), root.join("ready.json"))
        .expect("atomic ready publication");
    std::thread::sleep(Duration::from_millis(1500));
    let late = b"p123\nn/late-observation\n";
    let written = unsafe { libc::write(3, late.as_ptr().cast(), late.len()) };
    let expired = serde_json::json!({"nonce":nonce,"identity":identity,"lateWriteAttempted":true,"writeResult":written});
    fs::write(
        root.join("expired.pending"),
        serde_json::to_vec(&expired).unwrap(),
    )
    .expect("expiry observation");
    fs::rename(root.join("expired.pending"), root.join("expired.json"))
        .expect("atomic expiry publication");
}

#[cfg(target_os = "linux")]
fn pipe_holder_owner(detached: bool) {
    use std::fs;
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(5));
        std::process::exit(98);
    });
    assert_eq!(
        super::initialize_composition_supervisor_backend().expect("fixture owner backend"),
        super::CompositionSupervisorBackend::LinuxSubreaper
    );
    let root = QueryFixtureDirectory::new();
    let nonce = format!("{}-{}", std::process::id(), root.path().display());
    let mut command = Command::new(
        std::env::var_os("AI_COCKPIT_QUERY_PIPE_FIXTURE_LEADER").expect("native fixture leader"),
    );
    command
        .arg("pipe-leader")
        .arg(std::env::current_exe().expect("fixture executable"))
        .arg(root.path())
        .args([
            "--exact",
            "composition::worktree_query_execution_tests::worktree_query_child",
            "--nocapture",
        ])
        .env(
            "AI_COCKPIT_WORKTREE_QUERY_TEST_CHILD",
            if detached {
                "pipe_holder_detached"
            } else {
                "pipe_holder_same_group"
            },
        )
        .env("AI_COCKPIT_QUERY_PIPE_FIXTURE_ROOT", root.path())
        .env("AI_COCKPIT_QUERY_PIPE_FIXTURE_NONCE", &nonce);
    let mut leader_pid = None;
    let mut leader_exit = None;
    let result = super::capture_worktree_query_with_reaper(
        &mut command,
        Duration::from_millis(500),
        |child| {
            leader_pid = Some(child.id());
            let status = child.try_wait()?;
            leader_exit = status.and_then(|status| status.code());
            Ok(status)
        },
    );
    assert_eq!(leader_exit, Some(1), "leader exited before pipe cleanup");
    let holder: libc::pid_t = fs::read_to_string(root.path().join("holder.pid"))
        .expect("leader registered its exact child")
        .trim()
        .parse()
        .expect("positive holder PID");
    assert!(holder > 0);
    let ready: serde_json::Value = serde_json::from_slice(
        &fs::read(root.path().join("ready.json")).expect("complete holder identity"),
    )
    .expect("valid ready record");
    assert_eq!(ready["nonce"], nonce);
    assert_eq!(
        ready["parentProcessId"],
        leader_pid.expect("actual owned query leader")
    );
    let recorded: super::CompositionProcessIdentity =
        serde_json::from_value(ready["identity"].clone()).expect("recorded holder identity");
    assert_eq!(recorded.process_id, holder as u32);
    assert_eq!(
        recorded.process_group_id,
        if detached {
            Some(holder as u32)
        } else {
            leader_pid
        }
    );
    if detached {
        assert_eq!(recorded.session_id, Some(holder as u32));
    }
    assert_eq!(
        super::observe_composition_process_identity(holder as u32).expect("current owned identity"),
        recorded
    );
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut status = 0;
    loop {
        let waited = unsafe { libc::waitpid(holder, &mut status, libc::WNOHANG) };
        if waited == holder {
            break;
        }
        assert_eq!(
            waited,
            0,
            "exact owned holder wait: {}",
            std::io::Error::last_os_error()
        );
        assert!(
            Instant::now() < deadline,
            "fixture holder did not expire; no rescue permitted"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
    if detached {
        assert!(libc::WIFEXITED(status));
        assert_eq!(libc::WEXITSTATUS(status), 0);
        let expired: serde_json::Value = serde_json::from_slice(
            &fs::read(root.path().join("expired.json")).expect("fixture TTL evidence"),
        )
        .expect("valid expiry record");
        assert_eq!(expired["nonce"], nonce);
        assert_eq!(expired["identity"], ready["identity"]);
        assert_eq!(expired["lateWriteAttempted"], true);
    } else {
        assert!(libc::WIFSIGNALED(status));
        assert_eq!(libc::WTERMSIG(status), libc::SIGKILL);
        assert!(!root.path().join("expired.json").exists());
    }
    let mut unexpected: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let inspected = unsafe {
        libc::waitid(
            libc::P_ALL,
            0,
            &mut unexpected,
            libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
        )
    };
    assert_eq!(
        inspected, -1,
        "unexpected child remains; never reap an unidentified child"
    );
    assert_eq!(
        std::io::Error::last_os_error().raw_os_error(),
        Some(libc::ECHILD)
    );
    let premature = result.as_ref().ok().map(|output| {
        (
            output.status.code(),
            output.stdout.len(),
            output.stderr.len(),
            super::inspect_lsof_worktree_output(root.path(), output),
        )
    });
    let error = result.expect_err(&format!(
        "leader exit with inherited pipes cannot prove a complete query; premature={premature:?}"
    ));
    assert!(
        error.contains("deadline") || error.contains("cleanup is uncertain"),
        "{error}"
    );
    assert!(error.contains("stdoutNaturalEof=false"), "{error}");
    assert!(error.contains("stderrNaturalEof=false"), "{error}");
}

#[test]
fn worktree_query_launch_failure_stays_unknown() {
    let directory = QueryFixtureDirectory::new();
    let mut command = Command::new(directory.path().join("missing-query-executable"));
    let error = capture_worktree_query(&mut command, Duration::from_secs(2))
        .expect_err("a missing query cannot prove absence of references");
    assert!(error.contains("cannot start"), "{error}");
}

#[test]
fn worktree_query_preserves_complete_output_and_actual_status() {
    let output = capture_worktree_query(&mut fixture("complete"), Duration::from_secs(2))
        .expect("complete query");
    assert!(output.status.success());
    assert!(
        output
            .stdout
            .windows(b"query fixture complete\n".len())
            .any(|bytes| bytes == b"query fixture complete\n")
    );
    let output = capture_worktree_query(&mut fixture("nonzero"), Duration::from_secs(2))
        .expect("completed nonzero query");
    assert_eq!(output.status.code(), Some(7));
    assert_eq!(output.stderr, b"query fixture denied\n");
    let output = capture_worktree_query(&mut fixture("no_match"), Duration::from_secs(2))
        .expect("completed no-match query");
    assert_eq!(output.status.code(), Some(1));
}
