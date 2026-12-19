use std::{cell::Cell, io::Write, time::Instant};

thread_local! {
    static INDEX: Cell<u32> = const { Cell::new(0) };
}
const FLAG: &str = "COCKPIT_PRIVATE_CANDIDATE_PREPOLICY_TRACE";
struct Mark {
    step: u8,
    sequence: u32,
    start: Instant,
}

fn emit(mark: &Mark, edge: &'static str, result: &'static str) {
    let pass = if std::env::var_os("RUSTDOCFLAGS").as_deref()
        == Some(std::ffi::OsStr::new("-D warnings"))
    {
        "strict"
    } else {
        "initial"
    };
    let _ = writeln!(
        std::io::stderr().lock(),
        "candidate_inner_prepolicy pass={pass} seq={} step={:02} edge={edge} result={result} elapsed_ms={}",
        mark.sequence,
        mark.step,
        mark.start.elapsed().as_millis()
    );
}

pub(crate) fn pair<T, E>(
    step: u8,
    outcome: impl FnOnce(&Result<T, E>) -> &'static str,
    operation: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    if std::env::var_os(FLAG).as_deref() != Some(std::ffi::OsStr::new("1")) {
        return operation();
    }
    let sequence = INDEX.with(|n| {
        let seq = n.get();
        n.set(seq.saturating_add(1));
        seq
    });
    let mark = Mark {
        step,
        sequence,
        start: Instant::now(),
    };
    if sequence < 48 {
        emit(&mark, "in", "unknown");
    }
    if sequence == 48 {
        emit(&mark, "overflow", "unknown");
    }
    let result = operation();
    let category = outcome(&result);
    if sequence < 48 || !matches!(category, "ok" | "not_needed") {
        emit(&mark, "out", category);
    }
    result
}

pub(crate) fn simple<T, E>(step: u8, operation: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    pair(step, |r| if r.is_ok() { "ok" } else { "error" }, operation)
}

pub(crate) fn status(
    step: u8,
    operation: impl FnOnce() -> std::io::Result<std::process::Output>,
) -> std::io::Result<std::process::Output> {
    pair(
        step,
        |r| match r {
            Ok(out) if out.status.success() => "ok",
            Ok(out) if out.status.code().is_some() => "nonzero",
            Ok(_) => "no_exit_code",
            Err(_) => "io_error",
        },
        operation,
    )
}

pub(crate) fn git<T>(r: &Result<T, cockpit_git::GitError>) -> &'static str {
    use cockpit_git::GitError;
    match r {
        Ok(_) => "ok",
        Err(GitError::CommandTimeout { timeout_ms: 0 }) => "deadline_before_spawn",
        Err(GitError::CommandTimeout { .. }) => "command_deadline",
        Err(GitError::OutputPipeCloseTimeout { .. }) => "pipe_close_deadline",
        Err(GitError::OutputLimitExceeded { .. }) => "output_limit",
        Err(GitError::Command(_)) => "git_error",
        Err(_) => "other_git_error",
    }
}
