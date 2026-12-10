use super::{
    CompositionProcessIdentity, CompositionRecoveryState, LinuxProcessGroupLiveness,
    LinuxProcessGroupMember, LinuxProcessGroupScanError, ProcessGroupLeaderIdentity,
    classify_linux_process_group_scans, current_attempt_file_digest, linux_supervisor_state,
    observe_linux_process_group_with_retries, parse_linux_process_stat,
    recovery_state_from_linux_supervisor, require_attempt_digest_unchanged,
    scan_linux_process_group_once,
};
use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static NEXT_PROC_ROOT: AtomicU64 = AtomicU64::new(0);

struct FakeProcRoot(PathBuf);

impl FakeProcRoot {
    fn new() -> Self {
        let sequence = NEXT_PROC_ROOT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cockpit-fake-proc-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&path).expect("fake proc root");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn add_process(&self, process: LinuxProcessGroupMember) {
        let process_dir = self.0.join(process.process_id.to_string());
        fs::create_dir_all(&process_dir).expect("fake process directory");
        self.write_stat(&process);
    }

    fn write_stat(&self, process: &LinuxProcessGroupMember) {
        let mut fields = vec![
            process.state.to_string(),
            "1".into(),
            process.process_group_id.to_string(),
            process.session_id.to_string(),
        ];
        while fields.len() < 19 {
            fields.push("0".into());
        }
        fields.push(process.start_time_ticks.to_string());
        let stat = format!(
            "{} (test command (with parens)) {}\n",
            process.process_id,
            fields.join(" ")
        );
        fs::write(
            self.0.join(process.process_id.to_string()).join("stat"),
            stat,
        )
        .expect("write fake process stat");
    }
}

impl Drop for FakeProcRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn member(pid: u32, state: char, start: u64, pgid: u32, sid: u32) -> LinuxProcessGroupMember {
    LinuxProcessGroupMember {
        process_id: pid,
        state,
        start_time_ticks: start,
        process_group_id: pgid,
        session_id: sid,
    }
}

fn leader_identity(pid: u32, start: u64, pgid: u32, sid: u32) -> ProcessGroupLeaderIdentity {
    ProcessGroupLeaderIdentity {
        leader_pid: pid,
        leader_start_time_ticks: start,
        process_group_id: pgid,
        session_id: sid,
    }
}

fn disappeared_stat(path: &str) -> LinuxProcessGroupScanError {
    LinuxProcessGroupScanError::StatEntryDisappeared {
        path: PathBuf::from(path),
        source: std::io::Error::from_raw_os_error(libc::ENOENT),
    }
}

fn observe_with_injected_scans<S, V, W, N>(
    process_group_id: u32,
    identity: Option<&ProcessGroupLeaderIdentity>,
    total_deadline: Instant,
    scan: S,
    validate_attempt: V,
    wait: W,
    now: N,
) -> Result<LinuxProcessGroupLiveness, String>
where
    S: FnMut(Instant) -> Result<Vec<LinuxProcessGroupMember>, LinuxProcessGroupScanError>,
    V: FnMut() -> Result<(), String>,
    W: FnMut(Duration),
    N: FnMut() -> Instant,
{
    observe_linux_process_group_with_retries(
        process_group_id,
        identity,
        total_deadline,
        scan,
        validate_attempt,
        wait,
        now,
    )
}

#[test]
fn one_disappeared_stat_in_a_partial_pair_restarts_and_stable_active_group_succeeds() {
    let leader = member(4051, 'S', 51, 4051, 4051);
    let identity = leader_identity(4051, 51, 4051, 4051);
    let clock = Cell::new(Instant::now());
    let scan_count = Cell::new(0);
    let validation_count = Cell::new(0);
    let wait_count = Cell::new(0);
    let deadline = clock.get() + Duration::from_secs(3);

    let observed = observe_with_injected_scans(
        4051,
        Some(&identity),
        deadline,
        |scan_deadline| {
            assert!(scan_deadline <= deadline);
            let index = scan_count.get();
            scan_count.set(index + 1);
            match index {
                0 => Ok(vec![leader.clone()]),
                1 => Err(disappeared_stat("/proc/4999/stat")),
                2 | 3 => Ok(vec![leader.clone()]),
                _ => panic!("unexpected extra process scan"),
            }
        },
        || {
            validation_count.set(validation_count.get() + 1);
            Ok(())
        },
        |delay| {
            wait_count.set(wait_count.get() + 1);
            clock.set(clock.get() + delay);
        },
        || clock.get(),
    )
    .expect("a fresh stable pair should recover from one unrelated PID exit");

    assert_eq!(observed, LinuxProcessGroupLiveness::Active);
    assert_eq!(scan_count.get(), 4, "retry starts over from the first scan");
    assert_eq!(
        validation_count.get(),
        4,
        "each pair is bound before and after"
    );
    assert_eq!(
        wait_count.get(),
        2,
        "the abandoned partial pair is discarded"
    );
}

#[test]
fn three_disappeared_stat_entries_leave_the_process_group_unknown() {
    let identity = leader_identity(4052, 52, 4052, 4052);
    let clock = Cell::new(Instant::now());
    let scan_count = Cell::new(0);
    let validation_count = Cell::new(0);
    let wait_count = Cell::new(0);
    let deadline = clock.get() + Duration::from_secs(3);

    let error = observe_with_injected_scans(
        4052,
        Some(&identity),
        deadline,
        |_| {
            scan_count.set(scan_count.get() + 1);
            Err(disappeared_stat("/proc/4998/stat"))
        },
        || {
            validation_count.set(validation_count.get() + 1);
            Ok(())
        },
        |_| wait_count.set(wait_count.get() + 1),
        || clock.get(),
    )
    .expect_err("a process group remains unknown after three incomplete attempts");

    assert!(error.contains("/proc/4998/stat"));
    assert_eq!(
        scan_count.get(),
        3,
        "the retry budget is exactly three attempts"
    );
    assert_eq!(
        validation_count.get(),
        6,
        "each incomplete pair is revalidated"
    );
    assert_eq!(
        wait_count.get(),
        0,
        "no stability wait follows an incomplete scan"
    );
}

#[test]
fn recovery_distinguishes_denied_exited_and_live_supervisor_observations() {
    let identity = CompositionProcessIdentity {
        process_id: 42,
        start_time_ticks: Some(70),
        process_group_id: Some(42),
        session_id: Some(42),
    };
    let mut fields = ["0"; 20];
    fields[0] = "S";
    fields[2] = "42";
    fields[3] = "42";
    fields[19] = "70";
    let live = format!("42 (fixture) {}", fields.join(" "));
    let observe = |stat| linux_supervisor_state(&identity, stat);
    let classify = |stat| recovery_state_from_linux_supervisor(observe(stat), || true);
    assert_eq!(
        classify(Err(std::io::ErrorKind::PermissionDenied.into())),
        CompositionRecoveryState::Unconfirmed
    );
    assert_eq!(
        classify(Err(std::io::ErrorKind::NotFound.into())),
        CompositionRecoveryState::StoppedUnknown
    );
    assert_eq!(classify(Ok(live)), CompositionRecoveryState::Running);
    fields[0] = "Z";
    let zombie = format!("42 (fixture) {}", fields.join(" "));
    assert_eq!(classify(Ok(zombie)), CompositionRecoveryState::Unconfirmed);
    assert_eq!(
        recovery_state_from_linux_supervisor(
            observe(Err(std::io::ErrorKind::NotFound.into())),
            || false
        ),
        CompositionRecoveryState::Unconfirmed
    );
}

#[test]
fn permission_and_parse_errors_are_not_retried() {
    for message in [
        "proc scan could not read /proc/4997/stat: permission denied",
        "proc scan could not parse /proc/4996/stat: malformed stat",
    ] {
        let identity = leader_identity(4053, 53, 4053, 4053);
        let clock = Cell::new(Instant::now());
        let scan_count = Cell::new(0);
        let validation_count = Cell::new(0);
        let deadline = clock.get() + Duration::from_secs(3);
        let error = observe_with_injected_scans(
            4053,
            Some(&identity),
            deadline,
            |_| {
                scan_count.set(scan_count.get() + 1);
                Err(LinuxProcessGroupScanError::Other(message.into()))
            },
            || {
                validation_count.set(validation_count.get() + 1);
                Ok(())
            },
            |_| panic!("non-ENOENT scanner failures do not retry"),
            || clock.get(),
        )
        .expect_err("non-ENOENT proc scan errors remain unknown");

        assert!(error.contains(message));
        assert_eq!(scan_count.get(), 1);
        assert_eq!(validation_count.get(), 2);
    }
}

#[test]
fn stable_active_and_zombie_only_groups_return_their_normal_liveness() {
    for (process, expected) in [
        (
            member(4054, 'R', 54, 4054, 4054),
            LinuxProcessGroupLiveness::Active,
        ),
        (
            member(4055, 'Z', 55, 4055, 4055),
            LinuxProcessGroupLiveness::Exited,
        ),
    ] {
        let identity = leader_identity(
            process.process_id,
            process.start_time_ticks,
            process.process_group_id,
            process.session_id,
        );
        let clock = Cell::new(Instant::now());
        let scan_count = Cell::new(0);
        let validation_count = Cell::new(0);
        let deadline = clock.get() + Duration::from_secs(3);
        let observed = observe_with_injected_scans(
            process.process_group_id,
            Some(&identity),
            deadline,
            |_| {
                scan_count.set(scan_count.get() + 1);
                Ok(vec![process.clone()])
            },
            || {
                validation_count.set(validation_count.get() + 1);
                Ok(())
            },
            |delay| clock.set(clock.get() + delay),
            || clock.get(),
        )
        .expect("stable group observation should complete");

        assert_eq!(observed, expected);
        assert_eq!(scan_count.get(), 2, "stable results do not retry");
        assert_eq!(validation_count.get(), 2);
    }
}

#[test]
fn member_or_leader_identity_inconsistency_is_unknown_without_retry() {
    let live = member(4056, 'S', 56, 4056, 4056);
    let clock = Cell::new(Instant::now());
    let scan_count = Cell::new(0);
    let validation_count = Cell::new(0);
    let deadline = clock.get() + Duration::from_secs(3);
    let error = observe_with_injected_scans(
        4056,
        Some(&leader_identity(4056, 999, 4056, 4056)),
        deadline,
        |_| {
            scan_count.set(scan_count.get() + 1);
            Ok(vec![live.clone()])
        },
        || {
            validation_count.set(validation_count.get() + 1);
            Ok(())
        },
        |_| {},
        || clock.get(),
    )
    .expect_err("a changed leader identity must remain unknown");
    assert!(error.contains("identity") || error.contains("Unknown"));
    assert_eq!(scan_count.get(), 2, "identity mismatch does not retry");
    assert_eq!(validation_count.get(), 2);

    let clock = Cell::new(Instant::now());
    let scan_count = Cell::new(0);
    let deadline = clock.get() + Duration::from_secs(3);
    let error = observe_with_injected_scans(
        4056,
        Some(&leader_identity(4056, 56, 4056, 4056)),
        deadline,
        |_| {
            let index = scan_count.get();
            scan_count.set(index + 1);
            if index == 0 {
                Ok(vec![live.clone()])
            } else {
                Ok(Vec::new())
            }
        },
        || Ok(()),
        |_| {},
        || clock.get(),
    )
    .expect_err("membership changes between scans must remain unknown");
    assert!(error.contains("member") || error.contains("Unknown"));
    assert_eq!(scan_count.get(), 2, "membership mismatch does not retry");
}

#[test]
fn attempt_digest_change_after_a_pair_rejects_the_observation() {
    let live = member(4057, 'S', 57, 4057, 4057);
    let identity = leader_identity(4057, 57, 4057, 4057);
    let clock = Cell::new(Instant::now());
    let scan_count = Cell::new(0);
    let validation_count = Cell::new(0);
    let deadline = clock.get() + Duration::from_secs(3);
    let error = observe_with_injected_scans(
        4057,
        Some(&identity),
        deadline,
        |_| {
            scan_count.set(scan_count.get() + 1);
            Ok(vec![live.clone()])
        },
        || {
            validation_count.set(validation_count.get() + 1);
            if validation_count.get() == 2 {
                Err("latest composition attempt digest changed".into())
            } else {
                Ok(())
            }
        },
        |delay| clock.set(clock.get() + delay),
        || clock.get(),
    )
    .expect_err("a changed attempt digest rejects even a stable process scan");

    assert!(error.contains("digest changed"));
    assert_eq!(scan_count.get(), 2);
    assert_eq!(validation_count.get(), 2);
}

#[test]
fn total_deadline_includes_the_stability_delay() {
    let live = member(4058, 'S', 58, 4058, 4058);
    let identity = leader_identity(4058, 58, 4058, 4058);
    let start = Instant::now();
    let clock = Cell::new(start);
    let scan_count = Cell::new(0);
    let validation_count = Cell::new(0);
    let deadline = start + Duration::from_secs(1);
    let error = observe_with_injected_scans(
        4058,
        Some(&identity),
        deadline,
        |_| {
            scan_count.set(scan_count.get() + 1);
            Ok(vec![live.clone()])
        },
        || {
            validation_count.set(validation_count.get() + 1);
            Ok(())
        },
        |delay| clock.set(clock.get() + delay + Duration::from_secs(1)),
        || clock.get(),
    )
    .expect_err("the shared deadline also bounds the stability wait");

    assert!(error.contains("deadline"));
    assert_eq!(scan_count.get(), 1, "no second scan starts after deadline");
    assert_eq!(
        validation_count.get(),
        2,
        "the attempt is rebound after timeout"
    );
}

#[test]
fn total_deadline_includes_scan_execution() {
    let live = member(4059, 'S', 59, 4059, 4059);
    let identity = leader_identity(4059, 59, 4059, 4059);
    let start = Instant::now();
    let clock = Cell::new(start);
    let scan_count = Cell::new(0);
    let validation_count = Cell::new(0);
    let deadline = start + Duration::from_secs(1);
    let error = observe_with_injected_scans(
        4059,
        Some(&identity),
        deadline,
        |_| {
            scan_count.set(scan_count.get() + 1);
            clock.set(clock.get() + Duration::from_secs(2));
            Ok(vec![live.clone()])
        },
        || {
            validation_count.set(validation_count.get() + 1);
            Ok(())
        },
        |_| {},
        || clock.get(),
    )
    .expect_err("the overall deadline also bounds scan execution");

    assert!(error.contains("deadline"));
    assert_eq!(scan_count.get(), 1, "no second scan starts after deadline");
    assert_eq!(
        validation_count.get(),
        2,
        "the attempt is rebound after timeout"
    );
}

#[test]
fn stable_zombie_only_group_exits_but_a_mixed_group_is_active() {
    let zombie_leader = member(4101, 'Z', 91, 4101, 4101);
    let identity = leader_identity(4101, 91, 4101, 4101);
    assert_eq!(
        classify_linux_process_group_scans(
            4101,
            Some(&identity),
            std::slice::from_ref(&zombie_leader),
            std::slice::from_ref(&zombie_leader),
        ),
        LinuxProcessGroupLiveness::Exited
    );

    let live_child = member(4102, 'S', 92, 4101, 4101);
    let mixed = vec![zombie_leader.clone(), live_child];
    assert_eq!(
        classify_linux_process_group_scans(4101, Some(&identity), &mixed, &mixed),
        LinuxProcessGroupLiveness::Active
    );
}

#[test]
fn live_group_is_active_then_empty_reaped_group_is_exited() {
    let identity = leader_identity(4201, 101, 4201, 4201);
    let live = member(4201, 'R', 101, 4201, 4201);
    assert_eq!(
        classify_linux_process_group_scans(
            4201,
            Some(&identity),
            std::slice::from_ref(&live),
            std::slice::from_ref(&live),
        ),
        LinuxProcessGroupLiveness::Active
    );
    let changed_session = member(4201, 'R', 101, 4201, 4202);
    assert_eq!(
        classify_linux_process_group_scans(
            4201,
            Some(&identity),
            std::slice::from_ref(&live),
            std::slice::from_ref(&changed_session),
        ),
        LinuxProcessGroupLiveness::Unknown,
        "a session change between scans is a PID/process-group reuse race"
    );
    assert_eq!(
        classify_linux_process_group_scans(4201, Some(&identity), &[], &[]),
        LinuxProcessGroupLiveness::Exited
    );
    assert_eq!(
        classify_linux_process_group_scans(4201, Some(&identity), &[live], &[]),
        LinuxProcessGroupLiveness::Unknown,
        "membership changing during the paired scan is a race"
    );
}

#[test]
fn missing_reused_or_inconsistent_leader_identity_is_unknown_while_members_remain() {
    let zombie = member(4301, 'Z', 111, 4301, 4301);
    assert_eq!(
        classify_linux_process_group_scans(
            4301,
            None,
            std::slice::from_ref(&zombie),
            std::slice::from_ref(&zombie),
        ),
        LinuxProcessGroupLiveness::Unknown
    );
    assert_eq!(
        classify_linux_process_group_scans(
            4301,
            Some(&leader_identity(4301, 112, 4301, 4301)),
            std::slice::from_ref(&zombie),
            std::slice::from_ref(&zombie),
        ),
        LinuxProcessGroupLiveness::Unknown,
        "a reused leader PID has a different starttime"
    );
    assert_eq!(
        classify_linux_process_group_scans(
            4301,
            Some(&leader_identity(4301, 111, 4301, 7)),
            std::slice::from_ref(&zombie),
            std::slice::from_ref(&zombie),
        ),
        LinuxProcessGroupLiveness::Unknown,
        "the session identity must also match"
    );
}

#[test]
fn proc_stat_parser_handles_parentheses_and_rejects_malformed_identity() {
    let mut fields = vec!["Z".to_string(), "1".into(), "4401".into(), "4401".into()];
    while fields.len() < 19 {
        fields.push("0".into());
    }
    fields.push("121".into());
    let stat = format!("4401 (command (worker)) {}\n", fields.join(" "));
    assert_eq!(
        parse_linux_process_stat(4401, &stat).expect("well-formed stat"),
        member(4401, 'Z', 121, 4401, 4401)
    );
    assert!(parse_linux_process_stat(4401, "4401 (broken) Z 1 2").is_err());
    assert!(parse_linux_process_stat(4402, &stat).is_err());
}

#[test]
fn proc_scanner_fails_closed_on_unreadable_racing_and_over_budget_entries() {
    let malformed = FakeProcRoot::new();
    let malformed_stat = malformed.path().join("4501");
    fs::create_dir_all(&malformed_stat).expect("numeric proc entry");
    fs::create_dir_all(malformed_stat.join("stat")).expect("unreadable stat directory");
    assert!(matches!(
        scan_linux_process_group_once(
            malformed.path(),
            4501,
            10,
            Instant::now() + Duration::from_secs(1)
        ),
        Err(LinuxProcessGroupScanError::Other(message))
            if message.contains("proc scan could not read")
    ));

    let missing_root = malformed.path().join("missing-proc-root");
    assert!(matches!(
        scan_linux_process_group_once(
            &missing_root,
            4501,
            10,
            Instant::now() + Duration::from_secs(1)
        ),
        Err(LinuxProcessGroupScanError::Other(message))
            if message.contains("cannot enumerate proc root")
    ));

    let racing = FakeProcRoot::new();
    let racing_entry = racing.path().join("4502");
    fs::create_dir_all(&racing_entry).expect("racing proc entry");
    assert!(matches!(
        scan_linux_process_group_once(
            racing.path(),
            4502,
            10,
            Instant::now() + Duration::from_secs(1)
        ),
        Err(LinuxProcessGroupScanError::StatEntryDisappeared { path, source })
            if path == racing_entry.join("stat")
                && source.kind() == std::io::ErrorKind::NotFound
    ));

    let over_budget = FakeProcRoot::new();
    over_budget.add_process(member(4503, 'S', 1, 4503, 4503));
    over_budget.add_process(member(4504, 'S', 2, 4504, 4504));
    assert!(matches!(
        scan_linux_process_group_once(
            over_budget.path(),
            4503,
            1,
            Instant::now() + Duration::from_secs(1)
        ),
        Err(LinuxProcessGroupScanError::Other(message))
            if message.contains("entry budget")
    ));

    let malformed_stat = FakeProcRoot::new();
    malformed_stat.add_process(member(4505, 'S', 3, 4505, 4505));
    fs::write(
        malformed_stat.path().join("4505/stat"),
        "4505 (malformed stat) Z 1 2\n",
    )
    .expect("write malformed stat contents");
    assert!(matches!(
        scan_linux_process_group_once(
            malformed_stat.path(),
            4505,
            10,
            Instant::now() + Duration::from_secs(1)
        ),
        Err(LinuxProcessGroupScanError::Other(message))
            if message.contains("proc scan could not parse")
    ));
}

#[test]
fn proc_scans_detect_pid_reuse_between_snapshots() {
    let proc_root = FakeProcRoot::new();
    let original = member(4601, 'Z', 131, 4601, 4601);
    proc_root.add_process(original.clone());
    let first = scan_linux_process_group_once(
        proc_root.path(),
        4601,
        10,
        Instant::now() + Duration::from_secs(1),
    )
    .expect("first complete scan");
    proc_root.write_stat(&member(4601, 'Z', 132, 4601, 4601));
    let second = scan_linux_process_group_once(
        proc_root.path(),
        4601,
        10,
        Instant::now() + Duration::from_secs(1),
    )
    .expect("second complete scan");
    assert_eq!(
        classify_linux_process_group_scans(
            4601,
            Some(&leader_identity(4601, 131, 4601, 4601)),
            &first,
            &second,
        ),
        LinuxProcessGroupLiveness::Unknown
    );
}

#[test]
fn cleanup_guard_rejects_a_changed_latest_attempt_digest() {
    let state = FakeProcRoot::new();
    let attempt_id = "digest-stability";
    let path = state.path().join(format!("{attempt_id}.json"));
    fs::write(&path, br#"{"activeProcessGroupId":77}"#).expect("initial attempt");
    let observed =
        current_attempt_file_digest(state.path(), attempt_id).expect("read initial attempt digest");
    require_attempt_digest_unchanged(state.path(), attempt_id, &observed)
        .expect("unchanged attempt digest");

    fs::write(&path, br#"{"activeProcessGroupId":78}"#).expect("changed attempt");
    assert!(require_attempt_digest_unchanged(state.path(), attempt_id, &observed).is_err());
}
