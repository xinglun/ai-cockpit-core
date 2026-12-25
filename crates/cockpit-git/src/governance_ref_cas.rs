use super::{
    GitError, READ_ONLY_OBSERVATION, bounded_process_output_with_input_file,
    bounded_process_output_with_timeout, valid_commit_oid,
};
use std::{
    io::{Seek, Write},
    path::Path,
    process::Command,
    time::Duration,
};

pub const GOVERNANCE_AUTHORITY_REF: &str = "refs/ai-cockpit/governance/authority";
pub const GOVERNANCE_RULE_REF: &str = "refs/ai-cockpit/governance/rules";

const REF_TRANSACTION_BUDGET: Duration = Duration::from_secs(15);
const REF_REPORT_LIMIT: usize = 8192;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GovernanceRefUpdate {
    Acknowledged,
    Unconfirmed,
}

pub fn compare_and_update_governance_refs(
    repository: &Path,
    authority_oid: &str,
    previous_rule: Option<&str>,
    next_rule: &str,
) -> Result<GovernanceRefUpdate, GitError> {
    if READ_ONLY_OBSERVATION.get() {
        return Err(GitError::Command(
            "rule ref writes are not available during observation".into(),
        ));
    }
    let oid = |value: &str| {
        valid_commit_oid(value)
            && value.len() == next_rule.len()
            && value.bytes().all(|b| !b.is_ascii_uppercase())
            && value.bytes().any(|b| b != b'0')
    };
    if !oid(next_rule) || !oid(authority_oid) || previous_rule.is_some_and(|value| !oid(value)) {
        return Err(GitError::Command(
            "rule ref transaction needs exact Git object IDs".into(),
        ));
    }

    let repository = repository
        .canonicalize()
        .map_err(|_| GitError::InvalidTopology(repository.into()))?;
    #[cfg(windows)]
    let git_repository = crate::local_transport::canonical_windows_git_operand(&repository)
        .ok_or_else(|| GitError::InvalidTopology(repository.clone()))?;
    #[cfg(windows)]
    let git_repository = std::ffi::OsStr::new(git_repository.as_ref());
    #[cfg(not(windows))]
    let git_repository = repository.as_os_str();
    let command = || {
        let mut command = Command::new("git");
        for (key, _) in std::env::vars_os() {
            if key
                .to_string_lossy()
                .to_ascii_uppercase()
                .starts_with("GIT_")
            {
                command.env_remove(key);
            }
        }
        command
            .args(["--no-replace-objects", "--git-dir"])
            .arg(git_repository)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_NO_LAZY_FETCH", "1")
            .env("GIT_ALLOW_PROTOCOL", "");
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        command
    };

    let mut probe = command();
    probe.args(["rev-parse", "--is-bare-repository"]);
    let bare =
        bounded_process_output_with_timeout(probe, REF_REPORT_LIMIT, REF_TRANSACTION_BUDGET)?;
    if !bare.success || !matches!(bare.stdout.as_slice(), b"true\n" | b"true\r\n") {
        return Err(GitError::Command(
            "rule ref transaction requires provider-owned bare Git storage".into(),
        ));
    }
    for name in [GOVERNANCE_AUTHORITY_REF, GOVERNANCE_RULE_REF] {
        let mut direct = command();
        direct.args(["symbolic-ref", "--quiet", name]);
        let result =
            bounded_process_output_with_timeout(direct, REF_REPORT_LIMIT, REF_TRANSACTION_BUDGET)?;
        if result.exit_code != Some(1) || !result.stdout.is_empty() || !result.stderr.is_empty() {
            return Ok(GovernanceRefUpdate::Unconfirmed);
        }
    }
    let mut probe = command();
    probe.args(["cat-file", "-t", next_rule]);
    let object =
        bounded_process_output_with_timeout(probe, REF_REPORT_LIMIT, REF_TRANSACTION_BUDGET)?;
    if !object.success || !matches!(object.stdout.as_slice(), b"commit\n" | b"commit\r\n") {
        return Err(GitError::Command(
            "next rule must name an existing commit".into(),
        ));
    }
    let input = (|| -> std::io::Result<std::fs::File> {
        let mut input = tempfile::tempfile()?;
        writeln!(
            input,
            "start\noption no-deref\nverify {GOVERNANCE_AUTHORITY_REF} {authority_oid}"
        )?;
        if let Some(previous) = previous_rule {
            writeln!(
                input,
                "option no-deref\nupdate {GOVERNANCE_RULE_REF} {next_rule} {previous}"
            )?;
        } else {
            writeln!(
                input,
                "option no-deref\ncreate {GOVERNANCE_RULE_REF} {next_rule}"
            )?;
        }
        writeln!(input, "prepare\ncommit")?;
        input.rewind()?;
        Ok(input)
    })()
    .map_err(|error| GitError::Command(format!("prepare rule ref transaction input: {error}")))?;
    let mut call = command();
    call.args(["update-ref", "--stdin"]);
    let result = bounded_process_output_with_input_file(
        call,
        input,
        REF_REPORT_LIMIT,
        REF_TRANSACTION_BUDGET,
    );
    if let Ok(output) = result
        && output.success
        && output.stderr.is_empty()
        && matches!(
            output.stdout.as_slice(),
            b"start: ok\nprepare: ok\ncommit: ok\n" | b"start: ok\r\nprepare: ok\r\ncommit: ok\r\n"
        )
    {
        Ok(GovernanceRefUpdate::Acknowledged)
    } else {
        Ok(GovernanceRefUpdate::Unconfirmed)
    }
}

mod tests;
