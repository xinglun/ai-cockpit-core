use super::LocalNativeRequest;
use anyhow::{Context, Result, ensure};
use cockpit_core::Digest;
use cockpit_release::release_native_test_lane::NativeReleaseTestLane;
use std::{
    env,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const MAC_TOOLS: &[&str] = &[
    "ci-workflow-tools",
    "cockpit-ci-build-warning-runner",
    "cockpit-macos-cargo-child-observer",
    "cockpit-macos-cargo-observation-plan",
    "cockpit-macos-rustdoc-population",
];
const WINDOWS_TOOLS: &[&str] = &[
    "cockpit-windows-suite-aggregate.exe",
    "cockpit-ci-build-warning-runner.exe",
];

pub(super) fn execute(
    request: &LocalNativeRequest,
    lane: NativeReleaseTestLane,
    scratch: &Path,
    owner: Option<Instant>,
) -> Result<serde_json::Value> {
    let mac = lane.os() == "macos";
    let names = match lane.os() {
        "macos" => MAC_TOOLS,
        "windows" => WINDOWS_TOOLS,
        _ => anyhow::bail!("this lane uses the registered Linux workspace Gate owner"),
    };
    let directory = request
        .suite_tool_dir
        .as_ref()
        .context("approved platform tool directory missing")?;
    ensure!(
        directory.is_absolute()
            && directory.canonicalize()? == *directory
            && !directory.starts_with(&request.repo)
            && !directory.starts_with(scratch),
        "platform suite needs the fixed independently staged controller tools"
    );
    let pins = request
        .suite_tool_digests
        .as_deref()
        .context("approved platform tool digests missing")?
        .split(',')
        .collect::<Vec<_>>();
    ensure!(pins.len() == names.len(), "wrong fixed platform tool tuple");
    let files = names
        .iter()
        .map(|name| directory.join(name))
        .collect::<Vec<_>>();
    let verify = || -> Result<()> {
        for (file, expected) in files.iter().zip(&pins) {
            ensure!(
                file.canonicalize()? == *file
                    && std::fs::symlink_metadata(file)?.is_file()
                    && cockpit_release::manifest::sha256_file(file)? == *expected,
                "fixed platform suite tool differs from the approved digest"
            );
        }
        Ok(())
    };
    verify()?;
    let seconds = request
        .suite_budget_seconds
        .context("reviewed platform suite deadline missing")?;
    let mut command = Command::new(&files[0]);
    let path = native_path(request)?;
    let home = scratch.join("home");
    std::fs::create_dir(&home)?;
    command
        .env_clear()
        .current_dir(&request.repo)
        .env("PATH", path)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("TMPDIR", scratch)
        .env("TMP", scratch)
        .env("TEMP", scratch)
        .env("CARGO_HOME", &request.cargo_home)
        .env("CARGO_NET_OFFLINE", "true")
        .env(
            "RUSTC",
            crate::native_gate_execution::registered_test_environment::sibling_compiler(
                &request.cargo,
            ),
        );
    if mac {
        ensure!(
            (1..=7200).contains(&seconds),
            "unreviewed Mac suite job timeout"
        );
        command
            .args([
                "mac-observe-native-test-only",
                &request.head,
                &request.tree,
                lane.target(),
            ])
            .env("GITHUB_WORKSPACE", &request.repo)
            .env("RUNNER_TEMP", scratch)
            .env("CI_MAC_CARGO", &request.cargo)
            .env("CI_MAC_WARNING_RUNNER", &files[1])
            .env("CI_MAC_CHILD_OBSERVER", &files[2])
            .env("CI_MAC_PLAN", &files[3])
            .env("CI_MAC_POPULATION", &files[4]);
        for key in ["GITHUB_WORKFLOW_SHA", "GITHUB_RUN_ID", "GITHUB_RUN_ATTEMPT"] {
            command.env(
                key,
                env::var_os(key).context("Mac phase requires an existing owned job scope")?,
            );
        }
    } else {
        let workflow = request
            .windows_workflow
            .as_ref()
            .context("reviewed Windows CI workflow binding missing")?;
        let expected = request
            .windows_workflow_digest
            .as_deref()
            .context("reviewed Windows workflow digest missing")?;
        ensure!(
            !workflow.starts_with(&request.repo),
            "Windows budget must come from the reviewed controller workflow"
        );
        let workflow_bytes = cockpit_cli::release_cargo_configuration::read_diagnostic_regular(
            workflow.parent().context("Windows workflow root missing")?,
            workflow,
            1024 * 1024,
        )?;
        ensure!(
            Digest::sha256_bytes(&workflow_bytes).as_str() == expected,
            "Windows workflow bytes changed from the reviewed budget source"
        );
        let approved =
            cockpit_verification::workflow_structure::windows_native_suite_budget_seconds(
                std::str::from_utf8(&workflow_bytes)?,
            )
            .map_err(|error| anyhow::anyhow!("{error:?}"))?;
        ensure!(
            seconds == approved,
            "Windows suite cutoff differs from the reviewed source"
        );
        command
            .arg("--observe-native-test-only")
            .arg(&request.repo)
            .arg(scratch)
            .args([
                request.head.as_str(),
                request.tree.as_str(),
                &seconds.to_string(),
            ]);
        for key in [
            "SystemRoot",
            "SystemDrive",
            "WINDIR",
            "INCLUDE",
            "LIB",
            "LIBPATH",
        ] {
            if let Some(value) = env::var_os(key) {
                command.env(key, value);
            }
        }
    };
    let deadline = super::phase_deadline(Duration::from_secs(seconds), owner)?;
    let maximum = usize::try_from(cockpit_verification::MAX_TASK_OUTPUT_CAPTURE_BYTES)?;
    let output = cockpit_agent::run_bounded_probe_until(command, deadline, maximum, maximum)?;
    if !mac
        && !output.status.success()
        && let Some(record) = output.status.code().and_then(
            cockpit_verification::workflow_structure::windows_native_checks::suite_failure::Failure::decode,
        )
        && let Some(line) = record.line()
    {
        eprintln!("{line}");
    }
    if !mac && let Some(rows) = bounded_fixture_probe_rows(&output.stderr) {
        for row in rows {
            eprintln!("{row}");
        }
    }
    ensure!(
        output.status.success(),
        "existing native suite owner failed its own validation"
    );
    let stdout = std::str::from_utf8(&output.stdout)?;
    let (component, terminal) = if mac {
        let expected = format!(
            "mac_native_test_only class=local_phase_observation candidate={} tree={} target={} phases=6 formal_receipt=false",
            request.head,
            request.tree,
            lane.target()
        );
        ensure!(
            stdout.lines().filter(|line| *line == expected).count() == 1,
            "missing or repeated Mac wrapper terminal"
        );
        ("mac_workspace", expected)
    } else {
        ensure!(
            request.head == "1443bdc88dc0d7e2875296882af9999e0deec337"
                && request.tree == "e06a8a157d9b8b83c19897b03cfe62aea168420f",
            "wrong exact Windows boundary candidate"
        );
        let expected = format!(
            "windows_composition_boundaries_test_only class=local_phase_observation candidate={} tree={} check=3 formal_receipt=false",
            request.head, request.tree
        );
        ensure!(
            stdout.lines().filter(|line| *line == expected).count() == 1,
            "missing or repeated scoped Windows boundary terminal"
        );
        ("windows_composition_boundaries", expected)
    };
    verify()?;
    Ok(serde_json::json!({
        "class": "local_existing_native_suite_observation",
        "suite": component,
        "terminalDigest": Digest::sha256_bytes(terminal.as_bytes()).as_str(),
        "stdoutDigest": Digest::sha256_bytes(&output.stdout).as_str(),
        "stderrDigest": Digest::sha256_bytes(&output.stderr).as_str(),
        "directExit": 0,
        "completeNativeGateLedger": false,
        "unmanagedDescendantsUnproved": mac,
    }))
}

pub(super) fn native_path(request: &LocalNativeRequest) -> Result<std::ffi::OsString> {
    let mut paths = vec![
        request
            .cargo
            .parent()
            .context("Cargo parent missing")?
            .to_path_buf(),
        request
            .git
            .parent()
            .context("Git parent missing")?
            .to_path_buf(),
    ];
    #[cfg(unix)]
    paths.extend([Path::new("/usr/bin").into(), Path::new("/bin").into()]);
    #[cfg(windows)]
    paths.push(super::windows_drive_path::canonical_exact(
        &std::path::PathBuf::from(env::var_os("SystemRoot").context("Windows SystemRoot missing")?)
            .join("System32"),
    )?);
    ensure!(
        paths
            .iter()
            .all(|path| path.is_absolute() && !path.starts_with(&request.repo)),
        "native suite path is not isolated from candidate sources"
    );
    for (name, approved) in [("cargo", &request.cargo), ("git", &request.git)] {
        let label = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let visible = paths.iter().find_map(|directory| {
            let file = directory.join(&label);
            file.is_file().then_some(file)
        });
        #[cfg(windows)]
        let visible = visible
            .as_deref()
            .map(super::windows_drive_path::canonical_exact)
            .transpose()?;
        ensure!(
            visible.as_ref() == Some(approved),
            "native suite executable search differs from the pinned tool: {name}"
        );
    }
    #[cfg(windows)]
    let paths = paths
        .iter()
        .map(|directory| super::windows_drive_path::path_for_search_directory(directory))
        .collect::<Result<Vec<_>>>()?;
    Ok(env::join_paths(paths)?)
}

fn bounded_fixture_probe_rows(stderr: &[u8]) -> Option<Vec<&str>> {
    let text = std::str::from_utf8(stderr).ok()?;
    if !text.ends_with('\n') {
        return None;
    }
    let mut keys = std::collections::BTreeSet::new();
    let mut result = Vec::new();
    for row in text.lines().filter(|row| {
        row.starts_with("windows_fixture_tool_v1 ") || row.starts_with("windows_git_probe_v1 ")
    }) {
        if row.len() > 176 || result.len() >= 11 {
            return None;
        }
        let key = if let Some(s) = row.strip_prefix("windows_fixture_tool_v1 tool=") {
            let (tool, state) = s.split_once(" state=")?;
            let okay = match tool {
                "true" | "false" => matches!(state, "not_found" | "found" | "unknown"),
                "rust_fixture" => matches!(state, "exit_zero_and_one" | "unknown"),
                "pinned_git_control" => matches!(state, "passed" | "failed" | "unknown"),
                _ => false,
            };
            if !okay {
                return None;
            }
            (tool, "")
        } else {
            let (phase, rest) = row
                .strip_prefix("windows_git_probe_v1 phase=")?
                .split_once(" state=")?;
            match (phase, rest) {
                ("locate" | "git_parent" | "tmp", "ok")
                | ("pinned_only" | "pinned_cwd", "enter") => (phase, rest),
                ("pinned_only" | "pinned_cwd", _) => {
                    let mut s = rest.strip_prefix("observed ")?.split(' ');
                    for key in ["spawned=", "passed=", "timeout=", "uncertain="] {
                        if !matches!(s.next()?.strip_prefix(key)?, "true" | "false") {
                            return None;
                        }
                    }
                    let value = s.next()?.strip_prefix("exit=")?;
                    if s.next().is_some()
                        || (value != "unknown" && value.parse::<i32>().ok()?.to_string() != value)
                    {
                        return None;
                    }
                    (phase, "observed")
                }
                _ => return None,
            }
        };
        if !keys.insert(key) {
            return None;
        }
        result.push(row);
    }
    (!result.is_empty()).then_some(result)
}
