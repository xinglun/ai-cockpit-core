use super::mac_observer_checkpoint::MacObserverCheckpoint as Phase;
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, Read, Write},
    os::unix::{net::UnixListener, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const PLAN_LIMIT: u64 = 1024 * 1024;
const RECEIPT_LIMIT: u64 = 8192;

fn read_json(mut reader: impl Read, limit: u64) -> Result<Value> {
    let mut bytes = Vec::new();
    reader.by_ref().take(limit + 1).read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit,
        "Mac observation input exceeded its bound"
    );
    serde_json::from_slice(&bytes).context("decode Mac observation")
}

fn collect(listener: UnixListener, done: &AtomicBool, maximum: usize) -> Result<Vec<Value>> {
    let mut observations = Vec::new();
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                ensure!(
                    observations.len() < maximum,
                    "too many Mac child observations"
                );
                stream
                    .set_nonblocking(true)
                    .context("configure Mac observer connection")?;
                let deadline = Instant::now() + Duration::from_secs(2);
                let mut bytes = Vec::new();
                let mut buffer = [0; 2048];
                loop {
                    match stream.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(size) => {
                            bytes.extend_from_slice(&buffer[..size]);
                            ensure!(
                                bytes.len() as u64 <= RECEIPT_LIMIT,
                                "Mac receipt exceeded its bound"
                            );
                        }
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            ensure!(Instant::now() < deadline, "Mac receipt timed out");
                            thread::sleep(Duration::from_millis(5));
                        }
                        Err(error) => return Err(error).context("read Mac observer connection"),
                    }
                }
                observations.push(read_json(bytes.as_slice(), RECEIPT_LIMIT)?);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                if done.load(Ordering::Acquire) {
                    return Ok(observations);
                }
                thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return Err(error).context("accept Mac observer connection"),
        }
    }
}

type Key = (String, String, String);

fn key(identity: &Value) -> Result<Key> {
    let text = |field: &str| -> Result<String> {
        let value = identity[field]
            .as_str()
            .context("missing Mac child identity")?;
        ensure!(
            !value.is_empty() && value.len() <= 4096,
            "invalid Mac child identity"
        );
        Ok(value.to_owned())
    };
    Ok((text("package")?, text("target")?, text("source")?))
}

fn expect(plan: &Value, mode: &str) -> Result<BTreeMap<Key, String>> {
    let mut expected = BTreeMap::new();
    let entries = plan["entries"]
        .as_array()
        .context("missing Mac observation inventory")?;
    ensure!(
        !entries.is_empty() && entries.len() <= 4096,
        "invalid Mac inventory size"
    );
    for entry in entries {
        ensure!(entry["mode"]["kind"] == mode, "mixed Mac observation modes");
        let sha = entry["sha256"]
            .as_str()
            .context("missing Mac child fingerprint")?;
        ensure!(
            sha.len() == 64
                && sha
                    .bytes()
                    .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f')),
            "invalid Mac child fingerprint"
        );
        ensure!(
            expected
                .insert(key(&entry["identity"])?, sha.to_owned())
                .is_none(),
            "duplicate Mac child inventory identity"
        );
    }
    Ok(expected)
}

fn check(
    plan: &Value,
    mode: &str,
    expected: &BTreeMap<Key, String>,
    observed: Vec<Value>,
    phase: &mut Phase,
) -> Result<()> {
    let mut seen = BTreeSet::new();
    for item in observed {
        *phase = Phase::ObservationIdentity;
        for field in ["parent", "run", "attempt", "candidate"] {
            ensure!(
                item[field] == plan[field],
                "Mac observation identity differs: {field}"
            );
        }
        ensure!(item["kind"] == mode, "Mac observation mode differs");
        let id = key(&item["identity"])?;
        let sha = expected.get(&id).context("unexpected Mac child identity")?;
        ensure!(
            item["program_sha256"].as_str() == Some(sha.as_str()),
            "unexpected Mac child fingerprint"
        );
        *phase = Phase::ObservationCount;
        ensure!(seen.insert(id), "duplicate Mac child completion");
        *phase = Phase::ObservedChildTerminal;
        ensure!(
            item["code"].as_i64() == Some(0) && item.get("signal").is_some_and(Value::is_null),
            "Mac child exited nonzero or was interrupted"
        );
    }
    *phase = Phase::ObservationCount;
    ensure!(seen.len() == expected.len(), "missing Mac child completion");
    Ok(())
}

pub(super) fn exec_after_handshake(mut args: impl Iterator<Item = OsString>) -> Result<i32> {
    let cargo = args.next().context("expected pinned Cargo executable")?;
    let mut go = [0];
    io::stdin().read_exact(&mut go)?;
    ensure!(go == [1], "invalid Mac Cargo launch handshake");
    Err(Command::new(cargo).args(args).exec().into())
}

pub(super) fn observe(args: impl Iterator<Item = OsString>) -> Result<i32> {
    observe_inner(args, &mut Phase::Plan)
}

fn observe_inner(mut args: impl Iterator<Item = OsString>, phase: &mut Phase) -> Result<i32> {
    let template = PathBuf::from(
        args.next()
            .context("expected Mac observation plan template")?,
    );
    let launcher = fs::canonicalize(args.next().context("expected Mac child launcher")?)?;
    let mut separator = args.next();
    let receipt_args = if separator.as_deref() == Some(std::ffi::OsStr::new("--receipt")) {
        let lane = args
            .next()
            .and_then(|v| v.into_string().ok())
            .context("missing Mac receipt lane")?;
        let inventory = PathBuf::from(args.next().context("missing Mac receipt inventory")?);
        let output = PathBuf::from(args.next().context("missing Mac receipt output")?);
        separator = args.next();
        Some((lane, inventory, output))
    } else {
        None
    };
    ensure!(
        separator.as_deref() == Some(std::ffi::OsStr::new("--")),
        "expected -- and exact Cargo command"
    );
    let command: Vec<_> = args.collect();
    ensure!(
        command.len() >= 5
            && Path::new(&command[0]).is_absolute()
            && Path::new(&command[0])
                .file_name()
                .is_some_and(|name| name == "cargo")
            && command[1] == "test"
            && command.iter().any(|arg| arg == "--locked")
            && command.iter().any(|arg| arg == "--workspace")
            && !command.iter().any(|arg| matches!(
                arg.to_str(),
                Some("--no-run" | "--exclude" | "-p" | "--package" | "--" | "--manifest-path")
            )),
        "Mac observation requires exact locked workspace Cargo tests"
    );
    let mode = if command.iter().any(|arg| arg == "--doc") {
        "rustdoc"
    } else {
        "native"
    };
    let raw = super::macos_lane_receipt::read(&template)?;
    let mut plan = read_json(raw.as_slice(), PLAN_LIMIT)?;
    let pending = receipt_args
        .map(|(lane, inventory, path)| {
            super::macos_lane_receipt::Pending::new(lane, &inventory, path, &plan, &raw)
        })
        .transpose()?;
    let expected_args = plan
        .as_object_mut()
        .and_then(|map| map.remove("command"))
        .context("missing exact Mac command")?;
    ensure!(
        expected_args
            .as_array()
            .is_some_and(|items| items.len() == command.len()
                && items
                    .iter()
                    .zip(&command)
                    .all(|(text, arg)| text.as_str().is_some_and(|text| arg == text))),
        "Mac command differs from admitted inventory"
    );
    ensure!(
        plan["parent"].as_u64() == Some(0),
        "Mac observation template already bound"
    );
    let expected = expect(&plan, mode)?;
    *phase = Phase::SpawnHandshake;
    let root = tempfile::Builder::new()
        .prefix("cockpit-mac-observe-")
        .tempdir_in("/tmp")?;
    let socket = root.path().join("s");
    let plan_path = root.path().join("plan.json");
    let listener = UnixListener::bind(&socket)?;
    listener.set_nonblocking(true)?;
    let mut launch = Command::new(env::current_exe()?);
    launch
        .arg("exec-macos-cargo-after-handshake")
        .args(&command)
        .env("COCKPIT_MAC_CHILD_PLAN", &plan_path)
        .env("COCKPIT_MAC_CHILD_SOCKET", &socket)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if mode == "rustdoc" {
        let alias = root.path().join("cockpit-macos-rustdoc-observer");
        fs::hard_link(&launcher, &alias)?;
        launch.env("RUSTDOC", alias);
    } else {
        let launcher = launcher
            .to_str()
            .context("native Mac child launcher must be UTF-8")?;
        ensure!(
            !launcher.chars().any(char::is_whitespace),
            "native Mac child launcher path contains whitespace"
        );
        let target = if cfg!(target_arch = "aarch64") {
            "AARCH64"
        } else {
            "X86_64"
        };
        launch.env(
            format!("CARGO_TARGET_{target}_APPLE_DARWIN_RUNNER"),
            format!("{launcher} native"),
        );
    }
    let started = Instant::now();
    let mut child = launch.spawn()?;
    plan["parent"] = child.id().into();
    let mut handshake = child
        .stdin
        .take()
        .context("missing Mac Cargo launch pipe")?;
    let initialized = (|| -> Result<()> {
        serde_json::to_writer(File::create_new(&plan_path)?, &plan)?;
        handshake.write_all(&[1])?;
        Ok(())
    })();
    drop(handshake);
    if let Err(error) = initialized {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    let done = Arc::new(AtomicBool::new(false));
    let receiver_done = Arc::clone(&done);
    let maximum = expected.len();
    let receiver = thread::spawn(move || collect(listener, &receiver_done, maximum));
    let (exit, direct) = super::no_warnings::finish_spawned_command_with_status(child, false, None);
    done.store(true, Ordering::Release);
    *phase = Phase::ReceiverCollection;
    let observed = match receiver.join() {
        Ok(Ok(observed)) => observed,
        result => {
            super::ci_failure_record::record(
                "macos_child_observation",
                None,
                "observer_unavailable",
                Some(exit),
                &[],
                false,
            );
            return result
                .map_err(|_| anyhow::anyhow!("Mac observer receiver panicked"))?
                .map(|_| exit);
        }
    };
    let checked = check(&plan, mode, &expected, observed, phase);
    if let Err(error) = checked {
        super::ci_failure_record::record(
            "macos_child_observation",
            None,
            "observed_completion_rejected",
            Some(exit),
            &[],
            false,
        );
        if exit != 0 {
            eprintln!("Mac child completion not accepted: {error:#}");
            return Ok(exit);
        }
        return Err(error);
    }
    if exit != 0 {
        *phase = match direct.and_then(|terminal| terminal.code()) {
            Some(0) => Phase::WarningRelayRejected,
            Some(code) if code != 1 => Phase::CargoDirectNonzero,
            _ => Phase::DirectTerminalUnknown,
        };
        return Ok(exit);
    }
    if let Some(pending) = pending {
        *phase = Phase::ReceiptWrite;
        pending.success()?;
    }
    super::macos_comparison::retain(&plan, mode, started.elapsed(), expected.len());
    eprintln!("Mac observed {} exact child completions", expected.len());
    Ok(0)
}

pub(super) fn observe_planned_role(args: impl Iterator<Item = OsString>) -> Result<i32> {
    observe_planned_role_inner(args, None)
}

pub(super) fn observe_diagnostic_library(args: impl Iterator<Item = OsString>) -> i32 {
    let mut phase = Phase::Plan;
    let terminal = observe_planned_role_inner(args, Some(&mut phase));
    diagnostic_terminal(terminal, phase)
}

fn diagnostic_terminal(terminal: Result<i32>, phase: Phase) -> i32 {
    match terminal {
        Ok(0) => 0,
        _ => {
            let code = phase.direct_code();
            debug_assert_eq!(Phase::direct(Some(code)), Some(phase));
            eprintln!("Mac diagnostic library checkpoint: {}", phase.name());
            code
        }
    }
}

fn observe_planned_role_inner(
    mut args: impl Iterator<Item = OsString>,
    diagnostic: Option<&mut Phase>,
) -> Result<i32> {
    let path = PathBuf::from(args.next().context("missing native Mac role plan")?);
    let launcher = args.next().context("missing native Mac launcher")?;
    let lane = args.next().context("missing native Mac role")?;
    ensure!(
        diagnostic.is_none() || lane == "libraries",
        "the diagnostic observer is scoped to the libraries lane"
    );
    let inventory = args.next().context("missing native Mac role inventory")?;
    let receipt = args
        .next()
        .context("missing native Mac role receipt path")?;
    ensure!(
        args.next().is_none(),
        "unexpected Mac role invocation argument"
    );
    let plan = read_json(
        super::macos_lane_receipt::read(&path)?.as_slice(),
        PLAN_LIMIT,
    )?;
    let command = plan["command"]
        .as_array()
        .context("missing native Mac command")?
        .iter()
        .map(|arg| {
            arg.as_str()
                .map(OsString::from)
                .context("invalid native Mac command")
        })
        .collect::<Result<Vec<_>>>()?;
    let mut invoke = vec![
        path.into_os_string(),
        launcher,
        "--receipt".into(),
        lane,
        inventory,
        receipt,
        "--".into(),
    ];
    invoke.extend(command);
    match diagnostic {
        Some(phase) => observe_inner(invoke.into_iter(), phase),
        None => observe(invoke.into_iter()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn diagnostic_status_comes_only_from_the_owned_checkpoint() {
        for phase in Phase::ALL {
            assert_eq!(diagnostic_terminal(Ok(0), phase), 0);
            for raw in 1..=255 {
                assert_eq!(
                    Phase::direct(Some(diagnostic_terminal(Ok(raw), phase))),
                    Some(phase)
                );
            }
            assert_eq!(
                Phase::direct(Some(diagnostic_terminal(
                    Err(anyhow::anyhow!("private")),
                    phase
                ))),
                Some(phase),
            );
        }
        assert_eq!(Phase::direct(None), None);
    }

    #[test]
    fn one_current_success_for_each_exact_target() {
        let identity = json!({"package":"cockpit-cli","target":"local_cache_closeout","source":"/sealed/crates/cockpit-cli/tests/local_cache_closeout.rs"});
        let plan = json!({"parent":3,"candidate":"c","run":7,"attempt":2});
        let expected = BTreeMap::from([(key(&identity).unwrap(), "h".to_owned())]);
        let good = json!({"identity":identity,"parent":3,"candidate":"c","run":7,"attempt":2,
            "kind":"native","program_sha256":"h","code":0,"signal":null});
        assert!(
            check(
                &plan,
                "native",
                &expected,
                vec![good.clone()],
                &mut Phase::Plan
            )
            .is_ok()
        );
        assert!(
            check(
                &plan,
                "native",
                &expected,
                vec![good.clone(), good.clone()],
                &mut Phase::Plan
            )
            .is_err()
        );
        assert!(check(&plan, "native", &expected, vec![], &mut Phase::Plan).is_err());
        for (field, value) in [
            (
                "identity",
                json!({"package":"cockpit-cli","target":"different_harness","source":"/sealed/crates/cockpit-cli/tests/local_cache_closeout.rs"}),
            ),
            ("attempt", 1.into()),
            ("code", 1.into()),
            ("signal", 15.into()),
            ("program_sha256", "bad".into()),
        ] {
            let mut wrong = good.clone();
            wrong[field] = value;
            assert!(check(&plan, "native", &expected, vec![wrong], &mut Phase::Plan).is_err());
        }
    }
}
