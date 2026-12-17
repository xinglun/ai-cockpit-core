mod common;
mod staging;

use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use serde_json::{Value, json};
use std::{
    env,
    ffi::{OsStr, OsString},
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

fn required<'a>(value: &'a Value, name: &str) -> Result<&'a str> {
    value[name]
        .as_str()
        .context("missing exact diagnostic source field")
}

fn budget(key: &str, bound: u64) -> Result<u64> {
    let raw = env::var(key)?;
    let value: u64 = raw.parse()?;
    ensure!(
        value <= bound && raw == value.to_string(),
        "invalid reviewed diagnostic budget"
    );
    Ok(value)
}

struct Lane {
    scope: Value,
    source: PathBuf,
    controller: PathBuf,
    git: PathBuf,
    cargo: PathBuf,
    rustc: PathBuf,
    rustdoc: PathBuf,
    rustup: PathBuf,
    scratch: tempfile::TempDir,
    expires: u64,
    deadline: Instant,
}

const CAP: usize = 8 * 1024 * 1024;

impl Lane {
    fn path(&self, name: &str) -> PathBuf {
        self.scratch.path().join(name)
    }

    fn digest(file: &Path) -> Result<String> {
        ensure!(
            file.canonicalize()? == file && fs::symlink_metadata(file)?.is_file(),
            "Release diagnostic tool is not a canonical file"
        );
        Ok(cockpit_release::manifest::sha256_file(file)?)
    }

    fn command(&self, program: &Path, working: &Path) -> Result<Command> {
        let mut child = Command::new(program);
        child.env_clear().current_dir(working);
        let cargo_bin = self
            .cargo
            .parent()
            .context("native compiler directory missing")?;
        let git_bin = self.git.parent().context("native Git directory missing")?;
        let system = if cfg!(windows) {
            PathBuf::from(env::var_os("SystemRoot").context("Windows SystemRoot missing")?)
                .join("System32")
        } else {
            PathBuf::from("/usr/bin")
        };
        let mut path = vec![cargo_bin, git_bin, system.as_path()];
        if !cfg!(windows) {
            path.push(Path::new("/bin"));
        }
        child
            .env("PATH", env::join_paths(path)?)
            .env("HOME", self.path("home"))
            .env("CARGO_HOME", self.path("cargo-home"))
            .env("CARGO_NET_OFFLINE", "true")
            .env("CARGO_TARGET_DIR", self.path("target"))
            .env("TMPDIR", self.path("tmp"))
            .env("TMP", self.path("tmp"))
            .env("TEMP", self.path("tmp"))
            .env("RUSTC", &self.rustc)
            .env("RUSTFLAGS", "-D warnings");
        if cfg!(windows) {
            child.env("USERPROFILE", self.path("home"));
            for key in [
                "SystemRoot",
                "SystemDrive",
                "WINDIR",
                "INCLUDE",
                "LIB",
                "LIBPATH",
            ] {
                if let Some(value) = env::var_os(key) {
                    child.env(key, value);
                }
            }
        }
        Ok(child)
    }

    fn capture(&self, command: Command, phase: &str) -> Result<Vec<u8>> {
        let result = cockpit_agent::run_bounded_probe_until(command, self.deadline, CAP, CAP)
            .with_context(|| {
                format!("Release test-only phase {phase} did not reach its terminal")
            })?;
        if !result.status.success() {
            let captured = String::from_utf8_lossy(&result.stderr);
            if phase == "registered Release source tests" {
                let mut other = String::new();
                for line in captured.lines() {
                    if line.starts_with("release_tests_source_progress gate=") {
                        eprintln!("{line}");
                    } else {
                        other.push_str(line);
                        other.push('\n');
                    }
                }
                let tail = other.ceil_char_boundary(other.len().saturating_sub(12000));
                eprintln!("{}", &other[tail..]);
            } else {
                let end = captured.floor_char_boundary(captured.len().min(12000));
                eprintln!("{}", &captured[..end]);
            }
        }
        ensure!(
            result.status.success(),
            "Release test-only phase {phase} failed: {}",
            result.status
        );
        Ok(result.stdout)
    }

    fn observe(&self) -> Result<()> {
        let after = super::release::snapshot().map_err(anyhow::Error::msg)?;
        ensure!(
            self.scope == after && Instant::now() < self.deadline,
            "Release diagnostic source or cutoff changed"
        );
        Ok(())
    }

    fn native(&self, tools: &staging::Tools, target: &str) -> Result<Value> {
        let mut command = self.command(&tools.runtime, &self.source)?;
        command
            .args([
                "__repository-gate-execute",
                "--release-tests-native-local",
                "--native-all",
            ])
            .arg("--repo")
            .arg(&self.source)
            .args([
                "--base",
                required(&self.scope, "base")?,
                "--head",
                required(&self.scope, "head")?,
                "--tree",
                required(&self.scope, "tree")?,
                "--target",
                target,
                "--manifest-digest",
                required(&self.scope, "manifestDigest")?,
                "--lock-digest",
                required(&self.scope, "lockDigest")?,
            ])
            .arg("--git")
            .arg(&self.git)
            .args(["--git-sha256", &Self::digest(&self.git)?])
            .arg("--cargo")
            .arg(&self.cargo)
            .args([
                "--cargo-sha256",
                &Self::digest(&self.cargo)?,
                "--rustc-sha256",
                &Self::digest(&self.rustc)?,
            ])
            .arg("--cargo-home")
            .arg(self.path("cargo-home"))
            .arg("--scratch")
            .arg(self.scratch.path())
            .args(["--native-owner-deadline-unix", &self.expires.to_string()]);
        if cfg!(target_os = "linux") {
            let seconds = budget("RELEASE_TEST_LINUX_WORKSPACE_SECONDS", 2700)?;
            ensure!(seconds > 0, "missing approved Linux workspace envelope");
            command.args(["--workspace-suite-seconds", &seconds.to_string()]);
        } else {
            let seconds = budget("RELEASE_TEST_NATIVE_SUITE_SECONDS", 7200)?;
            ensure!(seconds > 0, "missing approved native suite envelope");
            let digests = tools
                .suite
                .iter()
                .map(|path| Self::digest(path))
                .collect::<Result<Vec<_>>>()?
                .join(",");
            command
                .arg("--suite-tool-dir")
                .arg(self.path("build").join("release"))
                .args([
                    "--suite-tool-digests",
                    &digests,
                    "--suite-budget-seconds",
                    &seconds.to_string(),
                ]);
            if cfg!(windows) {
                let workflow = self
                    .controller
                    .join(".github")
                    .join("workflows")
                    .join("ci.yml");
                command.arg("--windows-workflow").arg(&workflow).args([
                    "--windows-workflow-digest",
                    &Digest::sha256_bytes(&fs::read(workflow)?).to_string(),
                ]);
            } else {
                for key in ["GITHUB_WORKFLOW_SHA", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT"] {
                    command.env(
                        key,
                        env::var_os(key).context("missing actual Mac job identity")?,
                    );
                }
            }
        }
        let report: Value =
            serde_json::from_slice(&self.capture(command, "native Release Gate ledger")?)?;
        ensure!(
            report["kind"] == "release_tests_native_lane_component"
                && evidence_only(&report)
                && same_source(&self.scope, &report)
                && report["target"] == target
                && report["requiredNativeTestsObserved"] == true
                && report["observedNativeGates"]
                    .as_array()
                    .is_some_and(|rows| !rows.is_empty()),
            "native Release Gate ledger is not this exact observed lane"
        );
        Ok(report)
    }
}

fn same_source(scope: &Value, report: &Value) -> bool {
    ["base", "head", "tree", "manifestDigest", "lockDigest"]
        .into_iter()
        .all(|field| scope[field].is_string() && report[field] == scope[field])
}

fn evidence_only(report: &Value) -> bool {
    ["providerVerified", "complete", "formalAcceptance"]
        .into_iter()
        .all(|field| report[field] == false)
}

fn tool(key: &str) -> Result<PathBuf> {
    Ok(PathBuf::from(env::var_os(key).context("pinned tool path missing")?).canonicalize()?)
}

fn run() -> Result<Value> {
    let scope = super::release::snapshot().map_err(anyhow::Error::msg)?;
    let seconds = budget("RELEASE_TEST_JOB_MINUTES", 120)?
        .checked_mul(60)
        .context("missing owner time budget")?;
    ensure!(seconds != 0, "missing Release test diagnostic job budget");
    let start = Instant::now();
    let deadline = start
        .checked_add(Duration::from_secs(seconds))
        .context("invalid owner deadline")?;
    let expires = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_secs()
        .checked_add(seconds)
        .context("invalid owner expiry")?;
    let controller = crate::root("CONTROLLER_ROOT").map_err(anyhow::Error::msg)?;
    let source = crate::root("CANDIDATE_ROOT").map_err(anyhow::Error::msg)?;
    let runner = tool("RUNNER_TEMP")?;
    ensure!(
        !runner.starts_with(&source) && !runner.starts_with(&controller),
        "Release test scratch is inside a checkout"
    );
    let git = crate::executable("git")
        .map_err(anyhow::Error::msg)?
        .canonicalize()?;
    let cargo = tool("REVIEWED_NATIVE_CARGO")?;
    let rustc = tool("RUSTC")?;
    let rustdoc = tool("RUSTDOC")?;
    let rustup = tool("REVIEWED_NATIVE_RUSTUP_HOME")?;
    ensure!(
        cargo.starts_with(&rustup)
            && cargo.parent() == rustc.parent()
            && rustc.parent() == rustdoc.parent(),
        "the observed Release compilers do not share the pinned Rustup toolchain"
    );
    let pins = [
        Lane::digest(&git)?,
        Lane::digest(&cargo)?,
        Lane::digest(&rustc)?,
        Lane::digest(&rustdoc)?,
    ];
    let verify_pins = |lane: &Lane| -> Result<()> {
        for (path, before) in [
            (&lane.git, &pins[0]),
            (&lane.cargo, &pins[1]),
            (&lane.rustc, &pins[2]),
            (&lane.rustdoc, &pins[3]),
        ] {
            ensure!(
                Lane::digest(path)? == *before,
                "pinned native tool changed during Release test diagnostics"
            );
        }
        Ok(())
    };
    let scratch = tempfile::Builder::new()
        .prefix("release-tests-owned-")
        .tempdir_in(runner)?;
    let lane = Lane {
        scope,
        source,
        controller,
        git,
        cargo,
        rustc,
        rustdoc,
        rustup,
        scratch,
        expires,
        deadline,
    };
    for directory in ["home", "tmp", "cargo-home", "build", "target"] {
        fs::create_dir(lane.path(directory))?;
    }
    let target = required(&lane.scope, "target")?;
    let tools = staging::prepare(&lane, target)?;
    verify_pins(&lane)?;
    let staged_pins = tools.pins(target)?;
    lane.observe()?;
    let common = if target == "x86_64-unknown-linux-gnu" {
        Some(common::run(&lane, &tools)?)
    } else {
        None
    };
    ensure!(
        tools.pins(target)? == staged_pins,
        "Release test tool changed before native run"
    );
    let native = lane.native(&tools, target)?;
    lane.observe()?;
    verify_pins(&lane)?;
    ensure!(
        tools.pins(target)? == staged_pins,
        "Release test tool changed during native run"
    );
    Ok(json!({
        "schemaVersion":1, "kind":"release_tests_local_target_run", "identityClass":"observed_test_children",
        "providerVerified":false, "complete":false, "formalAcceptance":false,
        "source":lane.scope,"native":native,"common":common,
    }))
}

pub(crate) fn execute_release_tests_only() -> crate::Result<()> {
    match run() {
        Ok(record) => {
            println!("{record}");
            Ok(())
        }
        Err(error) => {
            eprintln!("Release test-only diagnostic stopped: {error:#}");
            Err("release_test_only_did_not_complete")
        }
    }
}

fn path_arg(path: &Path) -> OsString {
    path.as_os_str().to_owned()
}
fn args<const N: usize>(values: [&str; N]) -> Vec<OsString> {
    values
        .into_iter()
        .map(|value| OsStr::new(value).to_owned())
        .collect()
}
