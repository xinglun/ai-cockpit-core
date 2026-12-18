use anyhow::{Context, Result, anyhow, ensure};
use cockpit_core::Digest;
use cockpit_release::release_native_test_lane::NativeReleaseTestLane;
use cockpit_verification::{
    VerificationCommand, VerificationExecutionRecord, VerificationReusePolicy,
    gate_plan::{GatePlan, load_manifest, registered_full_release_native_gates},
    task_output_capture_paths,
};
use std::{ffi::OsString, fs, path::Path};

#[derive(Debug)]
struct RegisteredCargoGate {
    id: String,
    argv: Vec<String>,
}

#[derive(Debug)]
struct NativeReleaseTestRoles<'a> {
    lane: NativeReleaseTestLane,
    source: &'a str,
    source_tree: &'a str,
    route_digest: &'a str,
    manifest_digest: &'a str,
    cargo_gates: Vec<RegisteredCargoGate>,
    requires_existing_native_handler: Vec<RegisteredCargoGate>,
}

fn select_registered_native_cargo<'a>(
    lane: NativeReleaseTestLane,
    observed_source: &'a str,
    observed_tree: &'a str,
    observed_base: &str,
    committed_manifest: &[u8],
    route: &'a GatePlan,
) -> Result<NativeReleaseTestRoles<'a>> {
    ensure!(
        route.head_revision == observed_source
            && route.base_revision == observed_base
            && route.manifest_digest == Digest::sha256_bytes(committed_manifest).as_str(),
        "the native tests route is not bound to the committed source and manifest"
    );
    let manifest = load_manifest(committed_manifest).map_err(|error| anyhow!("{error:?}"))?;
    let native = registered_full_release_native_gates(&manifest, route, lane.os())
        .map_err(|error| anyhow!("{error:?}"))?;
    let mut cargo_gates = Vec::new();
    let mut requires_existing_native_handler = Vec::new();
    for gate in native {
        if is_registered_cargo_test(&gate.command) {
            cargo_gates.push(RegisteredCargoGate {
                id: gate.id.clone(),
                argv: gate.command.clone(),
            });
        } else {
            requires_existing_native_handler.push(RegisteredCargoGate {
                id: gate.id.clone(),
                argv: gate.command.clone(),
            });
        }
    }
    ensure!(
        !cargo_gates.is_empty(),
        "no actual registered Cargo test gate for this native target"
    );
    Ok(NativeReleaseTestRoles {
        lane,
        source: observed_source,
        source_tree: observed_tree,
        route_digest: &route.receipt_digest,
        manifest_digest: &route.manifest_digest,
        cargo_gates,
        requires_existing_native_handler,
    })
}

fn is_registered_cargo_test(argv: &[String]) -> bool {
    super::registered_test_environment::registered_cargo_test_shape(argv, false)
}

struct NativeTestScratch<'a> {
    root: &'a tempfile::TempDir,
    cargo: &'a Path,
    offline_cargo_home: &'a Path,
    pinned_path: &'a std::ffi::OsStr,
    deadline: std::time::Instant,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LocalCargoTestObservation {
    class: &'static str,
    source: String,
    source_tree: String,
    manifest_digest: String,
    full_release_route_digest: String,
    target: &'static str,
    gate_id: String,
    command_digest: String,
    stdout_sha256: String,
    stderr_sha256: String,
    elapsed_ms: u128,
    unmanaged_descendants_unproved: bool,
}

fn run_local_registered_cargo_gate(
    roles: &NativeReleaseTestRoles<'_>,
    checkout: &Path,
    id: &str,
    scratch: NativeTestScratch<'_>,
) -> Result<LocalCargoTestObservation> {
    ensure!(
        roles.lane.matches_current_process(),
        "native Rust host/arch/ABI mismatch"
    );
    let clippy_gate = roles
        .requires_existing_native_handler
        .iter()
        .find(|gate| gate.id == id && registered_native_clippy(roles.lane, gate));
    let strict_clippy = clippy_gate.is_some();
    let gate = roles
        .cargo_gates
        .iter()
        .find(|row| row.id == id)
        .or(clippy_gate)
        .context("registered gate requires a different native handler")?;
    let deadline = scratch.deadline;
    let checkout = checkout.canonicalize()?;
    ensure!(
        std::time::Instant::now() < deadline,
        "native test cutoff expired"
    );
    let root = scratch.root.path().canonicalize()?;
    let cargo = scratch.cargo.canonicalize()?;
    let cargo_home = scratch.offline_cargo_home.canonicalize()?;
    ensure!(
        !root.starts_with(&checkout)
            && !checkout.starts_with(&root)
            && !cargo.starts_with(&checkout)
            && !cargo_home.starts_with(&checkout)
            && fs::symlink_metadata(&cargo)?.is_file()
            && cargo_home.is_dir(),
        "native test toolchain, cache and scratch must be separated from source"
    );
    super::cargo_configuration::audit_cargo_home(&checkout, &cargo_home)?;
    super::cargo_configuration::audit_invocation_scope(&checkout, &root, &gate.argv)?;
    let private = tempfile::tempdir_in(&root)?;
    let home = private.path().join("home");
    let temp = private.path().join("tmp");
    let target = private.path().join("target");
    let output = private.path().join("capture");
    for child in [&home, &temp, &target, &output] {
        fs::create_dir(child)?;
    }

    let mut environment = if strict_clippy {
        let rustc = super::registered_test_environment::sibling_compiler(&cargo);
        let suffix = std::env::consts::EXE_SUFFIX;
        for binary in [
            cargo.with_file_name(format!("cargo-clippy{suffix}")),
            cargo.with_file_name(format!("clippy-driver{suffix}")),
            rustc.clone(),
        ] {
            ensure!(binary.is_file(), "pinned Clippy components are unavailable");
        }
        vec![("RUSTC".into(), rustc.into_os_string())]
    } else {
        let rustc = super::registered_test_environment::sibling_compiler(&cargo);
        let mut environment = super::registered_test_environment::for_cargo_tests(&gate.argv)?;
        environment.push(("RUSTC".into(), rustc.into_os_string()));
        environment
    };
    environment
        .extend(super::registered_test_environment::rule_publication_capture(&gate.id, &gate.argv));
    environment.retain(|(key, _)| key != "TMPDIR" && key != "PATH");
    environment.push(("PATH".into(), scratch.pinned_path.to_owned()));
    environment.extend([
        ("HOME".into(), home.as_os_str().to_owned()),
        ("USERPROFILE".into(), home.as_os_str().to_owned()),
        ("TMP".into(), temp.as_os_str().to_owned()),
        ("TEMP".into(), temp.as_os_str().to_owned()),
        ("TMPDIR".into(), temp.as_os_str().to_owned()),
        ("CARGO_TARGET_DIR".into(), target.as_os_str().to_owned()),
        ("CARGO_HOME".into(), cargo_home.as_os_str().to_owned()),
        ("CARGO_NET_OFFLINE".into(), OsString::from("true")),
        ("RUSTFLAGS".into(), OsString::from("-D warnings")),
    ]);
    #[cfg(windows)]
    for name in [
        "SystemRoot",
        "WINDIR",
        "SystemDrive",
        "INCLUDE",
        "LIB",
        "LIBPATH",
    ] {
        if let Some(value) = std::env::var_os(name) {
            environment.push((name.into(), value));
        }
    }

    let launch_started = std::time::Instant::now();
    let remaining = deadline
        .checked_duration_since(launch_started)
        .filter(|budget| !budget.is_zero())
        .context("native test cutoff expired before owned Cargo launch")?;
    let command = VerificationCommand::new(
        &gate.id,
        cargo.to_str().context("native Cargo path must be UTF-8")?,
        gate.argv[1..].to_vec(),
        VerificationReusePolicy::NeverReuse,
    )
    .with_current_dir(&checkout)
    .with_cleared_environment()
    .with_environment(environment)
    .with_nonreusable_timeout(remaining)
    .map_err(anyhow::Error::msg)?;
    let expected_command = command.command_digest();
    #[cfg(unix)]
    let receipt = super::run_supervised_command_until(command, &output, Some(deadline))?;
    #[cfg(not(unix))]
    let receipt = super::run_supervised_command(command, &output)?;
    #[cfg(target_os = "windows")]
    {
        let returned = receipt.execution_records.as_slice();
        let verified = if let [row] = returned {
            (row.node_id == gate.id && row.command_digest == expected_command).then_some(row)
        } else {
            None
        };
        let (spawned, observed, elapsed, exit, timeout, cleanup, capture) = verified.map_or_else(
            || {
                (
                    "unknown".to_owned(),
                    "unknown",
                    0,
                    "unknown".to_owned(),
                    "unknown".to_owned(),
                    "unknown",
                    "unknown",
                )
            },
            |row| {
                (
                    row.spawned.to_string(),
                    if row.passed {
                        "passed"
                    } else if row.exit_code.is_some_and(|code| code != 0) {
                        "child_nonzero"
                    } else {
                        "unknown"
                    },
                    row.elapsed_ms,
                    row.exit_code
                        .map_or_else(|| "unknown".to_owned(), |code| code.to_string()),
                    row.timed_out.to_string(),
                    if row.cleanup_uncertainty.is_some() {
                        "uncertain"
                    } else {
                        "not_reported"
                    },
                    if row
                        .task_output_capture
                        .as_ref()
                        .is_some_and(|capture| capture.complete)
                    {
                        "complete"
                    } else {
                        "incomplete"
                    },
                )
            },
        );
        eprintln!(
            "release_tests_windows_gate_child_v1 candidate={} tree={} target={} gate={} command={} spawned={spawned} observed={observed} elapsed_ms={elapsed} exit={exit} timeout={timeout} cleanup={cleanup} capture={capture} formal=false",
            roles.source,
            roles.source_tree,
            roles.lane.target(),
            gate.id,
            expected_command
        );
    }
    let record = require_owned_native_terminal(
        &receipt.execution_records,
        &gate.id,
        &expected_command,
        roles.lane.target(),
        launch_started.elapsed().as_millis(),
    )?;
    let capture = record
        .task_output_capture
        .as_ref()
        .filter(|capture| capture.complete)
        .context("native test output capture is incomplete")?;
    let (stdout, stderr) = task_output_capture_paths(&output, &gate.id);
    let stdout = super::read_capture(&stdout, &capture.stdout, capture.max_bytes)?;
    let stderr = super::read_capture(&stderr, &capture.stderr, capture.max_bytes)?;
    if strict_clippy {
        require_warning_free_output(&stdout, &stderr)?;
    } else {
        require_registered_test_output(gate, &stdout, &stderr)?;
    }
    ensure!(
        std::time::Instant::now() < deadline,
        "native test cutoff expired"
    );
    Ok(LocalCargoTestObservation {
        class: if strict_clippy {
            "local_registered_native_clippy_observation"
        } else {
            "local_registered_native_cargo_observation"
        },
        source: roles.source.to_owned(),
        source_tree: roles.source_tree.to_owned(),
        manifest_digest: roles.manifest_digest.to_owned(),
        full_release_route_digest: roles.route_digest.to_owned(),
        target: roles.lane.target(),
        gate_id: gate.id.clone(),
        command_digest: expected_command,
        stdout_sha256: capture.stdout.sha256.clone(),
        stderr_sha256: capture.stderr.sha256.clone(),
        elapsed_ms: record.elapsed_ms,
        unmanaged_descendants_unproved: record.unmanaged_descendants_unproved,
    })
}

#[cfg(target_os = "linux")]
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct LocalLinuxWorkspaceObservation<'a> {
    class: &'static str,
    source: &'a str,
    source_tree: &'a str,
    manifest_digest: &'a str,
    full_release_route_digest: &'a str,
    target: &'static str,
    workspace_report_sha256: String,
}

#[cfg(target_os = "linux")]
fn run_linux_owned_workspace<'a>(
    roles: &NativeReleaseTestRoles<'a>,
    checkout: &Path,
    private_scratch: &tempfile::TempDir,
    deadline: std::time::Instant,
    boundary_trace: Option<cockpit_verification::workspace_trace::WorkspaceTrace>,
) -> Result<LocalLinuxWorkspaceObservation<'a>> {
    use crate::workspace_package_runner as owner;
    ensure!(
        roles.lane.os() == "linux" && roles.lane.matches_current_process(),
        "Linux workspace ownership requires the exact native GNU lane"
    );
    ensure!(
        roles.requires_existing_native_handler.iter().any(|gate| {
            gate.id == owner::WORKSPACE_PACKAGE_GATE_ID
                && gate
                    .argv
                    .iter()
                    .map(String::as_str)
                    .eq(owner::WORKSPACE_PACKAGE_GATE_COMMAND)
        }),
        "the canonical native-owned workspace command is absent from the candidate manifest"
    );
    let checkout = checkout.canonicalize()?;
    let scratch = private_scratch.path().canonicalize()?;
    ensure!(
        !scratch.starts_with(&checkout) && !checkout.starts_with(&scratch),
        "Linux native workspace report requires separate private scratch"
    );
    ensure!(
        std::time::Instant::now() < deadline,
        "native test cutoff expired"
    );
    let capture = tempfile::tempdir_in(scratch)?;
    let report = owner::run_owned_complete_workspace(
        &checkout,
        &capture.path().join("workspace-coverage.json"),
        roles.source,
        deadline,
        Some(cockpit_verification::workflow_structure::ReleaseSourceWorkspaceProfile),
        boundary_trace,
    )?;
    ensure!(
        std::time::Instant::now() < deadline,
        "native test cutoff expired"
    );
    let digest = Digest::sha256_bytes(&report).to_string();
    capture.close()?;
    Ok(LocalLinuxWorkspaceObservation {
        class: "local_linux_owned_workspace_observation",
        source: roles.source,
        source_tree: roles.source_tree,
        manifest_digest: roles.manifest_digest,
        full_release_route_digest: roles.route_digest,
        target: roles.lane.target(),
        workspace_report_sha256: digest,
    })
}

fn registered_mac_workspace_precompile(roles: &NativeReleaseTestRoles<'_>) -> bool {
    roles.lane.os() == "macos"
        && roles
            .requires_existing_native_handler
            .iter()
            .any(is_canonical_native_clippy)
}

fn registered_native_clippy(lane: NativeReleaseTestLane, gate: &RegisteredCargoGate) -> bool {
    matches!(lane.os(), "linux" | "windows") && is_canonical_native_clippy(gate)
}

fn is_canonical_native_clippy(gate: &RegisteredCargoGate) -> bool {
    gate.id == "workspace_clippy"
        && gate.argv.iter().map(String::as_str).eq([
            "cargo",
            "clippy",
            "--locked",
            "--workspace",
            "--all-targets",
            "--all-features",
            "--",
            "-D",
            "warnings",
        ])
}

fn require_process_terminal(
    record: &VerificationExecutionRecord,
    gate: &str,
    expected: &str,
) -> Result<()> {
    ensure!(
        record.node_id == gate
            && record.command_digest == expected
            && record.spawned
            && record.passed
            && record.exit_code == Some(0)
            && !record.timed_out
            && record.termination_signal.is_none()
            && record.cleanup_uncertainty.is_none(),
        "native test process failed, timed out or lacks a matching owned terminal"
    );
    Ok(())
}

fn require_owned_native_terminal<'a>(
    records: &'a [VerificationExecutionRecord],
    gate: &str,
    expected: &str,
    target: &str,
    elapsed_ms: u128,
) -> Result<&'a VerificationExecutionRecord> {
    let [record] = records else {
        eprintln!(
            "release_tests_native_terminal_failure {}",
            native_terminal_count_failure(gate, target, elapsed_ms, records.len())
        );
        return Err(anyhow!(
            "native gate did not produce one owned process record"
        ));
    };
    if let Err(error) = require_process_terminal(record, gate, expected) {
        eprintln!(
            "release_tests_native_terminal_failure {}",
            native_terminal_failure(record, gate, expected, target, elapsed_ms)
        );
        return Err(error);
    }
    Ok(record)
}

fn native_terminal_count_failure(
    gate: &str,
    target: &str,
    elapsed_ms: u128,
    record_count: usize,
) -> serde_json::Value {
    serde_json::json!({
        "gate":native_failure_gate_label(gate),"target":target,
        "state":"owned_terminal_rejected","elapsedMs":elapsed_ms,
        "failedConditions":["wrong_owned_record_count"],"recordCount":record_count
    })
}

fn native_failure_gate_label(id: &str) -> &str {
    if !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    {
        id
    } else {
        "unprintable_gate_id"
    }
}

fn native_terminal_failure(
    record: &VerificationExecutionRecord,
    gate: &str,
    expected: &str,
    target: &str,
    elapsed_ms: u128,
) -> serde_json::Value {
    let mut conditions = Vec::new();
    if record.node_id != gate {
        conditions.push("node_id_mismatch");
    }
    if record.command_digest != expected {
        conditions.push("command_digest_mismatch");
    }
    let bound = conditions.is_empty();
    if bound {
        for (failed, condition) in [
            (!record.spawned, "not_spawned"),
            (!record.passed, "not_passed"),
            (record.exit_code != Some(0), "missing_or_nonzero_exit"),
            (record.timed_out, "timed_out"),
            (record.termination_signal.is_some(), "termination_signal"),
            (record.cleanup_uncertainty.is_some(), "cleanup_uncertain"),
        ] {
            if failed {
                conditions.push(condition);
            }
        }
    }
    serde_json::json!({
        "gate":native_failure_gate_label(gate),"target":target,"state":"owned_terminal_rejected",
        "elapsedMs":elapsed_ms,"receiptIdentityMatches":bound,"failedConditions":conditions,
        "spawned":bound.then_some(record.spawned),"passed":bound.then_some(record.passed),
        "exitCode":bound.then_some(record.exit_code).flatten(),
        "signal":bound.then_some(record.termination_signal).flatten(),
        "timedOut":bound.then_some(record.timed_out),
        "cleanupUncertain":bound.then_some(record.cleanup_uncertainty.is_some()),
        "captureComplete":bound.then(|| record.task_output_capture.as_ref().is_some_and(|capture| capture.complete)),
    })
}

fn require_registered_test_output(
    gate: &RegisteredCargoGate,
    stdout: &[u8],
    stderr: &[u8],
) -> Result<()> {
    let stdout = require_warning_free_output(stdout, stderr)?;
    crate::cargo_test_evidence::require_execution(&gate.id, &gate.argv, stdout)
        .map_err(|error| anyhow!("{error}"))
}

fn require_warning_free_output<'a>(stdout: &'a [u8], stderr: &[u8]) -> Result<&'a str> {
    let stdout = std::str::from_utf8(stdout)?;
    let stderr = std::str::from_utf8(stderr)?;
    ensure!(
        [stdout, stderr]
            .into_iter()
            .all(|text| crate::no_warnings::warning_diagnostics(text).is_empty()),
        "native test output contains warning or incomplete diagnostics"
    );
    Ok(stdout)
}

#[cfg(test)]
#[path = "release_test_only_tests.rs"]
mod tests;

mod local_entry;
pub(super) use local_entry::run;
