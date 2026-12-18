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

fn verified_identity(
    plan: &Value,
    mode: &str,
    expected: &BTreeMap<Key, String>,
    item: &Value,
) -> Result<Key> {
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
    Ok(id)
}

fn check(
    plan: &Value,
    mode: &str,
    expected: &BTreeMap<Key, String>,
    observed: &[Value],
    phase: &mut Phase,
) -> Result<()> {
    let mut seen = BTreeSet::new();
    for item in observed {
        *phase = Phase::ObservationIdentity;
        let id = verified_identity(plan, mode, expected, item)?;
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

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum DiaryTerminal {
    ExitNonzero(usize),
    Signal(usize),
    Malformed,
}

fn diary_terminal(
    plan: &Value,
    mode: &str,
    expected: &BTreeMap<Key, String>,
    observed: &[Value],
) -> Option<DiaryTerminal> {
    let mut seen = BTreeSet::new();
    let mut anomaly = None;
    for item in observed {
        let id = verified_identity(plan, mode, expected, item).ok()?;
        if !seen.insert(id.clone()) {
            return None;
        }
        let terminal = match (item.get("code"), item.get("signal")) {
            (Some(code), Some(Value::Null)) if code.as_i64() == Some(0) => continue,
            (Some(code), Some(Value::Null))
                if code.as_u64().is_some_and(|code| (1..=255).contains(&code)) =>
            {
                DiaryTerminal::ExitNonzero(expected.keys().position(|entry| entry == &id)? + 1)
            }
            (Some(Value::Null), Some(signal))
                if signal
                    .as_u64()
                    .is_some_and(|signal| (1..=31).contains(&signal)) =>
            {
                DiaryTerminal::Signal(expected.keys().position(|entry| entry == &id)? + 1)
            }
            _ => DiaryTerminal::Malformed,
        };
        if anomaly.replace(terminal).is_some() {
            return None;
        }
    }
    anomaly
}

#[cfg(target_arch = "x86_64")]
#[path = "bin/cockpit_hci_formal/bounded_child.rs"]
mod c8_bounded_observer;

#[cfg(target_arch = "x86_64")]
fn c8_native_arguments(args: &[&str]) -> Result<Value> {
    let native = args.iter().copied().map(OsString::from).collect::<Vec<_>>();
    Ok(serde_json::to_value(native)?)
}

#[cfg(all(test, target_arch = "x86_64"))]
#[test]
fn c8_native_arguments_use_observer_osstring_wire_type() {
    for mode in [
        &["--list", "--format", "terse"][..],
        &["--test-threads=1", "--format", "pretty"][..],
        &["--format", "pretty"][..],
    ] {
        let native = c8_native_arguments(mode).unwrap();
        let expected = mode.iter().copied().map(OsString::from).collect::<Vec<_>>();
        let parsed: Vec<OsString> = serde_json::from_value(native).unwrap();
        assert_eq!(parsed, expected);
        let mut fixture = Command::new("/usr/bin/true");
        fixture.args(&parsed);
        assert!(
            c8_bounded_observer::check_output(&mut fixture, "c8_native_argv_fixture")
                .unwrap()
                .status
                .success()
        );
        assert!(serde_json::from_value::<Vec<OsString>>(serde_json::json!(mode)).is_err());
    }
    assert_eq!(c8_native_arguments(&[]).unwrap(), serde_json::json!([]));
}

#[cfg(target_arch = "x86_64")]
fn c8_list(stdout: &[u8]) -> Option<BTreeMap<String, usize>> {
    let mut names = BTreeSet::new();
    for line in std::str::from_utf8(stdout).ok()?.lines() {
        let name = line.strip_suffix(": test")?;
        if name.is_empty()
            || name.len() > 300
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b':')
            || !names.insert(name.to_owned())
            || names.len() > 4096
        {
            return None;
        }
    }
    (!names.is_empty()).then(|| {
        names
            .into_iter()
            .enumerate()
            .map(|(n, name)| (name, n + 1))
            .collect()
    })
}

#[cfg(target_arch = "x86_64")]
fn c8_progress(prefix: &[u8], inventory: &BTreeMap<String, usize>, serial: bool) -> (usize, usize) {
    let mut ended = BTreeSet::new();
    let mut open = 0;
    let Ok(text) = std::str::from_utf8(prefix) else {
        return (0, 0);
    };
    for line in text.lines() {
        let Some((name, phase)) = line
            .strip_prefix("test ")
            .and_then(|line| line.split_once(" ... "))
        else {
            continue;
        };
        let Some(&ordinal) = inventory.get(name) else {
            continue;
        };
        if phase.is_empty() && serial {
            open = ordinal;
        } else if matches!(phase, "ok" | "FAILED" | "ignored") || phase.starts_with("ignored, ") {
            ended.insert(ordinal);
            if ordinal == open {
                open = 0;
            }
        }
    }
    (open, ended.len())
}

#[cfg(target_arch = "x86_64")]
#[derive(Debug)]
struct C8Leaf {
    receipt: (&'static str, u16),
    observer: &'static str,
    stdout_eof: bool,
    stderr_eof: bool,
    prefix: Vec<u8>,
    prefix_complete: bool,
    active_since: Option<(usize, Instant)>,
}

#[cfg(target_arch = "x86_64")]
pub(super) fn c8_repository_package(args: impl Iterator<Item = OsString>) -> Result<()> {
    use c8_bounded_observer::{Deadline, capture, check_output_until};
    let args = args.collect::<Vec<_>>();
    let [observer, cargo, target] = args.as_slice() else {
        anyhow::bail!("fixed package owner arguments");
    };
    let observer = Path::new(observer);
    let cargo = Path::new(cargo);
    let target = Path::new(target);
    let source = fs::canonicalize(".")?;
    let scratch = fs::canonicalize(env::var_os("RUNNER_TEMP").context("missing owned scratch")?)?;
    ensure!(
        observer.canonicalize()? == observer
            && cargo.canonicalize()? == cargo
            && observer.starts_with(&scratch)
            && !cargo.starts_with(&source)
            && target.canonicalize()? == target
            && target.starts_with(&scratch)
            && !scratch.starts_with(&source)
            && target.is_dir()
            && fs::symlink_metadata(observer)?.is_file(),
        "unbound package owner inputs"
    );
    let deadline = Deadline::after(Duration::from_secs(1800));
    let recheck = || -> Result<()> {
        for (args, expected) in [
            (
                &["rev-parse", "HEAD"][..],
                "92da48552dff5623130290ae73cbbfec94663e75",
            ),
            (
                &["rev-parse", "HEAD^{tree}"][..],
                "1750203b840bf028018753fe4241edd73fd972f3",
            ),
            (
                &[
                    "--no-optional-locks",
                    "status",
                    "--porcelain=v1",
                    "--untracked-files=all",
                ][..],
                "",
            ),
        ] {
            let r = check_output_until(
                Command::new("git").args(args),
                "c8_source",
                deadline.limit(Duration::from_secs(10)),
            )?;
            ensure!(
                std::str::from_utf8(&r.stdout)?.trim() == expected,
                "unbound C8 source"
            );
        }
        Ok(())
    };
    recheck()?;
    let workflow = env::var("GITHUB_WORKFLOW_SHA")?;
    let run: u64 = env::var("GITHUB_RUN_ID")?.parse()?;
    let attempt: u32 = env::var("GITHUB_RUN_ATTEMPT")?.parse()?;
    ensure!(
        workflow.len() == 40
            && workflow.bytes().all(|c| c.is_ascii_hexdigit())
            && run > 0
            && attempt == 1,
        "unbound native package job"
    );
    let mut command = Command::new(cargo);
    command
        .args([
            "test",
            "--locked",
            "--offline",
            "-p",
            "cockpit-repository",
            "--lib",
            "--no-run",
            "--message-format=json",
            "--jobs",
            "2",
        ])
        .env("CARGO_TARGET_DIR", target)
        .env("CARGO_NET_OFFLINE", "true")
        .env("RUSTFLAGS", "-D warnings");
    let compiled = capture(
        &mut command,
        "c8_package_build",
        deadline.limit(Duration::from_secs(1200)),
    )?;
    ensure!(compiled.status.success(), "C8 package compile nonzero");
    let mut selected = Vec::new();
    let mut finished = 0_u8;
    let src = source.join("crates/cockpit-repository/src/lib.rs");
    for line in std::str::from_utf8(&compiled.stdout)?.lines() {
        let row: Value = serde_json::from_str(line)?;
        if row["reason"] == "build-finished" && row["success"] == true {
            finished = finished.saturating_add(1);
        }
        if row["reason"] == "compiler-artifact"
            && row["profile"]["test"] == true
            && row["target"]["name"] == "cockpit_repository"
            && row["target"]["kind"] == serde_json::json!(["lib"])
            && row["target"]["src_path"].as_str().map(Path::new) == Some(src.as_path())
        {
            selected.push(row);
        }
    }
    let [row] = selected.as_slice() else {
        anyhow::bail!("C8 exact package artifact not unique");
    };
    ensure!(finished == 1, "C8 package terminal absent");
    let program = Path::new(
        row["executable"]
            .as_str()
            .context("missing package executable")?,
    );
    ensure!(
        program.canonicalize()? == program
            && program.starts_with(target)
            && fs::symlink_metadata(program)?.is_file(),
        "C8 artifact path not bound"
    );
    use sha2::{Digest, Sha256};
    let mut f = File::open(program)?;
    let mut head = [0u8; 16];
    f.read_exact(&mut head)?;
    ensure!(
        head[..8] == [0xcf, 0xfa, 0xed, 0xfe, 0x07, 0, 0, 0x01] && head[12..16] == [0x02, 0, 0, 0],
        "C8 package artifact is not native Intel Mach-O"
    );
    let mut digest = Sha256::new();
    digest.update(head);
    io::copy(&mut f, &mut digest)?;
    let binary = format!("{:x}", digest.finalize());
    let lock = format!("{:x}", Sha256::digest(fs::read(source.join("Cargo.lock"))?));
    let binding = serde_json::json!({"head":"92da48552dff5623130290ae73cbbfec94663e75",
        "tree":"1750203b840bf028018753fe4241edd73fd972f3", "scope":"package_default_features",
        "workflow":workflow,"run":run,"attempt":attempt,"cargo_lock_sha256":lock,
        "features":row["features"],"binary_sha256":binary});
    let candidate = format!("{:x}", Sha256::digest(serde_json::to_vec(&binding)?));
    let entry = serde_json::json!({"identity":{"package":"cockpit-repository","target":"cockpit_repository",
        "source":src},"program":program,"sha256":binary,"mode":{"kind":"native","arguments":[]}});
    let original = serde_json::json!({"parent":0,"candidate":candidate,"run":run,"attempt":attempt,"entries":[entry]});
    let plan = format!("{:x}", Sha256::digest(serde_json::to_vec(&original)?));
    recheck()?;
    println!(
        "mac_c8_package_owner scope=package_default_features cwd=package_root package=cockpit-repository target=cockpit_repository plan_sha256={plan} binary_sha256={binary} formal=false complete=false"
    );
    c8_observe_one(observer, &original, &entry, &plan, true)?;
    recheck()?;
    Ok(())
}

#[cfg(target_arch = "x86_64")]
pub(super) fn c8_observe_one(
    launcher: &Path,
    original: &Value,
    entry: &Value,
    plan_hash: &str,
    package_only: bool,
) -> Result<()> {
    use c8_bounded_observer::{ChildFailure, Deadline, capture_projected, check_output_until};
    let owner_deadline = Deadline::after(Duration::from_secs(380));
    let native = check_output_until(
        Command::new("/usr/sbin/sysctl").args(["-in", "sysctl.proc_translated"]),
        "c8_native_identity",
        owner_deadline.limit(Duration::from_secs(3)),
    )?;
    ensure!(
        matches!(std::str::from_utf8(&native.stdout)?.trim(), "" | "0"),
        "C8 filtered host is translated"
    );
    ensure!(
        launcher.canonicalize()? == launcher && fs::symlink_metadata(launcher)?.is_file(),
        "unbound C8 child observer"
    );
    let original_namespace = expect(original, "native")?;
    let exact_key = key(&entry["identity"])?;
    ensure!(
        (if package_only {
            original_namespace.len() == 1 && original_namespace.contains_key(&exact_key)
        } else {
            original_namespace.keys().nth(11) == Some(&exact_key)
        }) && exact_key.0 == "cockpit-repository"
            && exact_key.1 == "cockpit_repository",
        "C8 exact package/ordinal proof differs"
    );
    ensure!(
        entry["mode"]["arguments"]
            .as_array()
            .is_some_and(Vec::is_empty),
        "C8 original leaf arguments differ"
    );
    let source_root = fs::canonicalize(".")?;
    let package_root = source_root.join("crates/cockpit-repository");
    ensure!(
        package_root.canonicalize()? == package_root
            && Path::new(&exact_key.2) == package_root.join("src/lib.rs"),
        "C8 package cwd or source differs"
    );
    let program = entry["program"]
        .as_str()
        .context("missing exact C8 child")?;
    let run = |args: &[&str],
               seconds: u64,
               trace: Option<&BTreeMap<String, usize>>|
     -> Result<C8Leaf> {
        let mut entry = entry.clone();
        entry["mode"]["arguments"] = c8_native_arguments(args)?;
        let mut plan = original.clone();
        plan.as_object_mut()
            .context("unbound C8 original")?
            .remove("command");
        plan["parent"] = std::process::id().into();
        plan["entries"] = serde_json::json!([entry]);
        let expected = expect(&plan, "native")?;
        let temporary = tempfile::Builder::new()
            .prefix("cockpit-c8-leaf-")
            .tempdir_in("/tmp")?;
        let socket = temporary.path().join("s");
        let template = temporary.path().join("p");
        let listener = UnixListener::bind(&socket)?;
        listener.set_nonblocking(true)?;
        serde_json::to_writer(File::create_new(&template)?, &plan)?;
        let done = Arc::new(AtomicBool::new(false));
        let receiver_done = Arc::clone(&done);
        let receiver = thread::spawn(move || collect(listener, &receiver_done, 1));
        let mut command = Command::new(launcher);
        command
            .args(["native", program])
            .args(args)
            .current_dir(&package_root)
            .env("COCKPIT_MAC_CHILD_PLAN", template)
            .env("COCKPIT_MAC_CHILD_SOCKET", socket)
            .env("TMPDIR", temporary.path())
            .env_remove("RUST_TEST_THREADS");
        let mut prefix = Vec::new();
        let mut active_since = None;
        let (mut stdout_eof, mut stderr_eof, mut prefix_complete) = (false, false, true);
        let direct = capture_projected(
            &mut command,
            "c8_repository_leaf",
            owner_deadline.limit(Duration::from_secs(seconds)),
            |stdout, out, err| {
                (stdout_eof, stderr_eof) = (out, err);
                if stdout.len() > 512 * 1024 {
                    prefix_complete = false;
                } else if prefix_complete && stdout.len() >= prefix.len() {
                    let changed = stdout.len() != prefix.len();
                    prefix.extend_from_slice(&stdout[prefix.len()..]);
                    if changed && let Some(names) = trace {
                        let (ordinal, _) = c8_progress(&prefix, names, true);
                        if ordinal == 0 {
                            active_since = None;
                        } else if active_since.is_none_or(|(prior, _)| prior != ordinal) {
                            active_since = Some((ordinal, Instant::now()));
                        }
                    }
                }
            },
        );
        done.store(true, Ordering::Release);
        let rows = receiver
            .join()
            .map_err(|_| anyhow::anyhow!("C8 receiver did not join"))??;
        let receipt = if let [row] = rows.as_slice() {
            ensure!(
                verified_identity(&plan, "native", &expected, row)? == exact_key,
                "C8 observed identity differs"
            );
            match (row["code"].as_u64(), row["signal"].as_u64()) {
                (Some(code @ 0..=255), None) if row["signal"].is_null() => (
                    if code == 0 {
                        "exit_zero"
                    } else {
                        "exit_nonzero"
                    },
                    code as u16,
                ),
                (None, Some(signal @ 1..=31)) if row["code"].is_null() => ("signal", signal as u16),
                _ => anyhow::bail!("C8 terminal receipt differs"),
            }
        } else {
            ("unknown", 0)
        };
        let observer = match direct {
            Ok(output) => {
                if receipt.0 != "unknown" {
                    let expect = i32::from(receipt.1) + if receipt.0 == "signal" { 128 } else { 0 };
                    ensure!(
                        output.status.code() == Some(expect),
                        "C8 direct terminal differs from receipt"
                    );
                }
                "terminal"
            }
            Err(error)
                if error.downcast_ref::<ChildFailure>().is_some_and(|f| {
                    f.reason == "phase_deadline" && f.direct_reaped == Some(true)
                }) =>
            {
                "reaped_timeout"
            }
            _ => "unknown",
        };
        Ok(C8Leaf {
            receipt,
            observer,
            stdout_eof,
            stderr_eof,
            prefix,
            prefix_complete,
            active_since,
        })
    };
    let listing = run(&["--list", "--format", "terse"], 10, None)?;
    ensure!(
        listing.receipt == ("exit_zero", 0)
            && listing.observer == "terminal"
            && listing.stdout_eof
            && listing.stderr_eof
            && listing.prefix_complete,
        "C8 exact list receipt unavailable"
    );
    let inventory = c8_list(&listing.prefix).context("C8 exact case inventory unavailable")?;
    use sha2::{Digest, Sha256};
    let roster = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&inventory.keys().collect::<Vec<_>>())?)
    );
    if package_only {
        println!(
            "mac_c8_package_roster listed={} roster_sha256={roster} plan_sha256={plan_hash} formal=false complete=false",
            inventory.len()
        );
    }
    for (mode, args) in [
        ("serial", &["--test-threads=1", "--format", "pretty"][..]),
        ("default", &["--format", "pretty"][..]),
    ] {
        let record = run(args, 180, (mode == "serial").then_some(&inventory))?;
        let (active, completed) = if record.prefix_complete {
            c8_progress(&record.prefix, &inventory, mode == "serial")
        } else {
            (0, 0)
        };
        let family = inventory
            .iter()
            .find(|(_, number)| **number == active)
            .and_then(|(name, _)| name.split("::").next())
            .map_or("none", |family| match family {
                "archived_reopen" => "archived_reopen",
                "evidence_store" => "evidence_store",
                "governance" => "governance",
                "lifecycle" => "lifecycle",
                "repository_facade" => "repository_facade",
                "resource_lifecycle" => "resource_lifecycle",
                "review_ledger" => "review_ledger",
                _ => "other",
            });
        println!(
            "mac_c8_repository_case mode={mode} app={} value={} observer={} stdout_eof={} stderr_eof={} active={active} family={family} completed={completed} listed={} plan_sha256={plan_hash} formal=false complete=false",
            record.receipt.0,
            record.receipt.1,
            record.observer,
            record.stdout_eof,
            record.stderr_eof,
            inventory.len()
        );
        if package_only
            && mode == "serial"
            && let Some((ordinal, seen)) = record.active_since
            && ordinal == active
            && let Some((name, _)) = inventory.iter().find(|(_, number)| **number == ordinal)
        {
            let safe = name.len() <= 180
                && name.split("::").all(|part| {
                    !part.is_empty()
                        && part
                            .as_bytes()
                            .first()
                            .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
                        && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                });
            let leaf = name.rsplit("::").next().unwrap_or_default();
            let age = seen.elapsed().as_millis();
            let source_check = safe
                && check_output_until(
                    Command::new("git").args([
                        "grep",
                        "--quiet",
                        "--fixed-strings",
                        "-e",
                        &format!("fn {leaf}("),
                        "HEAD",
                        "--",
                        "crates/cockpit-repository/src",
                    ]),
                    "c8_test_id_scope",
                    owner_deadline.limit(Duration::from_secs(2)),
                )
                .is_ok();
            let case_sha = format!("{:x}", Sha256::digest(name.as_bytes()));
            let public = if source_check {
                name.as_str()
            } else {
                "unpublished"
            };
            println!(
                "mac_c8_package_case active={ordinal} test_id={public} test_id_sha256={case_sha} observed_age_ms={} roster_sha256={roster} plan_sha256={plan_hash} formal=false complete=false",
                age
            );
        }
        if record.observer != "terminal" || record.receipt.0 == "unknown" {
            break;
        }
    }
    Ok(())
}

#[cfg(all(test, target_arch = "x86_64"))]
#[test]
fn c8_projection_never_accepts_unknown_inventory_or_untrusted_case() {
    let listed = c8_list(b"alpha: test\nslow_beta: test\n").unwrap();
    assert_eq!(
        c8_progress(b"test alpha ... ok\ntest slow_beta ... ", &listed, true),
        (2, 1)
    );
    assert_eq!(
        c8_progress(b"test alpha ... ok\ntest slow_beta ... ", &listed, false),
        (0, 1)
    );
    assert_eq!(
        c8_progress(b"test /private/source ... ", &listed, true),
        (0, 0)
    );
    assert!(c8_list(b"alpha: test\nalpha: test\n").is_none());
    assert!(c8_list(b"alpha: benchmark\n").is_none());
}

pub(super) fn exec_after_handshake(mut args: impl Iterator<Item = OsString>) -> Result<i32> {
    let cargo = args.next().context("expected pinned Cargo executable")?;
    let mut go = [0];
    io::stdin().read_exact(&mut go)?;
    ensure!(go == [1], "invalid Mac Cargo launch handshake");
    Err(Command::new(cargo).args(args).exec().into())
}

pub(super) fn observe(args: impl Iterator<Item = OsString>) -> Result<i32> {
    observe_inner(args, &mut Phase::Plan, false)
}

fn observe_inner(
    mut args: impl Iterator<Item = OsString>,
    phase: &mut Phase,
    isolated_library_diagnostic: bool,
) -> Result<i32> {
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
    let checked = check(&plan, mode, &expected, &observed, phase);
    if let Err(error) = checked {
        if isolated_library_diagnostic
            && *phase == Phase::ObservedChildTerminal
            && exit != 0
            && direct.as_ref().is_some_and(|status| !status.success())
            && let Some(binding) = &pending
            && let Some(terminal) = diary_terminal(&plan, mode, &expected, &observed)
        {
            let marker = match terminal {
                DiaryTerminal::ExitNonzero(ordinal) => ("exit_nonzero", Some(ordinal)),
                DiaryTerminal::Signal(ordinal) => ("signal", Some(ordinal)),
                DiaryTerminal::Malformed => ("malformed", None),
            };
            if binding.diagnostic_terminal(marker.0, marker.1).is_ok() {
                *phase = Phase::DiaryWritten;
            }
        }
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
        Some(phase) => observe_inner(invoke.into_iter(), phase, true),
        None => observe(invoke.into_iter()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn diary_is_scoped_to_one_validated_library_rejection() {
        let plan = json!({"parent":3,"run":7,"attempt":1,"candidate":"candidate"});
        let identity =
            |package| json!({"package":package,"target":"library","source":"/sealed/lib.rs"});
        let observed = |package, code, signal| {
            json!({
                "parent":3,"run":7,"attempt":1,"candidate":"candidate","kind":"native",
                "identity":identity(package),"program_sha256":"p","code":code,"signal":signal
            })
        };
        let expected = BTreeMap::from([
            (key(&identity("a")).unwrap(), "p".into()),
            (key(&identity("b")).unwrap(), "p".into()),
        ]);
        let failed = observed("b", json!(101), Value::Null);
        let clean = observed("a", json!(0), Value::Null);
        let signaled = observed("b", Value::Null, json!(15));
        let malformed = observed("b", json!(0), json!(15));
        let projection = |rows: &[Value]| diary_terminal(&plan, "native", &expected, rows);
        assert_eq!(
            projection(std::slice::from_ref(&failed)),
            Some(DiaryTerminal::ExitNonzero(2))
        );
        assert_eq!(
            projection(&[clean.clone(), signaled]),
            Some(DiaryTerminal::Signal(2))
        );
        assert_eq!(
            projection(&[clean.clone(), malformed]),
            Some(DiaryTerminal::Malformed)
        );
        assert_eq!(projection(std::slice::from_ref(&clean)), None);
        assert_eq!(projection(&[failed.clone(), failed.clone()]), None);
        assert_eq!(
            projection(&[failed.clone(), observed("a", json!(1), Value::Null)]),
            None
        );
        for (field, value) in [
            ("run", json!(8)),
            ("attempt", json!(2)),
            ("parent", json!(4)),
            ("candidate", json!("foreign")),
            ("program_sha256", json!("foreign")),
            ("identity", identity("foreign")),
            ("kind", json!("rustdoc")),
        ] {
            let mut foreign = clean.clone();
            foreign[field] = value;
            assert_eq!(projection(&[failed.clone(), foreign]), None, "{field}");
        }
    }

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
                &[good.clone()],
                &mut Phase::Plan
            )
            .is_ok()
        );
        assert!(
            check(
                &plan,
                "native",
                &expected,
                &[good.clone(), good.clone()],
                &mut Phase::Plan
            )
            .is_err()
        );
        assert!(check(&plan, "native", &expected, &[], &mut Phase::Plan).is_err());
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
            assert!(check(&plan, "native", &expected, &[wrong], &mut Phase::Plan).is_err());
        }
    }
}
