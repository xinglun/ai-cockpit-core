mod mac_phase_status;

use super::LocalNativeRequest;
use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use cockpit_release::release_native_test_lane::NativeReleaseTestLane;
use mac_phase_status::{MacPhase, MacPhaseFailure, MacRoleFailure, decode_mac_phase_status};
use std::{
    env,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const MAC_TOOLS: &[&str] = &[
    "ci-workflow-tools",
    "cockpit-ci-build-warning-runner",
    "cockpit-macos-cargo-child-observer",
    "cockpit-macos-cargo-observation-plan",
    "cockpit-macos-rustdoc-population",
];
const WINDOWS_TOOLS: &[&str] = &[
    "cockpit-windows-suite-aggregate.exe",
    "cockpit-ci-build-warning-runner.exe",
];

pub(super) fn execute(
    request: &LocalNativeRequest,
    lane: NativeReleaseTestLane,
    scratch: &Path,
    owner: Option<Instant>,
) -> Result<serde_json::Value> {
    let mac = lane.os() == "macos";
    let names = match lane.os() {
        "macos" => MAC_TOOLS,
        "windows" => WINDOWS_TOOLS,
        _ => anyhow::bail!("this lane uses the registered Linux workspace Gate owner"),
    };
    let directory = request
        .suite_tool_dir
        .as_ref()
        .context("approved platform tool directory missing")?;
    ensure!(
        directory.is_absolute()
            && directory.canonicalize()? == *directory
            && !directory.starts_with(&request.repo)
            && !directory.starts_with(scratch),
        "platform suite needs the fixed independently staged controller tools"
    );
    let pins = request
        .suite_tool_digests
        .as_deref()
        .context("approved platform tool digests missing")?
        .split(',')
        .collect::<Vec<_>>();
    ensure!(pins.len() == names.len(), "wrong fixed platform tool tuple");
    let files = names
        .iter()
        .map(|name| directory.join(name))
        .collect::<Vec<_>>();
    let verify = || -> Result<()> {
        for (file, expected) in files.iter().zip(&pins) {
            ensure!(
                file.canonicalize()? == *file
                    && std::fs::symlink_metadata(file)?.is_file()
                    && cockpit_release::manifest::sha256_file(file)? == *expected,
                "fixed platform suite tool differs from the approved digest"
            );
        }
        Ok(())
    };
    verify()?;
    let seconds = request
        .suite_budget_seconds
        .context("reviewed platform suite deadline missing")?;
    let mut command = Command::new(&files[0]);
    let path = native_path(request)?;
    let home = scratch.join("home");
    std::fs::create_dir(&home)?;
    command
        .env_clear()
        .current_dir(&request.repo)
        .env("PATH", path)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("TMPDIR", scratch)
        .env("TMP", scratch)
        .env("TEMP", scratch)
        .env("CARGO_HOME", &request.cargo_home)
        .env("CARGO_NET_OFFLINE", "true")
        .env(
            "RUSTC",
            crate::native_gate_execution::registered_test_environment::sibling_compiler(
                &request.cargo,
            ),
        );
    if mac {
        ensure!(
            (1..=7200).contains(&seconds),
            "unreviewed Mac suite job timeout"
        );
        command
            .args([
                "mac-observe-native-test-only",
                &request.head,
                &request.tree,
                lane.target(),
            ])
            .env("GITHUB_WORKSPACE", &request.repo)
            .env("RUNNER_TEMP", scratch)
            .env("CI_MAC_CARGO", &request.cargo)
            .env("CI_MAC_WARNING_RUNNER", &files[1])
            .env("CI_MAC_CHILD_OBSERVER", &files[2])
            .env("CI_MAC_PLAN", &files[3])
            .env("CI_MAC_POPULATION", &files[4]);
        for key in ["GITHUB_WORKFLOW_SHA", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT"] {
            command.env(
                key,
                env::var_os(key).context("Mac phase requires an existing owned job scope")?,
            );
        }
    } else {
        let workflow = request
            .windows_workflow
            .as_ref()
            .context("reviewed Windows CI workflow binding missing")?;
        let expected = request
            .windows_workflow_digest
            .as_deref()
            .context("reviewed Windows workflow digest missing")?;
        ensure!(
            !workflow.starts_with(&request.repo),
            "Windows budget must come from the reviewed controller workflow"
        );
        let workflow_bytes = cockpit_cli::release_cargo_configuration::read_diagnostic_regular(
            workflow.parent().context("Windows workflow root missing")?,
            workflow,
            1024 * 1024,
        )?;
        ensure!(
            Digest::sha256_bytes(&workflow_bytes).as_str() == expected,
            "Windows workflow bytes changed from the reviewed budget source"
        );
        let approved =
            cockpit_verification::workflow_structure::windows_native_suite_budget_seconds(
                std::str::from_utf8(&workflow_bytes)?,
            )
            .map_err(|error| anyhow::anyhow!("{error:?}"))?;
        ensure!(
            seconds == approved,
            "Windows suite cutoff differs from the reviewed source"
        );
        command
            .arg("--observe-native-test-only")
            .arg(&request.repo)
            .arg(scratch)
            .args([
                request.head.as_str(),
                request.tree.as_str(),
                &seconds.to_string(),
            ]);
        for key in [
            "SystemRoot",
            "SystemDrive",
            "WINDIR",
            "INCLUDE",
            "LIB",
            "LIBPATH",
        ] {
            if let Some(value) = env::var_os(key) {
                command.env(key, value);
            }
        }
    };
    let deadline = super::phase_deadline(Duration::from_secs(seconds), owner)?;
    let maximum = usize::try_from(cockpit_verification::MAX_TASK_OUTPUT_CAPTURE_BYTES)?;
    let output = cockpit_agent::run_bounded_probe_until(command, deadline, maximum, maximum)?;
    #[cfg(target_os = "macos")]
    if mac
        && matches!(output.status.code(), Some(236 | 237))
        && mac_phase_status::c8_diary_subject(&request.head, &request.tree, lane.target())
        && Instant::now() < deadline
        && verify().is_ok()
    {
        let observed = std::str::from_utf8(&output.stdout)?;
        let mut records = observed
            .lines()
            .filter(|line| line.starts_with("mac_c8_position_only "));
        if let Some(line) = records.next()
            && records.next().is_none()
            && c8_position_line(line)
        {
            eprintln!("{line}");
            for mode in ["serial", "default"] {
                let mut cases = observed
                    .lines()
                    .filter(|record| c8_case_line(record, line) == Some(mode));
                if let Some(record) = cases.next()
                    && cases.next().is_none()
                    && output.status.code() == Some(236)
                {
                    eprintln!("{record}");
                }
            }
        }
        if output.status.code() == Some(237) {
            eprintln!(
                "mac_c8_repository_case_stage stage=post_plan_projection outcome=helper_nonzero formal=false complete=false"
            );
        }
        anyhow::bail!("C8 repository case differential; native suite not executed");
    }
    if !output.status.success()
        && let Some(line) = mac_phase_failure_line(mac, output.status.code())
        && Instant::now() < deadline
        && verify().is_ok()
        && Instant::now() < deadline
    {
        eprintln!("{line}");
        if let Some(context) = mac_role_failure_line(mac, output.status.code()) {
            eprintln!("{context}");
        }
        if let Some(context) = mac_library_lane_failure_line(mac, output.status.code()) {
            eprintln!("{context}");
        }
        #[cfg(target_os = "macos")]
        if mac
            && c8_diary_terminal_bound(
                &request.head,
                &request.tree,
                lane.target(),
                output.status.code(),
            )
            && let Ok(record) = cockpit_cli::release_cargo_configuration::read_diagnostic_regular(
                scratch,
                &scratch.join("mac-c8-libraries-owner.diary"),
                200,
            )
            && let Ok(text) = std::str::from_utf8(&record)
            && let Some((terminal, ordinal, digest)) = mac_phase_status::c8_diary_line(text)
        {
            eprintln!(
                "mac_c8_libraries_diary terminal={terminal} ordinal={ordinal} plan_sha256={digest} formal=false complete=false"
            );
        }
    }
    if !mac
        && !output.status.success()
        && let Some(code) = output.status.code()
    {
        use cockpit_verification::workflow_structure::windows_native_checks::suite_failure::{
            AgentAdapterContext, Failure,
        };
        let context = AgentAdapterContext::decode(code);
        if let Some(line) = Failure::decode(code)
            .or_else(|| context.map(AgentAdapterContext::failure))
            .and_then(Failure::line)
        {
            eprintln!("{line}");
        }
        if let Some(context) = context {
            use cockpit_verification::workflow_structure::windows_native_checks::agent_adapter_phase::Phase;
            use std::io::Write as _;
            let phase = match context.phase() {
                Some(Phase::Compile) => "cargo_compile_failure_marker_observed",
                Some(Phase::Test) => "failed_test_suite_terminal_observed",
                None => "unknown",
            };
            let _ = writeln!(
                std::io::stderr().lock(),
                "release_tests_windows_check_context_v1 role=boundaries check=2 slots={} cargo_jobs={} rustflags_present={} test_phase={phase}",
                context.slot_count(),
                context.cargo_jobs(),
                context.rustflags_present(),
            );
        }
    }
    ensure!(
        output.status.success(),
        "existing native suite owner failed its own validation"
    );
    let stdout = std::str::from_utf8(&output.stdout)?;
    let (component, terminal) = if mac {
        let expected = format!(
            "mac_native_test_only class=local_phase_observation candidate={} tree={} target={} phases=6 formal_receipt=false",
            request.head,
            request.tree,
            lane.target()
        );
        ensure!(
            stdout.lines().filter(|line| *line == expected).count() == 1,
            "missing or repeated Mac wrapper terminal"
        );
        ("mac_workspace", expected)
    } else {
        let prefix = format!(
            "windows_native_test_only class=local_phase_observation candidate={} tree={} roles=",
            request.head, request.tree
        );
        let matching = stdout
            .lines()
            .filter(|line| {
                line.strip_prefix(&prefix).is_some_and(|rest| {
                    let Some((counts, "")) = rest.split_once(" formal_receipt=false") else {
                        return false;
                    };
                    let Some((roles, checks)) = counts.split_once(" checks=") else {
                        return false;
                    };
                    [roles, checks]
                        .iter()
                        .all(|value| value.parse::<usize>().is_ok_and(|value| value > 0))
                })
            })
            .collect::<Vec<_>>();
        let [line] = matching.as_slice() else {
            anyhow::bail!("missing or repeated Windows wrapper terminal");
        };
        ("windows_native_suites", (*line).to_owned())
    };
    verify()?;
    Ok(serde_json::json!({
        "class": "local_existing_native_suite_observation",
        "suite": component,
        "terminalDigest": Digest::sha256_bytes(terminal.as_bytes()).as_str(),
        "stdoutDigest": Digest::sha256_bytes(&output.stdout).as_str(),
        "stderrDigest": Digest::sha256_bytes(&output.stderr).as_str(),
        "directExit": 0,
        "completeNativeGateLedger": false,
        "unmanagedDescendantsUnproved": mac,
    }))
}

#[cfg(any(target_os = "macos", test))]
fn c8_position_line(line: &str) -> bool {
    let fields: Vec<_> = line.split(' ').collect();
    let ident = |field: &str, prefix: &str| {
        field.strip_prefix(prefix).is_some_and(|value| {
            !value.is_empty()
                && value.len() <= 80
                && value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
    };
    let digest = |field: &str, prefix: &str| {
        field.strip_prefix(prefix).is_some_and(|value| {
            value.len() == 64
                && value
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
    };
    matches!(fields.as_slice(), [
        "mac_c8_position_only", "ordinal=12", package, target, plan, binary, "formal=false", "complete=false"
    ] if ident(package, "package=") && ident(target, "target=")
        && digest(plan, "plan_sha256=") && digest(binary, "binary_sha256="))
}

#[cfg(any(target_os = "macos", test))]
fn c8_case_line<'a>(line: &'a str, position: &str) -> Option<&'a str> {
    let fields: Vec<_> = line.split(' ').collect();
    let [
        "mac_c8_repository_case",
        mode,
        app,
        value,
        observer,
        out,
        err,
        active,
        family,
        completed,
        listed,
        hash,
        "formal=false",
        "complete=false",
    ] = fields.as_slice()
    else {
        return None;
    };
    let mode = mode.strip_prefix("mode=")?;
    let value = c8_count(value, "value=")?;
    let active = c8_count(active, "active=")?;
    let completed = c8_count(completed, "completed=")?;
    let listed = c8_count(listed, "listed=")?;
    let app = match *app {
        "app=exit_zero" | "app=unknown" => value == 0,
        "app=exit_nonzero" => (1..=255).contains(&value),
        "app=signal" => (1..=31).contains(&value),
        _ => false,
    };
    (app && matches!(mode, "serial" | "default")
        && (mode == "serial" || active == 0)
        && (if active == 0 {
            *family == "family=none"
        } else {
            matches!(
                *family,
                "family=archived_reopen"
                    | "family=evidence_store"
                    | "family=governance"
                    | "family=lifecycle"
                    | "family=repository_facade"
                    | "family=resource_lifecycle"
                    | "family=review_ledger"
                    | "family=other"
            )
        })
        && (1..=4096).contains(&listed)
        && active <= listed
        && completed <= listed
        && matches!(
            *observer,
            "observer=terminal" | "observer=reaped_timeout" | "observer=unknown"
        )
        && matches!(*out, "stdout_eof=true" | "stdout_eof=false")
        && matches!(*err, "stderr_eof=true" | "stderr_eof=false")
        && position.split(' ').nth(4) == Some(*hash))
    .then_some(mode)
}

#[cfg(any(target_os = "macos", test))]
fn c8_count(field: &str, prefix: &str) -> Option<usize> {
    let text = field.strip_prefix(prefix)?;
    let value: usize = text.parse().ok()?;
    (value.to_string() == text).then_some(value)
}

#[cfg(test)]
#[test]
fn c8_case_projection_checks_flags_counts_and_digest() {
    let hash = "b".repeat(64);
    let position = format!(
        "mac_c8_position_only ordinal=12 package=cockpit-repository target=cockpit_repository plan_sha256={hash} binary_sha256={} formal=false complete=false",
        "a".repeat(64)
    );
    let row = format!(
        "mac_c8_repository_case mode=serial app=unknown value=0 observer=reaped_timeout stdout_eof=false stderr_eof=true active=4 family=lifecycle completed=3 listed=25 plan_sha256={hash} formal=false complete=false"
    );
    assert_eq!(c8_case_line(&row, &position), Some("serial"));
    for (from, to) in [
        ("mode=serial", "mode=default"),
        ("active=4", "active=26"),
        ("value=0", "value=1"),
        ("stderr_eof=true", "stderr_eof=unknown"),
        ("listed=25", "listed=0"),
        (&hash, "old"),
    ] {
        assert_eq!(c8_case_line(&row.replace(from, to), &position), None);
    }
}

#[cfg(test)]
#[test]
fn c8_position_projection_rejects_malformed_records() {
    let marker = format!(
        "mac_c8_position_only ordinal=12 package=cockpit-test target=cockpit_test plan_sha256={} binary_sha256={} formal=false complete=false",
        "f".repeat(64),
        "1".repeat(64)
    );
    assert!(c8_position_line(&marker));
    for (from, to) in [
        ("ordinal=12", "ordinal=11"),
        ("package=cockpit-test", "package="),
        ("target=cockpit_test", "target=../path"),
        ("complete=false", "complete=true"),
        ("formal=false", "formal=true"),
        ("plan_sha256=", "plan_sha256=A"),
        ("binary_sha256=", "binary_sha256=/"),
        (" target=", "  target="),
    ] {
        assert!(!c8_position_line(&marker.replacen(from, to, 1)));
    }
    assert!(!c8_position_line(&format!("{marker} path=/tmp")));
}
#[cfg(any(target_os = "macos", test))]
fn c8_diary_terminal_bound(head: &str, tree: &str, target: &str, status: Option<i32>) -> bool {
    mac_phase_status::c8_diary_subject(head, tree, target)
        && matches!(
            MacRoleFailure::decode(status),
            Some(MacRoleFailure::LibraryObserver(
                mac_phase_status::MacObserverCheckpoint::DiaryWritten
            ))
        )
}

fn mac_phase_failure_line(mac: bool, status: Option<i32>) -> Option<String> {
    if !mac {
        return None;
    }
    let (phase, kind) = decode_mac_phase_status(status).or_else(|| {
        MacRoleFailure::decode(status).map(|_| (MacPhase::Roles, MacPhaseFailure::PhaseError))
    })?;
    let kind = match kind {
        MacPhaseFailure::ReturnedNonzero => "phase_returned_nonzero",
        MacPhaseFailure::PhaseError => "phase_error",
    };
    Some(format!(
        "mac_native_test_only phase={} outcome={kind}",
        phase.name()
    ))
}

fn mac_role_failure_line(mac: bool, status: Option<i32>) -> Option<String> {
    if !mac {
        return None;
    }
    let (_, role, branch) = MacRoleFailure::decode(status)?.wire();
    Some(format!(
        "mac_native_test_only_role_failure role={role} branch={branch} lane=unknown nested_cause=unknown"
    ))
}

fn mac_library_lane_failure_line(mac: bool, status: Option<i32>) -> Option<String> {
    if !mac {
        return None;
    }
    let failure = match MacRoleFailure::decode(status)? {
        MacRoleFailure::LibraryObserver(checkpoint) => {
            return Some(format!(
                "mac_native_test_only_library_lane_failure role=libraries-docs lane=libraries branch=observer_nonzero nested_cause={}",
                checkpoint.name()
            ));
        }
        MacRoleFailure::LibraryLane(failure) => failure,
        _ => return None,
    };
    Some(format!(
        "mac_native_test_only_library_lane_failure role=libraries-docs lane={} branch={} nested_cause=unknown",
        failure.0.name(),
        failure.1.name(),
    ))
}

pub(super) fn native_path(request: &LocalNativeRequest) -> Result<std::ffi::OsString> {
    let mut paths = vec![
        request
            .cargo
            .parent()
            .context("Cargo parent missing")?
            .to_path_buf(),
        request
            .git
            .parent()
            .context("Git parent missing")?
            .to_path_buf(),
    ];
    #[cfg(unix)]
    paths.extend([Path::new("/usr/bin").into(), Path::new("/bin").into()]);
    #[cfg(windows)]
    paths.push(super::windows_drive_path::canonical_exact(
        &std::path::PathBuf::from(env::var_os("SystemRoot").context("Windows SystemRoot missing")?)
            .join("System32"),
    )?);
    ensure!(
        paths
            .iter()
            .all(|path| path.is_absolute() && !path.starts_with(&request.repo)),
        "native suite path is not isolated from candidate sources"
    );
    for (name, approved) in [("cargo", &request.cargo), ("git", &request.git)] {
        let label = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let visible = paths.iter().find_map(|directory| {
            let file = directory.join(&label);
            file.is_file().then_some(file)
        });
        #[cfg(windows)]
        let visible = visible
            .as_deref()
            .map(super::windows_drive_path::canonical_exact)
            .transpose()?;
        ensure!(
            visible.as_ref() == Some(approved),
            "native suite executable search differs from the pinned tool: {name}"
        );
    }
    #[cfg(windows)]
    let paths = paths
        .iter()
        .map(|directory| super::windows_drive_path::path_for_search_directory(directory))
        .collect::<Result<Vec<_>>>()?;
    Ok(env::join_paths(paths)?)
}

#[cfg(test)]
pub(in super::super) fn assert_mac_phase_diagnostics_require_bound_direct_failure_status() {
    let status = Some(
        MacRoleFailure::LibraryObserver(mac_phase_status::MacObserverCheckpoint::DiaryWritten)
            .wire()
            .0,
    );
    let (head, tree, target) = (
        mac_phase_status::C8_DIARY_HEAD,
        mac_phase_status::C8_DIARY_TREE,
        mac_phase_status::C8_DIARY_TARGET,
    );
    assert!(c8_diary_terminal_bound(head, tree, target, status));
    let old = Some(
        MacRoleFailure::LibraryObserver(
            mac_phase_status::MacObserverCheckpoint::ObservedChildTerminal,
        )
        .wire()
        .0,
    );
    for code in [None, Some(0), Some(101), old] {
        assert!(!c8_diary_terminal_bound(head, tree, target, code));
    }
    assert!(!c8_diary_terminal_bound("foreign", tree, target, status));
    assert!(!c8_diary_terminal_bound(head, "foreign", target, status));
    assert!(!c8_diary_terminal_bound(
        head,
        tree,
        "aarch64-apple-darwin",
        status
    ));
    let expected = [
        "precompile",
        "plan",
        "scanner",
        "roles",
        "cleanup",
        "aggregate",
    ];
    for (index, phase) in expected.into_iter().enumerate() {
        for (offset, kind) in [(0, "phase_returned_nonzero"), (1, "phase_error")] {
            let code = Some(160 + index as i32 * 2 + offset);
            assert_eq!(
                mac_phase_failure_line(true, code).as_deref(),
                Some(format!("mac_native_test_only phase={phase} outcome={kind}").as_str())
            );
            assert_eq!(mac_phase_failure_line(false, code), None);
        }
    }
    for (code, role, branch) in [
        (172, "none", "roles_scratch_prepare"),
        (173, "none", "roles_scratch_cleanup"),
        (174, "libraries-docs", "role_work_prepare"),
        (179, "harness-a", "role_dispatch_io"),
        (180, "harness-a", "role_child_nonzero"),
        (185, "harness-b", "role_result_promote"),
    ] {
        let status = Some(code);
        assert_eq!(
            mac_phase_failure_line(true, status).as_deref(),
            Some("mac_native_test_only phase=roles outcome=phase_error"),
        );
        assert_eq!(
            mac_role_failure_line(true, status).as_deref(),
            Some(format!("mac_native_test_only_role_failure role={role} branch={branch} lane=unknown nested_cause=unknown").as_str()),
        );
        assert_eq!(mac_phase_failure_line(false, status), None);
        assert_eq!(mac_role_failure_line(false, status), None);
    }
    for (code, lane, branch) in [
        (192, "libraries", "observer_dispatch_io"),
        (193, "libraries", "observer_nonzero"),
        (194, "libraries", "lane_plan_copy_io"),
        (195, "rustdoc", "observer_dispatch_io"),
        (196, "rustdoc", "observer_nonzero"),
        (197, "rustdoc", "lane_plan_copy_io"),
    ] {
        assert_eq!(
            mac_phase_failure_line(true, Some(code)).as_deref(),
            Some("mac_native_test_only phase=roles outcome=phase_error")
        );
        assert_eq!(
            mac_role_failure_line(true, Some(code)).as_deref(),
            Some(
                "mac_native_test_only_role_failure role=libraries-docs branch=role_child_nonzero lane=unknown nested_cause=unknown"
            )
        );
        assert_eq!(mac_library_lane_failure_line(true, Some(code)).as_deref(), Some(format!("mac_native_test_only_library_lane_failure role=libraries-docs lane={lane} branch={branch} nested_cause=unknown").as_str()));
        assert_eq!(mac_library_lane_failure_line(false, Some(code)), None);
    }
    for code in [
        None,
        Some(0),
        Some(1),
        Some(159),
        Some(186),
        Some(191),
        Some(198),
        Some(255),
        Some(i32::MIN),
    ] {
        assert_eq!(mac_phase_failure_line(true, code), None);
        assert_eq!(mac_role_failure_line(true, code), None);
        assert_eq!(mac_library_lane_failure_line(true, code), None);
    }
}
