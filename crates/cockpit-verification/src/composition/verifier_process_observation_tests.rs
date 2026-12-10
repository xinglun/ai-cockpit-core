use super::{
    LINUX_PROCESS_OBSERVATION_TEST_LOCK, LinuxProcessGroupMember,
    create_private_composition_parent, linux_process_observation_error, parse_linux_process_stat,
    read_linux_process_identity, reconciliation_error_category,
    reconciliation_known_observer_error, unique_composition_parent,
    verifier_process_using_worktree, verifier_process_using_worktree_for_test_pid,
};
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::Duration;

struct TestCompositionParent(PathBuf);

impl Drop for TestCompositionParent {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct InaccessibleProcess(libc::pid_t);

impl Drop for InaccessibleProcess {
    fn drop(&mut self) {
        unsafe {
            libc::kill(self.0, libc::SIGKILL);
            libc::waitpid(self.0, std::ptr::null_mut(), 0);
        }
    }
}

fn eacces_diagnostic_field<'a>(diagnostic: &'a str, name: &str) -> Option<&'a str> {
    let diagnostic = diagnostic
        .strip_prefix("verifier_process_state_unknown:")
        .unwrap_or(diagnostic);
    diagnostic
        .split_ascii_whitespace()
        .find_map(|field| field.strip_prefix(name))
}

fn eacces_diagnostic_identity_field<'a>(
    diagnostic: &'a str,
    record_name: &str,
    field_name: &str,
) -> Option<&'a str> {
    let record = eacces_diagnostic_field(diagnostic, record_name)?
        .strip_prefix("observed(")?
        .strip_suffix(')')?;
    let field_name = field_name.strip_suffix('=')?;
    record.split(',').find_map(|field| {
        let (key, value) = field.split_once('=')?;
        (key == field_name).then_some(value)
    })
}

fn eacces_diagnostic_matches_identity(
    diagnostic: &str,
    identity: &LinuxProcessGroupMember,
    process_uid: u32,
) -> bool {
    let expected_pid = identity.process_id.to_string();
    let expected_uid = format!("Some({process_uid})");
    let expected_errno = libc::EACCES.to_string();
    eacces_diagnostic_field(diagnostic, "pid=") == Some(expected_pid.as_str())
        && eacces_diagnostic_field(diagnostic, "phase=") == Some("procfs.cwd")
        && eacces_diagnostic_field(diagnostic, "errno=") == Some(expected_errno.as_str())
        && eacces_diagnostic_field(diagnostic, "identity_state=") == Some("observed")
        && eacces_diagnostic_field(diagnostic, "filter_uid=") == Some(expected_uid.as_str())
        && eacces_diagnostic_field(diagnostic, "uid=").is_none()
        && ["identity_before=", "identity_after="]
            .iter()
            .all(|record| {
                eacces_diagnostic_identity_field(diagnostic, record, "pid=")
                    == Some(expected_pid.as_str())
                    && eacces_diagnostic_identity_field(diagnostic, record, "starttime_ticks=")
                        == Some(identity.start_time_ticks.to_string().as_str())
                    && eacces_diagnostic_identity_field(diagnostic, record, "pgid=")
                        == Some(identity.process_group_id.to_string().as_str())
                    && eacces_diagnostic_identity_field(diagnostic, record, "sid=")
                        == Some(identity.session_id.to_string().as_str())
                    && eacces_diagnostic_identity_field(diagnostic, record, "state=")
                        .is_some_and(|state| state.len() == 1 && state.is_ascii())
            })
}

#[test]
fn inaccessible_runner_ancestors_do_not_block_fresh_worktree_cleanup() {
    let _guard = LINUX_PROCESS_OBSERVATION_TEST_LOCK
        .lock()
        .expect("process observation tests are serialized");
    let parent = unique_composition_parent();
    create_private_composition_parent(&parent).expect("private composition parent");
    let worktree = parent.join("composition");
    fs::create_dir(&worktree).expect("composition worktree directory");

    let observed = verifier_process_using_worktree(&worktree);
    let removed = fs::remove_dir_all(&parent);

    assert!(removed.is_ok(), "test composition parent is cleaned up");
    assert_eq!(
        observed,
        Ok(None),
        "an ancestor that cannot have inherited a newly created private worktree must not make its process state unknown"
    );
}

#[test]
fn inaccessible_process_started_before_private_worktree_does_not_block_cleanup() {
    let _guard = LINUX_PROCESS_OBSERVATION_TEST_LOCK
        .lock()
        .expect("process observation tests are serialized");
    if unsafe { libc::geteuid() } == 0 {
        return;
    }

    let mut ready_pipe = [0; 2];
    assert_eq!(unsafe { libc::pipe(ready_pipe.as_mut_ptr()) }, 0);
    let child_pid = unsafe { libc::fork() };
    assert!(child_pid >= 0, "fork test process");
    if child_pid == 0 {
        unsafe {
            libc::close(ready_pipe[0]);
            if libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) != 0 {
                libc::_exit(111);
            }
            let ready = b'R';
            if libc::write(ready_pipe[1], (&ready as *const u8).cast(), 1) != 1 {
                libc::_exit(112);
            }
            libc::close(ready_pipe[1]);
            loop {
                libc::pause();
            }
        }
    }
    let child = InaccessibleProcess(child_pid);
    unsafe {
        libc::close(ready_pipe[1]);
    }
    let mut ready = 0_u8;
    assert_eq!(
        unsafe { libc::read(ready_pipe[0], (&mut ready as *mut u8).cast(), 1) },
        1
    );
    unsafe {
        libc::close(ready_pipe[0]);
    }
    assert_eq!(ready, b'R');
    std::thread::sleep(Duration::from_millis(3_100));

    let parent = unique_composition_parent();
    create_private_composition_parent(&parent).expect("private composition parent");
    let worktree = parent.join("composition");
    fs::create_dir(&worktree).expect("composition worktree directory");
    let observed = verifier_process_using_worktree(&worktree);
    drop(child);
    let removed = fs::remove_dir_all(&parent);

    assert!(removed.is_ok(), "test composition parent is cleaned up");
    assert_eq!(
        observed,
        Ok(None),
        "an inaccessible process that predates the private worktree cannot own its cwd or inherited file descriptors"
    );
}

#[test]
fn fresh_same_uid_nondumpable_process_reports_eacces_and_observable_identity() {
    let _guard = LINUX_PROCESS_OBSERVATION_TEST_LOCK
        .lock()
        .expect("process observation tests are serialized");
    if unsafe { libc::geteuid() } == 0 {
        return;
    }

    std::thread::sleep(Duration::from_millis(3_100));
    let parent = TestCompositionParent(unique_composition_parent());
    create_private_composition_parent(&parent.0).expect("private composition parent");
    let worktree = parent.0.join("composition");
    fs::create_dir(&worktree).expect("composition worktree directory");
    let worktree_c =
        CString::new(worktree.as_os_str().as_bytes()).expect("worktree path contains no NUL");

    let mut ready_pipe = [0; 2];
    assert_eq!(unsafe { libc::pipe(ready_pipe.as_mut_ptr()) }, 0);
    let child_pid = unsafe { libc::fork() };
    assert!(child_pid >= 0, "fork controlled inaccessible process");
    if child_pid == 0 {
        unsafe {
            libc::close(ready_pipe[0]);
            if libc::chdir(worktree_c.as_ptr()) != 0 {
                libc::_exit(111);
            }
            if libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) != 0 {
                libc::_exit(112);
            }
            let ready = b'R';
            if libc::write(ready_pipe[1], (&ready as *const u8).cast(), 1) != 1 {
                libc::_exit(113);
            }
            libc::close(ready_pipe[1]);
            loop {
                libc::pause();
            }
        }
    }
    let child = InaccessibleProcess(child_pid);
    unsafe {
        libc::close(ready_pipe[1]);
    }
    let mut ready = 0_u8;
    assert_eq!(
        unsafe { libc::read(ready_pipe[0], (&mut ready as *mut u8).cast(), 1) },
        1
    );
    unsafe {
        libc::close(ready_pipe[0]);
    }
    assert_eq!(ready, b'R');

    let process_stat = fs::read_to_string(format!("/proc/{child_pid}/stat"))
        .expect("controlled process stat remains readable");
    let identity = parse_linux_process_stat(child_pid as u32, &process_stat)
        .expect("controlled process identity");
    let denied_cwd = fs::read_link(format!("/proc/{child_pid}/cwd"))
        .expect_err("non-dumpable child cwd must be inaccessible");
    assert_eq!(denied_cwd.raw_os_error(), Some(libc::EACCES));

    let observed = verifier_process_using_worktree_for_test_pid(&worktree, child_pid as u32)
        .expect_err("real EACCES must remain an unknown process observation");
    assert!(
        eacces_diagnostic_matches_identity(&observed, &identity, unsafe { libc::getuid() },),
        "diagnostic must retain the readable process identity: {observed}"
    );

    drop(child);
    drop(parent);
}

#[test]
fn fresh_same_uid_diagnostic_rejects_pid_and_identity_prefix_collisions() {
    let identity = LinuxProcessGroupMember {
        process_id: 4_242,
        state: 'S',
        start_time_ticks: 7,
        process_group_id: 41,
        session_id: 41,
    };
    let diagnostic = "verifier_process_state_unknown:cannot inspect process pid=42420 filter_uid=Some(1000) phase=procfs.cwd error_kind=PermissionDenied errno=130 identity_state=observed identity_before=observed(pid=42420,starttime_ticks=70,pgid=410,sid=410,state=S) identity_after=observed(pid=42420,starttime_ticks=70,pgid=410,sid=410,state=S) message=Permission denied";

    assert!(
        !eacces_diagnostic_matches_identity(diagnostic, &identity, 1000),
        "longer PID, identity, and errno fields must not match by numeric prefix"
    );
}

#[test]
fn fresh_same_uid_identity_match_allows_process_state_transition() {
    let identity = LinuxProcessGroupMember {
        process_id: 4_242,
        state: 'S',
        start_time_ticks: 7,
        process_group_id: 41,
        session_id: 41,
    };
    let diagnostic = "verifier_process_state_unknown:cannot inspect process pid=4242 filter_uid=Some(1000) phase=procfs.cwd error_kind=PermissionDenied errno=13 identity_state=observed identity_before=observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=R) identity_after=observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=S) message=Permission denied";

    assert!(
        eacces_diagnostic_matches_identity(diagnostic, &identity, 1000),
        "a scheduler state transition must not invalidate unchanged process identity fields"
    );
}

#[test]
fn unreadable_process_identity_is_explicitly_unknown_in_diagnostic() {
    if unsafe { libc::geteuid() } == 0 {
        return;
    }
    let parent = TestCompositionParent(unique_composition_parent());
    let process_id = 42_424_u32;
    let stat_path = parent.0.join(process_id.to_string()).join("stat");
    fs::create_dir_all(stat_path.parent().expect("stat parent"))
        .expect("create synthetic proc entry");
    fs::write(&stat_path, "synthetic identity bytes").expect("write identity fixture");
    fs::set_permissions(&stat_path, fs::Permissions::from_mode(0o000))
        .expect("make synthetic process identity unreadable");
    let before = read_linux_process_identity(&parent.0, process_id);
    assert!(
        before
            .as_ref()
            .is_err_and(|error| error.contains("errno=13")),
        "synthetic proc stat read should fail with EACCES: {before:?}"
    );
    let denied = std::io::Error::from_raw_os_error(libc::EACCES);

    let diagnostic = linux_process_observation_error(
        &parent.0,
        process_id,
        Some(unsafe { libc::getuid() }),
        "procfs.cwd",
        &denied,
        &before,
    );

    assert!(diagnostic.contains("errno=13"), "{diagnostic}");
    assert!(
        diagnostic.contains("identity_state=unknown"),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("identity_before=unknown("),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("identity_after=unknown("),
        "{diagnostic}"
    );
    drop(parent);
}

#[test]
fn recovery_trace_extracts_structured_process_observation_fields() {
    let error = "verifier_process_state_unknown:cannot inspect process pid=4242 filter_uid=Some(1000) phase=procfs.cwd error_kind=PermissionDenied errno=13 identity_state=observed identity_before=observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=S) identity_after=observed(pid=4242,starttime_ticks=7,pgid=41,sid=41,state=S) message=Permission denied (os error 13)";

    assert_eq!(
        reconciliation_known_observer_error(error),
        "pid=4242 phase=procfs.cwd errno=13 identity_state=observed"
    );
}

#[test]
fn recovery_trace_category_ignores_nested_identity_read_error_kind() {
    let error = "cannot inspect process pid=4242 filter_uid=Some(1000) phase=procfs.cwd error_kind=Other errno=5 identity_state=unknown identity_before=unknown(identity stat read failed error_kind=PermissionDenied errno=13) identity_after=unknown(identity stat read failed error_kind=PermissionDenied errno=13)";

    assert_eq!(
        reconciliation_error_category(error),
        "proc_observation_error"
    );
}
