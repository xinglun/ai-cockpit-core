use crate::test_git_environment;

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
            cockpit_release_platform_verifier::shared_lower_hex::has_width(sha, &[64]),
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
) -> Result<()> {
    let mut seen = BTreeSet::new();
    for item in observed {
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
        ensure!(seen.insert(id), "duplicate Mac child completion");
        ensure!(
            item["code"].as_i64() == Some(0) && item.get("signal").is_some_and(Value::is_null),
            "Mac child exited nonzero or was interrupted"
        );
    }
    ensure!(seen.len() == expected.len(), "missing Mac child completion");
    Ok(())
}

fn strict_cargo_command(cargo: OsString, args: impl Iterator<Item = OsString>) -> Command {
    let mut command = Command::new(cargo);
    command
        .args(args)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("CARGO_ENCODED_RUSTDOCFLAGS")
        .env("RUSTFLAGS", "-D warnings")
        .env("RUSTDOCFLAGS", "-D warnings");
    command
}

pub(super) fn exec_after_handshake(mut args: impl Iterator<Item = OsString>) -> Result<i32> {
    let cargo = args.next().context("expected pinned Cargo executable")?;
    let mut go = [0];
    io::stdin().read_exact(&mut go)?;
    ensure!(go == [1], "invalid Mac Cargo launch handshake");
    Err(strict_cargo_command(cargo, args).exec().into())
}

pub(super) fn observe(mut args: impl Iterator<Item = OsString>) -> Result<i32> {
    let template = PathBuf::from(
        args.next()
            .context("expected Mac observation plan template")?,
    );
    let launcher = fs::canonicalize(args.next().context("expected Mac child launcher")?)?;
    let mut separator = args.next();
    let diagnostic = separator.as_deref() == Some(std::ffi::OsStr::new("--diagnostic"));
    let receipt_args =
        if diagnostic || separator.as_deref() == Some(std::ffi::OsStr::new("--receipt")) {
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
    let diagnostic_mode = if diagnostic {
        Some(
            pending
                .as_ref()
                .context("missing Mac diagnostic plan")?
                .diagnostic_mode()?,
        )
    } else {
        None
    };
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
        .envs(test_git_environment::isolated_git_config())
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
    let exit = super::no_warnings::finish_spawned_command(child, false, None);
    done.store(true, Ordering::Release);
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
    let observed_count = observed.len();
    let checked = check(&plan, mode, &expected, observed);
    if let Some(diagnostic_mode) = diagnostic_mode {
        let passed = checked.is_ok() && exit == 0;
        let code = if !passed && exit == 0 { 1 } else { exit };
        pending
            .context("missing Mac diagnostic result path")?
            .diagnostic(
                diagnostic_mode,
                observed_count,
                if passed { "passed" } else { "failed" },
                code,
            )?;
        return Ok(code);
    }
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
        return Ok(exit);
    }
    if let Some(pending) = pending {
        pending.success()?;
    }
    super::macos_comparison::retain(&plan, mode, started.elapsed(), expected.len());
    eprintln!("Mac observed {} exact child completions", expected.len());
    Ok(0)
}

pub(super) fn observe_planned_role(
    mut args: impl Iterator<Item = OsString>,
    diagnostic: bool,
) -> Result<i32> {
    let path = PathBuf::from(args.next().context("missing native Mac role plan")?);
    let launcher = args.next().context("missing native Mac launcher")?;
    let lane = args.next().context("missing native Mac role")?;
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
        if diagnostic {
            "--diagnostic"
        } else {
            "--receipt"
        }
        .into(),
        lane,
        inventory,
        receipt,
        "--".into(),
    ];
    invoke.extend(command);
    observe(invoke.into_iter())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sealed_mac_cargo_keeps_exact_args_and_disallows_warning_overrides() {
        let args = ["test", "--locked", "--offline", "--workspace", "--doc"];
        let command =
            strict_cargo_command("/pinned/cargo".into(), args.map(OsString::from).into_iter());
        assert_eq!(command.get_program(), "/pinned/cargo");
        assert!(command.get_args().eq(args));
        let values = command
            .get_envs()
            .collect::<std::collections::BTreeMap<_, _>>();
        for key in ["RUSTFLAGS", "RUSTDOCFLAGS"] {
            assert_eq!(
                values.get(std::ffi::OsStr::new(key)),
                Some(&Some(std::ffi::OsStr::new("-D warnings")))
            );
        }
        for key in ["CARGO_ENCODED_RUSTFLAGS", "CARGO_ENCODED_RUSTDOCFLAGS"] {
            assert_eq!(values.get(std::ffi::OsStr::new(key)), Some(&None));
        }
    }
    use serde_json::json;

    #[test]
    fn one_current_success_for_each_exact_target() {
        let identity = json!({"package":"cockpit-cli","target":"local_cache_closeout","source":"/sealed/crates/cockpit-cli/tests/local_cache_closeout.rs"});
        let plan = json!({"parent":3,"candidate":"c","run":7,"attempt":2});
        let expected = BTreeMap::from([(key(&identity).unwrap(), "h".to_owned())]);
        let good = json!({"identity":identity,"parent":3,"candidate":"c","run":7,"attempt":2,
            "kind":"native","program_sha256":"h","code":0,"signal":null});
        assert!(check(&plan, "native", &expected, vec![good.clone()]).is_ok());
        assert!(check(&plan, "native", &expected, vec![good.clone(), good.clone()]).is_err());
        assert!(check(&plan, "native", &expected, vec![]).is_err());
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
            assert!(check(&plan, "native", &expected, vec![wrong]).is_err());
        }
    }
}
