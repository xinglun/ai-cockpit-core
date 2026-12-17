use cockpit_core::Digest;
use cockpit_verification::{
    VerificationCommand, VerificationExecutionRecord, VerificationReusePolicy,
    cargo_suite_evidence, execute_bounded,
    verification_case_catalog::{VERIFICATION_CASES, VerificationCase, VerificationPlatform},
};
use serde::Serialize;
use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[path = "../verification_dispatch_rule.rs"]
mod verification_dispatch_rule;
use verification_dispatch_rule::verification_dispatch_admissible;

type Result<T> = std::result::Result<T, &'static str>;
const CONTROLLER_WORKFLOW: &str = ".github/workflows/verification-ci.yml";
const FAMILY: &str = "verification_ci_diagnostic";
const RESULT_FILE: &str = "verification-ci-diagnostic.json";
const JOB_TIME_SECONDS: u64 = 875;

struct Request {
    repository: String,
    reference: String,
    workflow_reference: String,
    event: String,
    actor: String,
    triggering_actor: String,
    owner: String,
    workflow_sha: String,
    candidate_sha: String,
    platform: String,
    case: String,
}

impl Request {
    fn from_environment() -> Result<Self> {
        Ok(Self {
            repository: value("GITHUB_REPOSITORY")?,
            reference: value("GITHUB_REF")?,
            workflow_reference: value("GITHUB_WORKFLOW_REF")?,
            event: value("GITHUB_EVENT_NAME")?,
            actor: value("GITHUB_ACTOR")?,
            triggering_actor: value("GITHUB_TRIGGERING_ACTOR")?,
            owner: value("GITHUB_REPOSITORY_OWNER")?,
            workflow_sha: value("EXPECTED_WORKFLOW_SHA")?,
            candidate_sha: value("REQUEST_SOURCE_SHA")?,
            platform: value("REQUEST_PLATFORM")?,
            case: value("REQUEST_CASE")?,
        })
    }

    fn admit(&self, native: &str) -> Result<VerificationCase> {
        let (owner, repo) = self
            .repository
            .split_once('/')
            .ok_or("invalid_repository")?;
        let known_repo_name = |part: &str| {
            !part.is_empty()
                && !matches!(part, "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        };
        let trusted_main = known_repo_name(owner)
            && known_repo_name(repo)
            && self.event == "workflow_dispatch"
            && self.reference == "refs/heads/main"
            && self.workflow_reference
                == format!("{}/{CONTROLLER_WORKFLOW}@refs/heads/main", self.repository);
        let current_owner =
            owner == self.owner && self.actor == owner && self.triggering_actor == owner;
        let native_case = VERIFICATION_CASES.iter().copied().find(|case| {
            case.id == self.case
                && case.platform.id() == native
                && case.platform.id() == self.platform
        });
        if !verification_dispatch_admissible!(
            trusted_main,
            current_owner,
            full_sha(&self.workflow_sha) && full_sha(&self.candidate_sha),
            native_case.is_some()
        ) {
            return Err("dispatch_not_admitted");
        }
        native_case.ok_or("case_not_registered_for_host")
    }
}

fn full_sha(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        && value.bytes().any(|b| b != b'0')
}

fn value(key: &str) -> Result<String> {
    env::var(key).map_err(|_| "missing_hosted_execution_context")
}

fn root(key: &str) -> Result<PathBuf> {
    let requested = PathBuf::from(env::var_os(key).ok_or("missing_checkout_root")?);
    let path = requested
        .canonicalize()
        .map_err(|_| "checkout_root_unavailable")?;
    if !requested.is_absolute() || !path.is_dir() {
        return Err("invalid_checkout_root");
    }
    Ok(path)
}

fn executable(name: &str) -> Result<PathBuf> {
    let relative = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.into()
    };
    let path = env::var_os("PATH").ok_or("trusted_tool_path_unavailable")?;
    env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&relative))
        .find(|p| p.is_file())
        .ok_or("trusted_tool_unavailable")
}

fn environment() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    const ACCEPTED: &[&str] = &[
        "PATH",
        "HOME",
        "USERPROFILE",
        "SystemRoot",
        "SystemDrive",
        "WINDIR",
        "PATHEXT",
        "PROGRAMFILES",
        "PROGRAMFILES(X86)",
        "PROGRAMDATA",
        "LOCALAPPDATA",
        "APPDATA",
        "COMSPEC",
        "CARGO_HOME",
        "RUSTUP_HOME",
    ];
    let mut result = ACCEPTED
        .iter()
        .filter_map(|key| env::var_os(key).map(|v| ((*key).into(), v)))
        .collect::<Vec<_>>();
    let null = if cfg!(windows) { "NUL" } else { "/dev/null" };
    result.extend([
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ("GIT_CONFIG_GLOBAL".into(), null.into()),
        ("GIT_ALLOW_PROTOCOL".into(), "file".into()),
        ("GIT_TERMINAL_PROMPT".into(), "0".into()),
        ("CARGO_NET_OFFLINE".into(), "true".into()),
        ("RUSTUP_TOOLCHAIN".into(), "1.100.1".into()),
        ("RUSTFLAGS".into(), "-D warnings".into()),
        ("CARGO_INCREMENTAL".into(), "0".into()),
        ("CARGO_PROFILE_DEV_DEBUG".into(), "0".into()),
        ("CARGO_PROFILE_TEST_DEBUG".into(), "0".into()),
    ]);
    result
}

fn owned(
    id: &str,
    cwd: &Path,
    program: &Path,
    argv: Vec<String>,
    environment: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    seconds: u64,
) -> Result<VerificationExecutionRecord> {
    let command = VerificationCommand::new(
        id,
        program.to_str().ok_or("tool_path_not_unicode")?,
        argv,
        VerificationReusePolicy::NeverReuse,
    )
    .with_current_dir(cwd)
    .with_cleared_environment()
    .with_environment(environment)
    .with_timeout_seconds(seconds);
    let expected = command.command_digest();
    let receipt = execute_bounded(vec![command], 1).map_err(|_| "owned_execution_failed")?;
    let [record]: [VerificationExecutionRecord; 1] = receipt
        .execution_records
        .try_into()
        .map_err(|_| "not_one_owned_execution")?;
    if record.node_id != id || record.command_digest != expected {
        return Err("execution_receipt_mismatch");
    }
    Ok(record)
}

fn success(r: &VerificationExecutionRecord) -> bool {
    r.spawned
        && r.passed
        && r.exit_code == Some(0)
        && r.termination_signal.is_none()
        && !r.timed_out
        && !r.stdout_truncated
        && !r.stderr_truncated
        && r.cleanup_uncertainty.is_none()
}

fn git(cwd: &Path, argv: &[&str]) -> Result<String> {
    let record = owned(
        "verification_git_read",
        cwd,
        &executable("git")?,
        std::iter::once("--no-optional-locks")
            .chain(argv.iter().copied())
            .map(str::to_owned)
            .collect(),
        environment(),
        10,
    )?;
    if !success(&record) {
        return Err("git_read_not_proven");
    }
    decode(&record.stdout_hex)
}

fn decode(value: &str) -> Result<String> {
    fn digit(b: u8) -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            _ => None,
        }
    }
    let (pairs, remainder) = value.as_bytes().as_chunks::<2>();
    if !remainder.is_empty() {
        return Err("malformed_capture");
    }
    let bytes = pairs
        .iter()
        .map(|p| Some(digit(p[0])? << 4 | digit(p[1])?))
        .collect::<Option<Vec<_>>>()
        .ok_or("malformed_capture")?;
    String::from_utf8(bytes).map_err(|_| "non_utf8_capture")
}

fn verify_exact_checkout(root: &Path, expected: &str) -> Result<()> {
    let reported = PathBuf::from(git(root, &["rev-parse", "--show-toplevel"])?.trim());
    if reported.canonicalize().ok().as_deref() != Some(root)
        || git(root, &["rev-parse", "--verify", "HEAD^{commit}"])?.trim() != expected
        || !git(root, &["status", "--porcelain=v1", "--untracked-files=all"])?.is_empty()
    {
        return Err("checkout_source_not_exact_and_clean");
    }
    Ok(())
}

fn verify_candidate(root: &Path, request: &Request) -> Result<String> {
    verify_exact_checkout(root, &request.candidate_sha)?;
    let expected = format!("https://github.com/{}", request.repository);
    let origin = git(root, &["remote", "get-url", "origin"])?;
    if origin.trim().strip_suffix(".git").unwrap_or(origin.trim()) != expected {
        return Err("candidate_origin_not_same_repository");
    }
    let refs = git(
        root,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "--contains",
            &request.candidate_sha,
            "refs/remotes/origin/",
        ],
    )?;
    refs.lines()
        .find(|reference| {
            reference.starts_with("refs/remotes/origin/")
                && *reference != "refs/remotes/origin/HEAD"
        })
        .map(str::to_owned)
        .ok_or("candidate_not_in_same_repository_branch_history")
}

fn require_same_cargo_config(controller: &Path, candidate: &Path) -> Result<()> {
    let controllers = controller.join(".cargo/config.toml");
    let tested = candidate.join(".cargo/config.toml");
    if [controllers.as_path(), tested.as_path()]
        .into_iter()
        .any(|p| !fs::symlink_metadata(p).is_ok_and(|meta| meta.is_file()))
        || fs::symlink_metadata(candidate.join(".cargo/config")).is_ok()
        || fs::read(controllers).map_err(|_| "controller_cargo_config_unavailable")?
            != fs::read(tested).map_err(|_| "candidate_cargo_config_unavailable")?
    {
        return Err("candidate_execution_config_not_trusted");
    }
    Ok(())
}

fn test_executable(
    stderr: &str,
    target: &Path,
    cwd: &Path,
    case: VerificationCase,
) -> Result<String> {
    let mut launch = stderr
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("Running "));
    let launched = launch.next().ok_or("target_execution_missing")?;
    if launch.next().is_some() {
        return Err("unexpected_test_target_execution");
    }
    let (label, executable) = launched
        .rsplit_once(" (")
        .ok_or("malformed_test_target_execution")?;
    if label.replace('\\', "/") != case.suite_label() {
        return Err("foreign_test_target_execution");
    }
    let executable = PathBuf::from(
        executable
            .strip_suffix(')')
            .ok_or("malformed_test_executable")?,
    );
    let executable = if executable.is_absolute() {
        executable
    } else {
        cwd.join(executable)
    };
    if !fs::symlink_metadata(&executable)
        .is_ok_and(|meta| meta.is_file() && meta.len() <= 256 * 1024 * 1024)
    {
        return Err("test_executable_not_owned");
    }
    let exe = executable
        .canonicalize()
        .map_err(|_| "test_executable_unavailable")?;
    if !exe.starts_with(target) {
        return Err("test_executable_not_owned");
    }
    let bytes = fs::read(exe).map_err(|_| "test_executable_unavailable")?;
    Ok(Digest::sha256_bytes(&bytes).to_string())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Report<'a> {
    schema_version: u8,
    kind: &'static str,
    complete: bool,
    outcome: &'static str,
    workflow_sha: &'a str,
    source_sha: &'a str,
    candidate_branch: &'a str,
    run_id: &'a str,
    run_attempt: &'a str,
    platform: &'a str,
    architecture: &'static str,
    selected_case: &'static str,
    exact_test: &'static str,
    exit_code: Option<i32>,
    observed_named_passes: usize,
    filtered_out: Option<usize>,
    runtime_test_executable_sha256: Option<String>,
    command_digest: Option<String>,
    unmanaged_descendants_unproved: bool,
}

fn run() -> Result<bool> {
    let args = env::args().skip(1).collect::<Vec<_>>();
    let [mode] = args.as_slice() else {
        return Err("invalid_invocation");
    };
    if !matches!(mode.as_str(), "admit" | "execute") {
        return Err("invalid_invocation");
    }
    let request = Request::from_environment()?;
    let native =
        VerificationPlatform::parse(env::consts::OS).ok_or("native_platform_unsupported")?;
    let case = request.admit(native.id())?;
    if matches!(
        native,
        VerificationPlatform::Linux | VerificationPlatform::Windows
    ) && env::consts::ARCH != "x86_64"
    {
        return Err("native_architecture_unsupported");
    }
    let controller = root("CONTROLLER_ROOT")?;
    verify_exact_checkout(&controller, &request.workflow_sha)?;
    if mode == "admit" {
        return Ok(true);
    }
    let candidate = root("CANDIDATE_ROOT")?;
    if candidate.starts_with(&controller) || controller.starts_with(&candidate) {
        return Err("candidate_controller_not_isolated");
    }
    let witness = verify_candidate(&candidate, &request)?;
    require_same_cargo_config(&controller, &candidate)?;
    let temp_root = root("RUNNER_TEMP")?;
    if temp_root.starts_with(&candidate) || temp_root.starts_with(&controller) {
        return Err("execution_output_not_isolated");
    }
    let run_id = value("GITHUB_RUN_ID")?;
    let run_attempt = value("GITHUB_RUN_ATTEMPT")?;
    if [&run_id, &run_attempt]
        .into_iter()
        .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
    {
        return Err("invalid_run_identity");
    }
    let target = tempfile::tempdir_in(&temp_root).map_err(|_| "cannot_create_isolated_target")?;
    let target_root = target
        .path()
        .canonicalize()
        .map_err(|_| "target_root_unavailable")?;
    let mut environment = environment();
    environment.push((
        "CARGO_TARGET_DIR".into(),
        target_root.as_os_str().to_owned(),
    ));
    for variable in ["TMP", "TEMP", "TMPDIR"] {
        environment.push((variable.into(), target_root.as_os_str().to_owned()));
    }
    let owned = owned(
        "verification_case",
        &candidate,
        &executable("cargo")?,
        case.cargo_arguments(),
        environment,
        JOB_TIME_SECONDS,
    );
    let mut report = Report {
        schema_version: 1,
        kind: FAMILY,
        complete: false,
        outcome: "execution_unconfirmed",
        workflow_sha: &request.workflow_sha,
        source_sha: &request.candidate_sha,
        candidate_branch: &witness,
        run_id: &run_id,
        run_attempt: &run_attempt,
        platform: native.id(),
        architecture: env::consts::ARCH,
        selected_case: case.id,
        exact_test: case.exact,
        exit_code: None,
        observed_named_passes: 0,
        filtered_out: None,
        runtime_test_executable_sha256: None,
        command_digest: None,
        unmanaged_descendants_unproved: false,
    };
    if let Ok(record) = owned {
        report.exit_code = record.exit_code;
        report.command_digest = Some(record.command_digest.clone());
        report.unmanaged_descendants_unproved = record.unmanaged_descendants_unproved;
        report.outcome = if record.timed_out {
            "deadline"
        } else if !success(&record) {
            "failed_or_incomplete"
        } else if let Ok((filtered, artifact)) = decode(&record.stdout_hex).and_then(|stdout| {
            let filtered = cargo_suite_evidence::single_exact_success(&stdout, case.exact)
                .ok_or("exact_named_evidence_missing")?;
            let artifact =
                test_executable(&decode(&record.stderr_hex)?, &target_root, &candidate, case)?;
            Ok((filtered, artifact))
        }) {
            report.observed_named_passes = 1;
            report.filtered_out = Some(filtered);
            report.runtime_test_executable_sha256 = Some(artifact);
            "passed_diagnostic_only"
        } else {
            "exact_named_evidence_missing"
        };
    }
    if verify_candidate(&candidate, &request).ok().as_deref() != Some(witness.as_str()) {
        report.outcome = "candidate_changed_during_execution";
        report.observed_named_passes = 0;
        report.filtered_out = None;
        report.runtime_test_executable_sha256 = None;
    }
    let body = serde_json::to_vec(&report).map_err(|_| "diagnostic_serialization_failed")?;
    if body.len() > 4096 {
        return Err("diagnostic_size_limit");
    }
    fs::File::create_new(temp_root.join(RESULT_FILE))
        .and_then(|mut output| output.write_all(&body))
        .map_err(|_| "diagnostic_could_not_be_created")?;
    let step_output = env::var_os("GITHUB_OUTPUT").ok_or("step_output_not_available")?;
    fs::OpenOptions::new()
        .append(true)
        .open(step_output)
        .and_then(|mut output| output.write_all(b"diagnostic_available=true\n"))
        .map_err(|_| "diagnostic_availability_not_recorded")?;
    println!(
        "verification CI: {} (not ordinary CI or Release)",
        report.outcome
    );
    Ok(report.outcome == "passed_diagnostic_only")
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(reason) => {
            eprintln!("verification CI refused: {reason}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn captured_hex_rejects_odd_or_non_hex_and_preserves_utf8() {
        assert_eq!(decode(""), Ok(String::new()));
        assert_eq!(decode("6162"), Ok("ab".into()));
        assert_eq!(decode("e697a5"), Ok("日".into()));
        for invalid in ["a", "616", "g0", "FF"] {
            assert_eq!(decode(invalid), Err("malformed_capture"), "{invalid}");
        }
        assert_eq!(decode("ff"), Err("non_utf8_capture"));
    }
}
