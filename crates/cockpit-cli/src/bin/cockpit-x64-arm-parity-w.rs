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

#[path = "cockpit-x64-arm-parity-w/frames.rs"]
mod frames;

const NATIVE: &str = "x86_64-unknown-linux-gnu";
const SOURCE: &str = "cd5671518a24df6386a288797ac3d4f91da77b36";
const TREE: &str = "54b90e2a5a27a445f9fca454b314734bd51cf0d9";
const CASE: &str = "local_repository_gates::hosted::release_tests_source::real_common_registered_cargo_runs_exact_fixture_and_refuses_zero_selected";
const INNER: &str = "local_repository_gates::hosted::release_tests_source::owned_common_cargo_fixture";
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

fn x64_elf(header: &[u8; 20]) -> bool {
    header[..7] == *b"\x7fELF\x02\x01\x01"
        && matches!(u16::from_le_bytes([header[16], header[17]]), 2 | 3)
        && u16::from_le_bytes([header[18], header[19]]) == 62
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
    ensure!(x64_elf(&header));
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
    let timeout = if id == "exact_compile" {
        "compile_timeout"
    } else if id == "exact_roster" {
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
    if id != "exact_roster" {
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
            && (record.node_id == "exact_roster" || bytes.ends_with(b"\n"))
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

    fn probe(&self, step: usize) -> Observation {
        if !self.bound() {
            return Observation::hold("artifact_changed");
        }
        if OwnerInterruptionGuard::received_signal().is_some() {
            return Observation::hold("scope_unconfirmed");
        }
        match self.probe_owned(step) {
            Ok(terminal) => terminal,
            Err(_) => Observation::hold("scope_unconfirmed"),
        }
    }

    fn probe_owned(&self, step: usize) -> Result<Observation> {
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
        ensure!(!environment.iter().any(|(key, _)| key == "RUSTUP_HOME"));
        absent(&home.join(".rustup"))?;
        let mut stage = "selection";
        let mut owner = PhaseOwner {
            environment: &environment,
            scratch: &scope,
            deadline: self.deadline.min(Instant::now() + Duration::from_secs(15)),
            stage: &mut stage,
        };
        let list_args = ["--exact", "--list", "--format", "terse"]
            .into_iter()
            .chain([CASE])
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
            Err(_) if stage == "direct_timeout" => return Ok(Observation::hold("deadline")),
            Err(_) => return Ok(Observation::hold("selection_unconfirmed")),
        };
        let listing_bytes = captured_stdout(&listed, &list_capture).ok();
        if listed.exit_code != Some(0)
            || !listed.passed
            || !listing_bytes
                .as_deref()
                .and_then(|bytes| frames::roster(bytes).ok())
                .is_some_and(|observed| observed == [CASE])
        {
            return Ok(Observation::hold("selection_mismatch"));
        }
        if !self.bound() {
            return Ok(Observation::hold("artifact_changed"));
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
            .chain([CASE])
            .map(str::to_owned)
            .collect();
        let output = launch("exact_run", self.executable, args, self.package, &mut owner);
        if !self.bound() {
            return Ok(Observation::hold("artifact_changed"));
        }
        absent(&home.join(".rustup"))?;
        if OwnerInterruptionGuard::received_signal().is_some() {
            return Ok(Observation::hold("scope_unconfirmed"));
        }
        Ok(match output {
            Ok((record, capture)) if record.exit_code == Some(101) => {
                let detail = captured_stdout(&record, &capture)
                    .ok()
                    .filter(|bytes| confirms_missing_rustup_home(bytes))
                    .map_or("unknown", |_| "owned_rustup_home_not_found");
                Observation { terminal: "native_exit_101", detail, code: Some(101) }
            }
            Ok((record, capture)) if record.exit_code == Some(0) && record.passed => {
                let exact = captured_stdout(&record, &capture)
                    .ok()
                    .and_then(|bytes| String::from_utf8(bytes).ok())
                    .is_some_and(|stdout| cockpit_verification::cargo_suite_evidence::single_exact_success(&stdout, CASE).is_some());
                if exact {
                    Observation { terminal: "observed_exact", detail: "none", code: Some(0) }
                } else {
                    Observation::hold("exact_verdict_unconfirmed")
                }
            }
            Ok(_) => Observation::hold("other_terminal"),
            Err(_) if stage == "direct_timeout" => Observation::hold("deadline"),
            Err(_) => Observation::hold("scope_unconfirmed"),
        })
    }
}

fn absent(path: &Path) -> Result<()> {
    ensure!(matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound));
    Ok(())
}

struct Observation {
    terminal: &'static str,
    detail: &'static str,
    code: Option<i32>,
}

impl Observation {
    fn hold(terminal: &'static str) -> Self {
        Self { terminal, detail: "unknown", code: None }
    }

    fn json(&self) -> Value {
        json!({"terminal":self.terminal,"detail":self.detail,"exit":self.code})
    }
}

fn confirms_missing_rustup_home(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(bytes) else { return false; };
    if bytes.len() > 64 * 1024 || !text.ends_with('\n') {
        return false;
    }
    let outer_verdict = format!("test {CASE} ... FAILED");
    let outer_header = format!("---- {CASE} stdout ----");
    let inner_thread = format!("thread '{INNER}' (");
    let mut anchor = text.lines().zip(text.lines().skip(1)).filter(|(line, next)| {
        line.strip_prefix(&inner_thread)
            .and_then(|v| v.strip_suffix(") panicked at crates/cockpit-cli/src/local_repository_gates/hosted/release_tests_source.rs:1658:10:"))
            .is_some_and(|tid| !tid.is_empty() && tid.len() <= 20 && tid.bytes().all(|b| b.is_ascii_digit()))
            && *next == "called `Result::unwrap()` on an `Err` value: Os { code: 2, kind: NotFound, message: \"No such file or directory\" }"
    });
    text.lines().filter(|line| *line == outer_verdict).count() == 1
        && text.lines().filter(|line| *line == outer_header).count() == 1
        && anchor.next().is_some()
        && anchor.next().is_none()
        && text.lines().rfind(|line| !line.trim().is_empty()).is_some_and(|last| {
            last.starts_with("test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; ")
        })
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
        "exact_compile",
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
    let absolute = phases.deadline;
    *phases.stage = "exact_differential";
    let check = ExactContext {
        executable: &executable,
        target: &target,
        hash: &sha,
        package: &package,
        environment: &environment,
        scratch: scratch.path(),
        deadline: absolute,
    };
    let results = [check.probe(1), check.probe(2)];
    ensure!(guard.signal().is_none() && check.bound());
    println!(
        "{}",
        json!({
            "class":"isolated_gnu_x64_arm_parity_exact_case", "source": SOURCE, "tree": TREE,
            "elfSha256": sha, "target": NATIVE, "formalGateEvidence": false, "case": CASE,
            "rustupHome":"absent", "attempts":[results[0].json(), results[1].json()]
        })
    );
    Ok(i32::from(!results.iter().all(|row| row.code == Some(0))))
}

fn main() {
    let mut stage = "prepare";
    match run(&mut stage) {
        Ok(code) => std::process::exit(code),
        Err(_) => {
            eprintln!("Linux x64 parity withheld: stage={stage}, no admissible terminal");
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
            "nodeId":"exact_harness","commandDigest":"bound","spawned":true,"passed":false,
            "exitCode":101,"terminationSignal":null,"stdout":"","stderr":"",
            "stdoutTruncated":false,"stderrTruncated":false,"timedOut":false,"elapsedMs":1,
            "taskOutputCapture":{"maxBytes":CAPTURE,"complete":true,
                "stdout":{"bytesWritten":2,"sha256":"synthetic","complete":true},
                "stderr":{"bytesWritten":0,"sha256":"synthetic","complete":true}}
        }))
        .unwrap();
        assert!(complete(&record, "exact_harness", "bound"));
        assert!(!complete(&record, "exact_compile", "bound"));
        assert!(!complete(&record, "exact_harness", "foreign"));
        let mut absent = record.clone();
        absent.exit_code = None;
        assert!(!complete(&absent, "exact_harness", "bound"));
        let mut timed = record.clone();
        timed.timed_out = true;
        assert!(!complete(&timed, "exact_harness", "bound"));
        let mut incomplete = record;
        incomplete
            .task_output_capture
            .as_mut()
            .unwrap()
            .stdout
            .complete = false;
        assert!(!complete(&incomplete, "exact_harness", "bound"));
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
        bytes[18] = 62;
        assert!(x64_elf(&bytes));
        bytes[18] = 183;
        assert!(!x64_elf(&bytes));
        bytes[18] = 62;
        bytes[5] = 2;
        assert!(!x64_elf(&bytes));
    }
}
