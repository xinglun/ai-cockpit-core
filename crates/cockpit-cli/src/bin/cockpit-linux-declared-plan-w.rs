use anyhow::{Context, Result, ensure};
use cockpit_verification::{
    OwnerInterruptionGuard, VerificationCommand, VerificationExecutionRecord,
    VerificationReusePolicy, VerificationSupervisorLaunch,
    execute_bounded_with_process_observer_and_start_gate_supervised, task_output_capture_paths,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

#[path = "cockpit-linux-declared-plan-w/frames.rs"]
mod frames;

const NATIVE: &str = "x86_64-unknown-linux-gnu";
const SOURCE: &str = "58359867caa7825ea08060e39f9cc3fdd5fd3c10";
const TREE: &str = "d44103ef1ec471da1c4c2bdff05adbb2288b3a55";
const CAPTURE: u64 = 8 * 1024 * 1024;
const COMPILE: &[&str] = &[
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-cli",
    "--target",
    NATIVE,
    "--test",
    "native_local_gate_dispatch",
    "--no-run",
    "--message-format=json",
];

fn regular(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && path.canonicalize()? == path && fs::symlink_metadata(path)?.is_file()
    );
    Ok(())
}

fn directory(path: &Path) -> Result<()> {
    ensure!(
        path.is_absolute() && path.canonicalize()? == path && fs::symlink_metadata(path)?.is_dir()
    );
    Ok(())
}

struct ProgramPair {
    test: PathBuf,
    cli: PathBuf,
}

fn artifacts(rows: &[u8], root: &Path, output: &Path) -> Result<ProgramPair> {
    let package = root.join("crates/cockpit-cli");
    let uri = format!("path+file://{}", package.to_str().context("package path")?);
    let allowed = [format!("{uri}#2.0.0"), format!("{uri}#cockpit-cli@2.0.0")];
    let mut test = None;
    let mut cli = None;
    let mut finished = false;
    for line in std::str::from_utf8(rows)?.lines() {
        ensure!(!finished && !line.is_empty());
        let event: Value = serde_json::from_str(line)?;
        match event["reason"].as_str() {
            Some("build-finished") => {
                ensure!(event["success"] == true);
                finished = true;
            }
            Some("compiler-artifact") => {
                let (slot, test_profile, kind, source) = match event["target"]["name"].as_str() {
                    Some("native_local_gate_dispatch") => (
                        &mut test,
                        true,
                        "test",
                        "tests/native_local_gate_dispatch.rs",
                    ),
                    Some("ai-cockpit") if event["profile"]["test"] == false => {
                        (&mut cli, false, "bin", "src/main.rs")
                    }
                    _ => continue,
                };
                ensure!(
                    slot.is_none()
                        && event["profile"]["test"] == test_profile
                        && event["fresh"] == false
                        && event["target"]["kind"] == json!([kind])
                        && event["target"]["src_path"].as_str().map(Path::new)
                            == Some(&package.join(source))
                        && event["package_id"]
                            .as_str()
                            .is_some_and(|id| allowed.iter().any(|pin| pin == id))
                );
                *slot = Some(PathBuf::from(
                    event["executable"].as_str().context("executable")?,
                ));
            }
            Some("compiler-message") => ensure!(event["message"]["level"] != "warning"),
            Some("build-script-executed") => (),
            _ => anyhow::bail!("unknown Cargo event"),
        }
    }
    ensure!(finished);
    let test = test.context("missing test")?;
    let cli = cli.context("missing client")?;
    let suffix = test
        .file_name()
        .and_then(|leaf| leaf.to_str())
        .and_then(|leaf| leaf.strip_prefix("native_local_gate_dispatch-"))
        .context("test name")?;
    ensure!(
        suffix.len() == 16
            && suffix
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    );
    let debug = output.join(NATIVE).join("debug");
    ensure!(
        test.parent()
            == Some(
                debug
                    .join("build/cockpit-cli")
                    .join(suffix)
                    .join("out")
                    .as_path()
            )
            && cli == debug.join("ai-cockpit")
    );
    Ok(ProgramPair { test, cli })
}

fn elf_digest(path: &Path) -> Result<String> {
    regular(path)?;
    let mut file = File::open(path)?;
    let mut header = [0; 20];
    file.read_exact(&mut header)?;
    ensure!(
        header[..7] == *b"\x7fELF\x02\x01\x01"
            && matches!(u16::from_le_bytes([header[16], header[17]]), 2 | 3)
            && u16::from_le_bytes([header[18], header[19]]) == 62
    );
    let mut digest = Sha256::new();
    digest.update(header);
    io::copy(&mut file, &mut digest)?;
    Ok(format!("{:x}", digest.finalize()))
}

fn complete(record: &VerificationExecutionRecord, id: &str, command: &str) -> bool {
    record.node_id == id
        && record.command_digest == command
        && record.spawned
        && !record.timed_out
        && !record.unmanaged_descendants_unproved
        && record.cleanup_uncertainty.is_none()
        && (record.exit_code.is_some() ^ record.termination_signal.is_some())
        && record.task_output_capture.as_ref().is_some_and(|capture| {
            capture.complete
                && capture.max_bytes <= CAPTURE
                && capture.stdout.complete
                && capture.stdout.failure.is_none()
                && capture.stderr.complete
                && capture.stderr.failure.is_none()
                && capture
                    .stdout
                    .bytes_written
                    .checked_add(capture.stderr.bytes_written)
                    .is_some_and(|size| size <= CAPTURE)
        })
}

struct PhaseOwner<'a> {
    environment: &'a [(OsString, OsString)],
    scratch: &'a Path,
    deadline: Instant,
    stage: &'a mut &'static str,
}

fn launch(
    id: &str,
    program: &Path,
    args: Vec<String>,
    cwd: &Path,
    phase: &mut PhaseOwner<'_>,
) -> Result<(VerificationExecutionRecord, PathBuf)> {
    let timeout = if id == "declared_compile" {
        "compile_timeout"
    } else if matches!(id, "declared_roster" | "archive_exact_roster") {
        "roster_timeout"
    } else {
        "direct_timeout"
    };
    let Some(remaining) = phase
        .deadline
        .checked_duration_since(Instant::now())
        .filter(|v| v.as_secs() > 0)
    else {
        *phase.stage = timeout;
        anyhow::bail!("deadline");
    };
    let capture = phase.scratch.join(id);
    fs::create_dir(&capture)?;
    let command = VerificationCommand::new(
        id,
        program.to_str().context("program path")?,
        args,
        VerificationReusePolicy::NeverReuse,
    )
    .with_current_dir(cwd)
    .with_cleared_environment()
    .with_environment(phase.environment.to_vec())
    .with_timeout_seconds(remaining.as_secs());
    let digest = command.command_digest();
    let supervisor_path = env::current_exe()?.with_file_name("ai-cockpit");
    regular(&supervisor_path)?;
    let supervisor = VerificationSupervisorLaunch::new(
        supervisor_path,
        vec!["__verification-supervisor".into()],
    )
    .with_owner_deadline(phase.deadline)
    .with_task_output_capture(capture.clone(), CAPTURE);
    let receipt = execute_bounded_with_process_observer_and_start_gate_supervised(
        vec![command],
        1,
        |_, _, _| Ok(()),
        Arc::new(|_, spawn| spawn()),
        supervisor,
    )?;
    let [record] = receipt.execution_records.as_slice() else {
        anyhow::bail!("terminal cardinality")
    };
    if record.timed_out && record.node_id == id && record.command_digest == digest {
        *phase.stage = timeout;
    }
    ensure!(record.node_id == id && record.command_digest == digest);
    ensure!(complete(record, id, &digest));
    Ok((record.clone(), capture))
}

fn captured_stream(
    record: &VerificationExecutionRecord,
    capture: &Path,
    stderr: bool,
) -> Result<Vec<u8>> {
    let (stdout_path, stderr_path) = task_output_capture_paths(capture, &record.node_id);
    let record_capture = record.task_output_capture.as_ref().context("capture")?;
    let (path, capture) = if stderr {
        (stderr_path, &record_capture.stderr)
    } else {
        (stdout_path, &record_capture.stdout)
    };
    regular(&path)?;
    ensure!(fs::metadata(&path)?.len() == capture.bytes_written);
    let mut bytes = Vec::new();
    File::open(path)?
        .take(CAPTURE + 1)
        .read_to_end(&mut bytes)?;
    let digest = format!("{:x}", Sha256::digest(&bytes));
    ensure!(
        bytes.len() as u64 == capture.bytes_written
            && capture
                .sha256
                .strip_prefix("sha256:")
                .unwrap_or(&capture.sha256)
                == digest
            && (stderr || record.node_id != "declared_compile" || bytes.ends_with(b"\n"))
    );
    Ok(bytes)
}

fn run(stage: &mut &'static str) -> Result<i32> {
    ensure!(cfg!(all(
        target_os = "linux",
        target_arch = "x86_64",
        target_env = "gnu"
    )));
    let args = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    let [source, cargo, git, cargo_home, scratch_root] = args.as_slice() else {
        anyhow::bail!("argument shape")
    };
    for path in [source, cargo_home, scratch_root] {
        directory(path)?;
    }
    ensure!(cargo.file_name().is_some_and(|name| name == "cargo"));
    regular(cargo)?;
    regular(git)?;
    ensure!(git.file_name().is_some_and(|name| name == "git") && !git.starts_with(source));
    let guard = OwnerInterruptionGuard::install()?;
    let rustc = cargo.with_file_name("rustc");
    regular(&rustc)?;
    ensure!(
        !cargo.starts_with(source)
            && !cargo_home.starts_with(source)
            && !scratch_root.starts_with(source)
            && !source.starts_with(scratch_root)
    );
    let scratch = tempfile::tempdir_in(scratch_root)?;
    let home = scratch.path().join("home");
    let temp = scratch.path().join("tmp");
    let target = scratch.path().join("target");
    for path in [&home, &temp, &target] {
        fs::create_dir(path)?;
    }
    let path = env::join_paths([
        cargo.parent().context("cargo parent")?,
        git.parent().context("git parent")?,
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])?;
    let environment = vec![
        ("PATH".into(), path),
        ("HOME".into(), home.clone().into_os_string()),
        ("TMPDIR".into(), temp.clone().into_os_string()),
        ("TMP".into(), temp.clone().into_os_string()),
        ("TEMP".into(), temp.into_os_string()),
        ("CARGO_HOME".into(), cargo_home.clone().into_os_string()),
        ("CARGO_NET_OFFLINE".into(), "true".into()),
        ("CARGO_TARGET_DIR".into(), target.clone().into_os_string()),
        ("RUSTFLAGS".into(), "-D warnings".into()),
        ("RUSTC".into(), rustc.into_os_string()),
    ];
    let mut phases = PhaseOwner {
        environment: &environment,
        scratch: scratch.path(),
        deadline: Instant::now() + Duration::from_secs(900),
        stage,
    };
    *phases.stage = "compile";
    let (build, output) = launch(
        "declared_compile",
        cargo,
        COMPILE.iter().map(|arg| (*arg).into()).collect(),
        source,
        &mut phases,
    )?;
    ensure!(guard.signal().is_none() && build.exit_code == Some(0) && build.passed);
    *phases.stage = "artifact";
    let programs = artifacts(&captured_stream(&build, &output, false)?, source, &target)?;
    let test_digest = elf_digest(&programs.test)?;
    let cli_digest = elf_digest(&programs.cli)?;
    let bound = || -> bool {
        elf_digest(&programs.test).is_ok_and(|sha| sha == test_digest)
            && elf_digest(&programs.cli).is_ok_and(|sha| sha == cli_digest)
            && !home.join(".rustup").exists()
            && guard.signal().is_none()
    };
    ensure!(bound());
    let package = source.join("crates/cockpit-cli");
    *phases.stage = "case_roster";
    let (roster, evidence) = launch(
        "declared_roster",
        &programs.test,
        ["--list", "--format", "terse"].map(str::to_owned).to_vec(),
        &package,
        &mut phases,
    )?;
    ensure!(roster.exit_code == Some(0) && roster.passed && bound());
    ensure!(captured_stream(&roster, &evidence, true)?.is_empty());
    let filtered =
        frames::authenticated_filtered_count(&captured_stream(&roster, &evidence, false)?)
            .context("invalid full case roster")?;
    let (exact, evidence) = launch(
        "archive_exact_roster",
        &programs.test,
        ["--list", "--format", "terse", "--exact", frames::CASE]
            .map(str::to_owned)
            .to_vec(),
        &package,
        &mut phases,
    )?;
    ensure!(
        exact.exit_code == Some(0)
            && exact.passed
            && bound()
            && frames::exact_roster(&captured_stream(&exact, &evidence, false)?)
            && captured_stream(&exact, &evidence, true)?.is_empty()
    );
    *phases.stage = "case_terminal";
    let (terminal, evidence) = launch(
        "declared_case",
        &programs.test,
        ["--test-threads=1", "--exact", frames::CASE]
            .map(str::to_owned)
            .to_vec(),
        &package,
        &mut phases,
    )?;
    ensure!(bound() && terminal.termination_signal.is_none());
    let stdout = captured_stream(&terminal, &evidence, false)?;
    let stderr = captured_stream(&terminal, &evidence, true)?;
    let (status, line) = if terminal.exit_code == Some(0)
        && terminal.passed
        && frames::pass_frame(&stdout, filtered)
    {
        ("exact_case_passed", None)
    } else if terminal.exit_code == Some(101) && !terminal.passed {
        match frames::assertion_line(&stdout, &stderr, source, filtered) {
            Some(line) => ("source_assertion_unclassified", Some(line)),
            None => ("exact_case_red_source_unbound", None),
        }
    } else {
        anyhow::bail!("unsupported case terminal");
    };
    ensure!(bound());
    let family: Option<&str> = None;
    let child_exit: Option<i32> = None;
    let plan_phase = "unknown";
    let archive_observation = if terminal.exit_code == Some(101) {
        frames::archive_observation(&stdout, &stderr, source, filtered)
    } else {
        None
    };
    let hosted_status_mismatch = if line == Some(3038)
        && archive_observation == Some(("hosted_child", "active-only", "pull_request", "main"))
    {
        frames::hosted_status_mismatch(&stdout, &stderr, source, filtered)
            .filter(|(_, expected)| *expected == 0)
    } else {
        None
    };
    let hosted_report_fact = frames::hosted_report_fact(&stdout, &stderr, source, filtered);
    scratch.close()?;
    println!(
        "{}",
        json!({"class":"isolated_linux_archive_timing","source":SOURCE,"tree":TREE,
            "target":NATIVE,"testElfSha256":test_digest,"cliElfSha256":cli_digest,
            "case":frames::CASE,"formalGateEvidence":false,"exitCode":terminal.exit_code,"status":status,"line":line,"family":family,"childExitCode":child_exit,"planPhase":plan_phase,"archiveObservation":archive_observation,"hostedStatusMismatch":hosted_status_mismatch,"hostedReportFact":hosted_report_fact})
    );
    Ok(if terminal.exit_code == Some(0) { 0 } else { 1 })
}

fn main() {
    let mut stage = "prepare";
    match run(&mut stage) {
        Ok(code) => std::process::exit(code),
        Err(_) => {
            eprintln!("Linux declared-plan withheld: stage={stage}, no admissible terminal");
            std::process::exit(2);
        }
    }
}
