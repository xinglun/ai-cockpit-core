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

fn collect(
    listener: UnixListener,
    done: &AtomicBool,
    maximum: usize,
    mut progress: Option<TerminalProjection>,
) -> Result<Vec<Value>> {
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
                let observation = read_json(bytes.as_slice(), RECEIPT_LIMIT)?;
                if let Some(progress) = &mut progress {
                    progress.observe(&observation);
                }
                observations.push(observation);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                if done.load(Ordering::Acquire) {
                    if let Some(progress) = &progress {
                        progress.finish();
                    }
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

type TargetBinding = (
    String,
    Vec<Option<super::macos_lane_receipt::DiagnosticTarget>>,
);

struct TerminalProjection {
    marks: super::mac_role_progress::Marks,
    identity: [Value; 4],
    ordinals: BTreeMap<Key, (usize, String)>,
    mode: &'static str,
    seen: BTreeSet<usize>,
    recorded_clean: bool,
    recorded_bad: bool,
    target_binding: Option<TargetBinding>,
}

impl TerminalProjection {
    fn new(plan: &Value, mode: &'static str, marks: super::mac_role_progress::Marks) -> Self {
        let entries = plan["entries"].as_array().into_iter().flatten();
        let ordinals = entries
            .enumerate()
            .filter_map(|(index, row)| {
                Some((
                    key(&row["identity"]).ok()?,
                    (index + 1, row["sha256"].as_str()?.to_owned()),
                ))
            })
            .collect();
        Self {
            marks,
            identity: MAC_PLAN_IDENTITY.map(|field| plan[field].clone()),
            ordinals,
            mode,
            seen: BTreeSet::new(),
            recorded_clean: false,
            recorded_bad: false,
            target_binding: None,
        }
    }

    fn observe(&mut self, item: &Value) -> Option<(usize, &'static str, u64)> {
        if !self.marks.enabled()
            || item["kind"] != self.mode
            || MAC_PLAN_IDENTITY
                .iter()
                .zip(&self.identity)
                .any(|(&field, value)| item.get(field) != Some(value))
        {
            return None;
        }
        let (ordinal, sha) = self.ordinals.get(&key(&item["identity"]).ok()?)?;
        if item["program_sha256"].as_str() != Some(sha.as_str()) || self.seen.contains(ordinal) {
            return None;
        }
        let status = match (item.get("code")?, item.get("signal")?) {
            (code, Value::Null) => ("exit", code.as_u64().filter(|value| *value <= 255)?),
            (Value::Null, signal) => (
                "signal",
                signal.as_u64().filter(|value| (1..=127).contains(value))?,
            ),
            _ => return None,
        };
        self.seen.insert(*ordinal);
        let observed = if status == ("exit", 0) {
            &mut self.recorded_clean
        } else {
            &mut self.recorded_bad
        };
        if !*observed {
            *observed = true;
            let stage = if status == ("exit", 0) {
                "first_clean"
            } else {
                "first_nonzero"
            };
            let binding = if stage == "first_nonzero" {
                self.target_binding.as_ref().and_then(|(digest, targets)| {
                    let target = targets.get(*ordinal - 1)?.as_ref()?;
                    Some(format!(
                        " {} {} {} {}",
                        digest, target.kind, target.package, target.target
                    ))
                })
            } else {
                None
            };
            self.marks.write_marker(
                stage,
                "child",
                &format!(
                    "{} {} {} {} {}{}\n",
                    ordinal,
                    status.0,
                    status.1,
                    self.seen.len(),
                    self.ordinals.len(),
                    binding.as_deref().unwrap_or("")
                ),
            );
        }
        Some((*ordinal, status.0, status.1))
    }

    fn finish(&self) {
        self.marks.write_marker(
            "terminal_tally",
            "child",
            &format!("0 tally 0 {} {}\n", self.seen.len(), self.ordinals.len()),
        );
    }
}

const MAC_PLAN_IDENTITY: [&str; 4] = ["parent", "run", "attempt", "candidate"];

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

pub(super) fn exec_after_handshake(mut args: impl Iterator<Item = OsString>) -> Result<i32> {
    let cargo = args.next().context("expected pinned Cargo executable")?;
    let mut go = [0];
    io::stdin().read_exact(&mut go)?;
    ensure!(go == [1], "invalid Mac Cargo launch handshake");
    Err(Command::new(cargo).args(args).exec().into())
}

pub(super) fn observe(mut args: impl Iterator<Item = OsString>) -> Result<i32> {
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
    let receipt_args_scope = receipt_args.as_ref().map(|(lane, _, _)| lane.clone());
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
    let marks = receipt_args_scope
        .and_then(|lane| env::var_os("RUNNER_TEMP").map(|root| (lane, root)))
        .map(|(lane, root)| {
            super::mac_role_progress::Marks::scoped(Path::new(&root), "cargo", &lane)
        })
        .unwrap_or_else(super::mac_role_progress::Marks::disabled);
    let started = Instant::now();
    marks.enter("spawn_handshake");
    let mut child = match launch.spawn() {
        Ok(child) => child,
        Err(error) => {
            marks.leave("spawn_handshake", false);
            return Err(error.into());
        }
    };
    plan["parent"] = child.id().into();
    let mut handshake = child
        .stdin
        .take()
        .context("missing Mac Cargo launch pipe")
        .inspect_err(|_| marks.leave("spawn_handshake", false))?;
    let initialized = (|| -> Result<()> {
        serde_json::to_writer(File::create_new(&plan_path)?, &plan)?;
        handshake.write_all(&[1])?;
        Ok(())
    })();
    drop(handshake);
    marks.leave("spawn_handshake", initialized.is_ok());
    if let Err(error) = initialized {
        marks.enter("failed_child_reap");
        let _ = child.kill();
        let reaped = child.wait();
        marks.leave("failed_child_reap", reaped.is_ok());
        return Err(error);
    }
    let done = Arc::new(AtomicBool::new(false));
    let receiver_done = Arc::clone(&done);
    let maximum = expected.len();
    let progress = marks.enabled().then(|| {
        let mut projection = TerminalProjection::new(&plan, mode, marks.clone());
        projection.target_binding = pending
            .as_ref()
            .and_then(|pending| pending.diagnostic_target_binding(&plan));
        projection
    });
    let receiver = thread::spawn(move || collect(listener, &receiver_done, maximum, progress));
    use super::no_warnings::CommandBoundary;
    let exit =
        super::no_warnings::finish_spawned_command_observed(child, false, None, |event, code| {
            match event {
                CommandBoundary::WaitEnter => marks.enter("cargo_wait"),
                CommandBoundary::WaitExit => marks.code("cargo_wait", code),
                CommandBoundary::RelayEnter => marks.enter("relay_drain"),
                CommandBoundary::RelayExit => marks.code("relay_drain", code),
            }
        });
    done.store(true, Ordering::Release);
    marks.enter("receipt_join");
    let joined = receiver.join();
    marks.leave("receipt_join", joined.as_ref().is_ok_and(Result::is_ok));
    let observed = match joined {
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
    let checked = marks.wrap("receipt_validation", || {
        check(&plan, mode, &expected, observed)
    });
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
        marks.wrap("receipt_seal", || pending.success())?;
    }
    super::macos_comparison::retain(&plan, mode, started.elapsed(), expected.len());
    eprintln!("Mac observed {} exact child completions", expected.len());
    Ok(0)
}

pub(super) fn observe_planned_role(mut args: impl Iterator<Item = OsString>) -> Result<i32> {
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
        "--receipt".into(),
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
    use serde_json::json;

    #[test]
    fn admitted_terminal_projection_rejects_wrong_scope_hash_and_duplicate_receipts() {
        let root = tempfile::tempdir().unwrap();
        let work = root.path().join("mac-role-work").join("harness-a");
        let progress = root.path().join("mac-live-progress");
        fs::create_dir_all(&work).unwrap();
        fs::create_dir(&progress).unwrap();
        let identity = json!({"package":"fixture","target":"fixture-a","source":"/owned/a.rs"});
        let other = json!({"package":"fixture","target":"fixture-b","source":"/owned/b.rs"});
        let hash = "ab".repeat(32);
        let plan = json!({
            "parent":3,"candidate":"c".repeat(64),"run":7,"attempt":2,
            "entries":[{"identity":identity,"sha256":hash},{"identity":other,"sha256":hash}]
        });
        let mut valid = json!({
            "kind":"native","identity":identity,"program_sha256":hash,
            "parent":3,"candidate":"c".repeat(64),"run":7,"attempt":2,"code":101,"signal":null
        });
        let marks = super::super::mac_role_progress::Marks::scoped(&work, "cargo", "harness-a");
        let mut trace = TerminalProjection::new(&plan, "native", marks);
        for (key, data) in [
            ("parent", json!(4)),
            ("run", json!(8)),
            ("attempt", json!(1)),
            ("candidate", json!("d".repeat(64))),
            ("kind", json!("rustdoc")),
            ("program_sha256", json!("ff".repeat(32))),
            (
                "identity",
                json!({"package":"other","target":"unknown","source":"/owned/a.rs"}),
            ),
            ("signal", json!(9)),
            ("code", json!(-1)),
        ] {
            let mut wrong = valid.clone();
            wrong[key] = data;
            assert!(trace.observe(&wrong).is_none(), "{key}");
        }
        assert_eq!(trace.observe(&valid), Some((1, "exit", 101)));
        assert!(trace.observe(&valid).is_none());
        valid["identity"] = other;
        valid["code"] = json!(0);
        assert_eq!(trace.observe(&valid), Some((2, "exit", 0)));
        trace.finish();
        let body =
            fs::read_to_string(progress.join("cargo.harness-a.first_nonzero.child")).unwrap();
        assert!(body.ends_with(" 1 exit 101 1 2\n"));
        assert!(!body.contains("fixture") && !body.contains("owned"));
        let body =
            fs::read_to_string(progress.join("cargo.harness-a.terminal_tally.child")).unwrap();
        assert!(body.ends_with(" 0 tally 0 2 2\n"));
    }

    #[test]
    fn exact_live_collector_projects_terminal_before_owner_wait_can_finish() {
        use std::os::unix::net::UnixStream;
        let root = tempfile::Builder::new()
            .prefix("mac-terminal-")
            .tempdir_in("/tmp")
            .unwrap();
        let work = root.path().join("mac-role-work").join("harness-b");
        let progress = root.path().join("mac-live-progress");
        fs::create_dir_all(&work).unwrap();
        fs::create_dir(&progress).unwrap();
        let endpoint = root.path().join("s");
        let listener = UnixListener::bind(&endpoint).unwrap();
        listener.set_nonblocking(true).unwrap();
        let identity =
            json!({"package":"fixture","target":"fixture","source":"/sealed/fixture.rs"});
        let hash = "ab".repeat(32);
        let plan = json!({
            "parent":12,"candidate":"f".repeat(64),"run":88,"attempt":1,
            "entries":[{"identity":identity,"sha256":hash}]
        });
        let test_record = json!({
            "identity":identity,"program_sha256":hash,"kind":"native",
            "parent":12,"candidate":"f".repeat(64),"run":88,"attempt":1,"code":null,"signal":9
        });
        let mut trace = TerminalProjection::new(
            &plan,
            "native",
            super::super::mac_role_progress::Marks::scoped(&work, "cargo", "harness-b"),
        );
        trace.target_binding = Some((
            "ab".repeat(32),
            vec![Some(super::super::macos_lane_receipt::DiagnosticTarget {
                kind: "test".into(),
                package: "fixture".into(),
                target: "fixture-target".into(),
            })],
        ));
        let done = AtomicBool::new(false);
        let received = thread::scope(|scope| {
            let handle = scope.spawn(|| collect(listener, &done, 1, Some(trace)));
            let mut send = UnixStream::connect(&endpoint).unwrap();
            serde_json::to_writer(&mut send, &test_record).unwrap();
            drop(send);
            let marker = progress.join("cargo.harness-b.first_nonzero.child");
            let deadline = Instant::now() + Duration::from_secs(2);
            while !marker.exists() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
            let live = fs::read_to_string(marker);
            done.store(true, Ordering::Release);
            let live = live.unwrap();
            assert!(live.ends_with(&format!(
                " 1 signal 9 1 1 {} test fixture fixture-target\n",
                "ab".repeat(32)
            )));
            println!("mac_synthetic_bound_control={}", live.trim_end());
            handle.join().unwrap().unwrap()
        });
        assert_eq!(received, [test_record]);
        assert!(
            check(
                &plan,
                "native",
                &expect(
                    &json!({"entries":[{
                        "identity":identity,"sha256":hash,"mode":{"kind":"native"}
                    }]}),
                    "native"
                )
                .unwrap(),
                received
            )
            .is_err()
        );
    }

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
