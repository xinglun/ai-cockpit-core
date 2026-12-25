use serde_json::Value;
use std::{io::Write, process::Output};

pub(crate) fn write_verify_mismatch(
    mut sink: impl Write,
    branch: &str,
    step: &str,
    output: &Output,
    result: &Value,
) {
    let outcome = match (
        result["gate"].as_str(),
        result["state"].as_str(),
        result["passed"].as_bool(),
    ) {
        (Some("verification_preconditions"), _, _) => "preconditions",
        (Some("verification_execution"), _, _) => "execution",
        (Some("verification_cleanup_unknown"), _, _) => "cleanup_unknown",
        (_, Some("planned"), _) => "planned",
        (_, _, Some(false)) => "not_passed",
        (_, _, Some(true)) => "passed",
        _ => "unclassified",
    };
    let status = output
        .status
        .code()
        .and_then(|code| u8::try_from(code).ok());
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&output.status);
    #[cfg(not(unix))]
    let signal: Option<i32> = None;
    let (kind, value) = match (status, signal) {
        (Some(code), _) => ("exit", code),
        (_, Some(signal @ 1..=127)) => ("signal", signal as u8),
        _ => ("unknown", 0),
    };
    let _ = writeln!(
        sink,
        "COCKPIT_COMMITTED_SCOPE_STATUS:{branch}:{step}:{kind}:{value}:{outcome}"
    );
}
