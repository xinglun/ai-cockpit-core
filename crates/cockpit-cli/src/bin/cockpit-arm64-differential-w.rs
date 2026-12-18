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

#[path = "cockpit-arm64-differential-w/frames.rs"]
mod frames;

const NATIVE: &str = "aarch64-unknown-linux-gnu";
const SOURCE: &str = "cd5671518a24df6386a288797ac3d4f91da77b36";
const TREE: &str = "54b90e2a5a27a445f9fca454b314734bd51cf0d9";
const CAPTURE: u64 = 8 * 1024 * 1024;
const COMPILE: &[&str] = &[
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-cli",
    "--target",
    NATIVE,
    "--bin",
    "ai-cockpit",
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

fn profile_artifact(rows: &[u8], root: &Path) -> Result<PathBuf> {
    let package_dir = root.join("crates/cockpit-cli");
    let package_uri = format!("path+file://{}", package_dir.to_str().context("non-UTF8")?);
    let allowed_ids = [
        format!("{package_uri}#2.0.0"),
        format!("{package_uri}#cockpit-cli@2.0.0"),
    ];
    let source = package_dir.join("src/main.rs");
    let mut found = None;
    let mut finished = false;
    for line in std::str::from_utf8(rows)?.lines() {
        ensure!(!finished && !line.is_empty());
        let event: Value = serde_json::from_str(line)?;
        match event["reason"].as_str() {
            Some("build-finished") => {
                ensure!(event["success"] == true);
                finished = true;
            }
            Some("compiler-artifact")
                if event["target"]["name"] == "ai-cockpit" && event["profile"]["test"] == true =>
            {
                ensure!(
                    event["target"]["kind"] == json!(["bin"])
                        && event["target"]["src_path"].as_str().map(Path::new) == Some(&source)
                        && event["package_id"]
                            .as_str()
                            .is_some_and(|id| allowed_ids.iter().any(|allowed| allowed == id))
                        && event["fresh"] == false
                        && found.is_none()
                );
                found = Some(PathBuf::from(
                    event["executable"].as_str().context("missing executable")?,
                ));
            }
            Some("compiler-message") => {
                ensure!(event["message"]["level"] != "warning");
            }
            Some("compiler-artifact" | "build-script-executed") => (),
            _ => anyhow::bail!("unknown Cargo event"),
        }
    }
    ensure!(finished);
    found.context("missing exact test artifact")
}

fn arm_elf(header: &[u8; 20]) -> bool {
    header[..7] == *b"\x7fELF\x02\x01\x01"
        && matches!(u16::from_le_bytes([header[16], header[17]]), 2 | 3)
        && u16::from_le_bytes([header[18], header[19]]) == 183
}

fn artifact_layout(path: &Path, target: &Path) -> Result<()> {
    let leaf = path
        .file_name()
        .and_then(|name| name.to_str())
        .context("artifact name")?;
    let suffix = leaf
        .strip_prefix("ai_cockpit-")
        .context("artifact target")?;
    ensure!(
        suffix.len() == 16
            && suffix
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    );
    let parent = target
        .join(NATIVE)
        .join("debug/build/cockpit-cli")
        .join(suffix)
        .join("out");
    ensure!(path.parent() == Some(parent.as_path()));
    Ok(())
}

fn artifact_digest(path: &Path, target: &Path) -> Result<String> {
    artifact_layout(path, target)?;
    regular(path)?;
    let mut file = File::open(path)?;
    let mut header = [0; 20];
    file.read_exact(&mut header)?;
    ensure!(arm_elf(&header));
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
    let timeout = if id == "arm_compile" {
        "compile_timeout"
    } else if id == "arm_roster" {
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
    if id != "arm_roster" {
        ensure!(complete(record, id, &digest));
    }
    Ok((record.clone(), capture))
}

fn captured_stdout(record: &VerificationExecutionRecord, capture: &Path) -> Result<Vec<u8>> {
    let (path, _) = task_output_capture_paths(capture, &record.node_id);
    let capture = &record
        .task_output_capture
        .as_ref()
        .context("capture")?
        .stdout;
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
            && (record.node_id == "arm_roster" || bytes.ends_with(b"\n"))
    );
    Ok(bytes)
}

struct ExactContext<'a> {
    executable: &'a Path,
    target: &'a Path,
    hash: &'a str,
    package: &'a Path,
    environment: &'a [(OsString, OsString)],
    scratch: &'a Path,
    deadline: Instant,
}

impl ExactContext<'_> {
    fn bound(&self) -> bool {
        artifact_digest(self.executable, self.target).is_ok_and(|hash| hash == self.hash)
    }

    fn probe(&self, step: usize, cases: &[&str]) -> frames::Terminal {
        use frames::Terminal;
        if !self.bound() {
            return Terminal::Hold("artifact_changed");
        }
        if OwnerInterruptionGuard::received_signal().is_some() {
            return Terminal::Hold("scope_unconfirmed");
        }
        match self.probe_owned(step, cases) {
            Ok(terminal) => terminal,
            Err(_) => Terminal::Hold("scope_unconfirmed"),
        }
    }

    fn probe_owned(&self, step: usize, cases: &[&str]) -> Result<frames::Terminal> {
        use frames::Terminal;
        ensure!(frames::selector_budget(cases));
        let scope = self.scratch.join(format!("exact-{step:02}"));
        fs::create_dir(&scope)?;
        let home = scope.join("home");
        let temp = scope.join("tmp");
        let nested_target = scope.join("nested-target");
        for path in [&home, &temp, &nested_target] {
            fs::create_dir(path)?;
        }
        let environment = self
            .environment
            .iter()
            .map(|(key, value)| {
                let scoped = match key.to_str() {
                    Some("HOME") => home.as_os_str().to_owned(),
                    Some("TMPDIR" | "TMP" | "TEMP") => temp.as_os_str().to_owned(),
                    Some("CARGO_TARGET_DIR") => nested_target.as_os_str().to_owned(),
                    _ => value.clone(),
                };
                (key.clone(), scoped)
            })
            .collect::<Vec<_>>();
        let mut stage = "selection";
        let mut owner = PhaseOwner {
            environment: &environment,
            scratch: &scope,
            deadline: self.deadline.min(Instant::now() + Duration::from_secs(15)),
            stage: &mut stage,
        };
        let list_args = ["--exact", "--list", "--format", "terse"]
            .into_iter()
            .chain(cases.iter().copied())
            .map(str::to_owned)
            .collect();
        let listing = launch(
            "exact_list",
            self.executable,
            list_args,
            self.package,
            &mut owner,
        );
        let (listed, list_capture) = match listing {
            Ok(terminal) => terminal,
            Err(_) if stage == "direct_timeout" => return Ok(Terminal::Hold("deadline")),
            Err(_) => return Ok(Terminal::Hold("selection_unconfirmed")),
        };
        let listing_bytes = captured_stdout(&listed, &list_capture).ok();
        if listed.exit_code != Some(0)
            || !listed.passed
            || !listing_bytes
                .as_deref()
                .and_then(|bytes| frames::roster(bytes).ok())
                .is_some_and(|observed| observed == cases)
        {
            return Ok(Terminal::Hold("selection_mismatch"));
        }
        if !self.bound() {
            return Ok(Terminal::Hold("artifact_changed"));
        }
        let mut stage = "subset";
        let mut owner = PhaseOwner {
            environment: &environment,
            scratch: &scope,
            deadline: self.deadline,
            stage: &mut stage,
        };
        let args = ["--exact", "--test-threads=1"]
            .into_iter()
            .chain(cases.iter().copied())
            .map(str::to_owned)
            .collect();
        let output = launch("exact_run", self.executable, args, self.package, &mut owner);
        if !self.bound() {
            return Ok(Terminal::Hold("artifact_changed"));
        }
        if OwnerInterruptionGuard::received_signal().is_some() {
            return Ok(Terminal::Hold("scope_unconfirmed"));
        }
        Ok(match output {
            Ok((record, _)) if record.exit_code == Some(101) => Terminal::Red,
            Ok((record, _)) if record.exit_code == Some(0) && record.passed => Terminal::Clean,
            Ok(_) => Terminal::Hold("other_terminal"),
            Err(_) if stage == "direct_timeout" => Terminal::Hold("deadline"),
            Err(_) => Terminal::Hold("scope_unconfirmed"),
        })
    }
}

fn run(stage: &mut &'static str) -> Result<i32> {
    ensure!(cfg!(all(
        target_os = "linux",
        target_arch = "aarch64",
        target_env = "gnu"
    )));
    let args = env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    let [source, cargo, cargo_home, scratch_root] = args.as_slice() else {
        anyhow::bail!("argument shape")
    };
    for path in [source, cargo_home, scratch_root] {
        directory(path)?;
    }
    ensure!(cargo.file_name().is_some_and(|name| name == "cargo"));
    regular(cargo)?;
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
        Path::new("/usr/bin"),
        Path::new("/bin"),
    ])?;
    let environment = vec![
        ("PATH".into(), path),
        ("HOME".into(), home.into_os_string()),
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
        "arm_compile",
        cargo,
        COMPILE.iter().map(|arg| (*arg).into()).collect(),
        source,
        &mut phases,
    )?;
    ensure!(guard.signal().is_none() && build.exit_code == Some(0) && build.passed);
    *phases.stage = "artifact";
    let executable = profile_artifact(&captured_stdout(&build, &output)?, source)?;
    let sha = artifact_digest(&executable, &target)?;
    let package = source.join("crates/cockpit-cli");
    *phases.stage = "roster";
    let absolute = phases.deadline;
    phases.deadline = absolute.min(Instant::now() + Duration::from_secs(15));
    let roster_capture = launch(
        "arm_roster",
        &executable,
        vec!["--list".into(), "--format".into(), "terse".into()],
        &package,
        &mut phases,
    );
    let (roster_status, roster_bytes) = match roster_capture {
        Err(_) if *phases.stage == "roster_timeout" => ("timeout", None),
        Err(_) => ("owner_unconfirmed", None),
        Ok((record, _)) if record.timed_out => ("timeout", None),
        Ok((record, _))
            if !record.spawned
                || record.cleanup_uncertainty.is_some()
                || record.unmanaged_descendants_unproved =>
        {
            ("owner_unconfirmed", None)
        }
        Ok((record, _)) if record.termination_signal.is_some() => ("signal", None),
        Ok((record, _)) if record.exit_code.is_some_and(|code| code != 0) => ("nonzero_exit", None),
        Ok((record, capture)) if record.exit_code == Some(0) && record.passed => {
            match captured_stdout(&record, &capture) {
                Ok(bytes) => ("available", Some(bytes)),
                Err(_) => ("capture_unavailable", None),
            }
        }
        Ok((record, _)) if record.exit_code == Some(0) => ("capture_unavailable", None),
        Ok(_) => ("owner_unconfirmed", None),
    };
    phases.deadline = absolute;
    ensure!(guard.signal().is_none() && artifact_digest(&executable, &target)? == sha);
    *phases.stage = "exact_differential";
    let (roster_status, cases) = match roster_bytes.as_deref().map(frames::roster) {
        Some(Ok(cases)) => ("available", Some(cases)),
        Some(Err(reason)) => (reason, None),
        None => (roster_status, None),
    };
    let check = ExactContext {
        executable: &executable,
        target: &target,
        hash: &sha,
        package: &package,
        environment: &environment,
        scratch: scratch.path(),
        deadline: absolute,
    };
    let searched = if let Some(cases) = cases.as_deref() {
        frames::narrow(cases, |step, scope| check.probe(step, scope))
    } else {
        frames::Search::withheld("roster_unavailable")
    };
    ensure!(guard.signal().is_none() && check.bound());
    let roster_count = cases.as_ref().map_or(0, Vec::len);
    let deepest = if let Some((start, end)) = searched.deepest_red {
        let slice = cases
            .as_deref()
            .and_then(|roster| roster.get(start..end))
            .context("ordinal bounds")?;
        let mut digest = Sha256::new();
        digest.update(b"arm64-exact-sorted-roster-slice-v1\0");
        digest.update(sha.as_bytes());
        digest.update(u32::try_from(start)?.to_le_bytes());
        digest.update(u32::try_from(end)?.to_le_bytes());
        for case in slice {
            digest.update(u32::try_from(case.len())?.to_le_bytes());
            digest.update(case.as_bytes());
        }
        Some(json!({"start":start,"endExclusive":end,"digest":format!("{:x}",digest.finalize())}))
    } else {
        None
    };
    println!(
        "{}",
        json!({
            "class":"isolated_arm64_exact_test_differential", "source": SOURCE, "tree": TREE,
            "armElfSha256": sha, "target": NATIVE, "formalGateEvidence": false,
            "rosterStatus": roster_status, "searchStatus": searched.status, "scopes": searched.scopes,
            "rosterCount": roster_count, "scopeBound": searched.scope_bound, "redScopes": searched.red_scopes, "deepestRed": deepest,
            "exactCase": searched.name, "independentExitCode": searched.name.map(|_| 101)
        })
    );
    Ok(1)
}

fn main() {
    let mut stage = "prepare";
    match run(&mut stage) {
        Ok(code) => std::process::exit(code),
        Err(_) => {
            eprintln!("ARM differential withheld: stage={stage}, no admissible terminal");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn artifact_rejects_missing_duplicate_foreign_reused_and_out_of_order() {
        let root = Path::new("/candidate");
        let artifact = json!({"reason":"compiler-artifact","profile":{"test":true},"fresh":false,
            "package_id":"path+file:///candidate/crates/cockpit-cli#2.0.0",
            "target":{"name":"ai-cockpit","kind":["bin"],"src_path":"/candidate/crates/cockpit-cli/src/main.rs"},
            "executable":"/target/probe"}).to_string();
        let finish = r#"{"reason":"build-finished","success":true}"#;
        assert_eq!(
            profile_artifact(format!("{artifact}\n{finish}\n").as_bytes(), root).unwrap(),
            Path::new("/target/probe")
        );
        for input in [
            finish.to_owned(),
            artifact.clone(),
            format!("{artifact}\n{artifact}\n{finish}"),
            format!("{finish}\n{artifact}"),
            format!("{}\n{finish}", artifact.replace("#2.0.0", "#3.0.0")),
            format!(
                "{}\n{finish}",
                artifact.replace("\"fresh\":false", "\"fresh\":true")
            ),
        ] {
            assert!(profile_artifact(input.as_bytes(), root).is_err());
        }
    }

    #[test]
    fn missing_foreign_or_incomplete_terminal_cannot_be_reported() {
        let record: VerificationExecutionRecord = serde_json::from_value(json!({
            "nodeId":"arm_harness","commandDigest":"bound","spawned":true,"passed":false,
            "exitCode":101,"terminationSignal":null,"stdout":"","stderr":"",
            "stdoutTruncated":false,"stderrTruncated":false,"timedOut":false,"elapsedMs":1,
            "taskOutputCapture":{"maxBytes":CAPTURE,"complete":true,
                "stdout":{"bytesWritten":2,"sha256":"synthetic","complete":true},
                "stderr":{"bytesWritten":0,"sha256":"synthetic","complete":true}}
        }))
        .unwrap();
        assert!(complete(&record, "arm_harness", "bound"));
        assert!(!complete(&record, "arm_compile", "bound"));
        assert!(!complete(&record, "arm_harness", "foreign"));
        let mut absent = record.clone();
        absent.exit_code = None;
        assert!(!complete(&absent, "arm_harness", "bound"));
        let mut timed = record.clone();
        timed.timed_out = true;
        assert!(!complete(&timed, "arm_harness", "bound"));
        let mut incomplete = record;
        incomplete
            .task_output_capture
            .as_mut()
            .unwrap()
            .stdout
            .complete = false;
        assert!(!complete(&incomplete, "arm_harness", "bound"));
    }

    #[test]
    fn artifact_layout_requires_same_fresh_native_build_directory() {
        let target = Path::new("/target");
        let path = target
            .join(NATIVE)
            .join("debug/build/cockpit-cli/1234567890abcdef/out/ai_cockpit-1234567890abcdef");
        assert!(artifact_layout(&path, target).is_ok());
        assert!(artifact_layout(&path, Path::new("/foreign")).is_err());
        assert!(
            artifact_layout(&path.with_file_name("ai_cockpit-1234567890abcdea"), target).is_err()
        );
        assert!(
            artifact_layout(
                &target
                    .join(NATIVE)
                    .join("debug/deps/ai_cockpit-1234567890abcdef"),
                target
            )
            .is_err()
        );
    }

    #[test]
    fn elf_rejects_foreign_architecture_and_endianness() {
        let mut bytes = [0; 20];
        bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        bytes[16] = 3;
        bytes[18] = 183;
        assert!(arm_elf(&bytes));
        bytes[18] = 62;
        assert!(!arm_elf(&bytes));
        bytes[18] = 183;
        bytes[5] = 2;
        assert!(!arm_elf(&bytes));
    }
}
