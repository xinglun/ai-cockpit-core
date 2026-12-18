use std::path::Path;

use cockpit_verification::workflow_structure::windows_native_checks::{
    WindowsRole, progress::{ResultKind, WindowsTrace}, selected_local_windows_checks,
};

fn role_id(role: WindowsRole) -> &'static str {
    match role {
        WindowsRole::Boundaries => "role-boundaries",
        WindowsRole::RepositoryLifecycle => "role-repository-library-lifecycle",
        WindowsRole::RepositoryRemaining => "role-repository-library-remaining",
    }
}

fn suite_checks() -> impl Iterator<Item = (usize, WindowsRole, cockpit_core::Digest)> {
    selected_local_windows_checks(true).enumerate().map(|(ordinal, check)| {
        (ordinal, check.role, cockpit_core::Digest::sha256_bytes(check.arguments.as_bytes()))
    })
}

pub(in crate::native_gate_execution) fn canonical_suite_roster() -> serde_json::Value {
    serde_json::Value::Array(suite_checks().map(|(ordinal, role, command)| {
        serde_json::json!({"ordinal":ordinal,"role":role_id(role),"command":command.as_str()})
    }).collect())
}

pub(super) fn project_windows_progress(scratch: &Path, head: &str, tree: &str) {
    let Ok(trace) = WindowsTrace::new(scratch, head, tree) else {
        eprintln!(
            "release_tests_windows_progress_v1 candidate={head} tree={tree} target=x86_64-pc-windows-msvc id=scope event=inventory state=evidence_missing ms=0 exit=none formal=false"
        );
        return;
    };
    let checks = suite_checks().collect::<Vec<_>>();
    let emit = |id: &str, event: &str, state: &str, ms: u64, exit: Option<i32>| {
        let exit = exit.map_or_else(|| "none".into(), |code| code.to_string());
        eprintln!(
            "release_tests_windows_progress_v1 candidate={head} tree={tree} target=x86_64-pc-windows-msvc id={id} event={event} state={state} ms={ms} exit={exit} formal=false"
        );
    };
    let view = |id: &str, unstarted_proved: bool| -> Option<ResultKind> {
        let pair = (trace.read(id, true), trace.read(id, false));
        if unstarted_proved && !matches!(pair, (Ok(None), Ok(None))) {
            emit(id, "inventory", "evidence_missing", 0, None);
            return None;
        }
        match pair {
            (Ok(Some(entered)), Ok(Some(done))) if done.elapsed_ms >= entered.elapsed_ms => {
                emit(id, "enter", "entered", entered.elapsed_ms, None);
                let (state, code) = match done.kind {
                    ResultKind::Passed => ("passed", Some(0)),
                    ResultKind::ChildNonzero(code) => ("child_nonzero", Some(code)),
                    ResultKind::Deadline => ("deadline", None),
                    ResultKind::Io => ("io", None),
                    ResultKind::Rejected => ("rejected", None),
                    _ => ("evidence_missing", None),
                };
                emit(id, "leave", state, done.elapsed_ms, code);
                Some(done.kind)
            }
            (Ok(Some(entered)), Ok(None)) => {
                emit(id, "enter", "entered", entered.elapsed_ms, None);
                emit(id, "leave", "unknown", entered.elapsed_ms, None);
                None
            }
            (Ok(None), Ok(None)) => {
                emit(
                    id,
                    "inventory",
                    if unstarted_proved {
                        "not_started"
                    } else {
                        "unknown"
                    },
                    0,
                    None,
                );
                None
            }
            _ => {
                emit(id, "inventory", "evidence_missing", 0, None);
                None
            }
        }
    };
    let source = view("source-before", false);
    let scratch_state = view(
        "scratch",
        source.is_some_and(|outcome| outcome != ResultKind::Passed),
    );
    let schedule = view(
        "schedule",
        scratch_state.is_some_and(|outcome| outcome != ResultKind::Passed),
    );
    let mut roles_passed = 0usize;
    let mut checks_passed = 0usize;
    for role in [
        WindowsRole::Boundaries,
        WindowsRole::RepositoryLifecycle,
        WindowsRole::RepositoryRemaining,
    ] {
        let stage_blocked = source.is_some_and(|outcome| outcome != ResultKind::Passed)
            || scratch_state.is_some_and(|outcome| outcome != ResultKind::Passed);
        roles_passed += usize::from(view(role_id(role), stage_blocked) == Some(ResultKind::Passed));
        let mut blocked = stage_blocked;
        for (ordinal, _, command) in checks.iter().filter(|(_, check_role, _)| *check_role == role) {
            let id = format!("check-{ordinal}");
            eprintln!(
                "release_tests_windows_check_binding_v1 candidate={head} tree={tree} target=x86_64-pc-windows-msvc role={} check={ordinal} command={} formal=false",
                role_id(role),
                command.as_str()
            );
            let terminal = view(&id, blocked);
            checks_passed += usize::from(terminal == Some(ResultKind::Passed));
            blocked |= terminal.is_some_and(|outcome| outcome != ResultKind::Passed);
        }
    }
    let after = view(
        "source-after",
        schedule.is_some_and(|outcome| outcome != ResultKind::Passed),
    );
    let cleanup = view(
        "cleanup",
        after.is_some_and(|outcome| outcome != ResultKind::Passed)
            || schedule.is_some_and(|outcome| outcome != ResultKind::Passed),
    );
    let complete = roles_passed == 3
        && checks_passed == checks.len()
        && [source, scratch_state, schedule, after, cleanup]
            .iter()
            .all(|state| *state == Some(ResultKind::Passed));
    eprintln!(
        "release_tests_windows_observation_v1 candidate={head} tree={tree} target=x86_64-pc-windows-msvc state={} roles={roles_passed} checks={checks_passed} expected_roles=3 expected_checks={} formal=false",
        if complete { "complete" } else { "incomplete" },
        checks.len()
    );
}
