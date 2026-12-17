use crate::{
    ObservedCommandResult, VerificationCommand, VerificationExecutionRecord,
    VerificationReusePolicy,
};
use std::path::Path;

pub struct OwnedDiagnosticOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

pub fn from_owned_test_child(
    command: &VerificationCommand,
    record: &VerificationExecutionRecord,
) -> Result<OwnedDiagnosticOutput, &'static str> {
    validate_owned_test_command(command)?;
    let explicit = record.command_result == Some(ObservedCommandResult::Succeeded);
    let verified_legacy_terminal =
        record.command_result.is_none() && matches!(std::env::consts::OS, "linux" | "windows");
    if record.node_id != command.id
        || record.command_digest != command.command_digest()
        || record.timeout_seconds != command.input_identity().timeout_seconds
        || !record.spawned
        || !record.passed
        || record.exit_code != Some(0)
        || !(explicit || verified_legacy_terminal)
        || record.termination_signal.is_some()
        || record.timed_out
        || record.cleanup_uncertainty.is_some()
        || record.unmanaged_descendants_unproved
        || record.stdout_truncated
        || record.stderr_truncated
    {
        return Err("diagnostic child terminal is not complete and owned");
    }
    let stdout = crate::receipt::decode_hex_bytes(&record.stdout_hex)
        .ok_or("invalid diagnostic stdout capture")?;
    let stderr = crate::receipt::decode_hex_bytes(&record.stderr_hex)
        .ok_or("invalid diagnostic stderr capture")?;
    if stdout.is_empty() {
        return Err("diagnostic child produced no terminal evidence");
    }
    Ok(OwnedDiagnosticOutput { stdout, stderr })
}

fn validate_owned_test_command(command: &VerificationCommand) -> Result<(), &'static str> {
    let program = Path::new(&command.program);
    let input = command.input_identity();
    if !matches!(std::env::consts::OS, "linux" | "windows")
        || !program.is_absolute()
        || !program.is_file()
        || command
            .current_dir
            .as_ref()
            .is_none_or(|path| !path.is_absolute() || !path.is_dir())
        || !input.clear_environment
        || (cfg!(unix) && !input.environment_complete)
        || !command.dependencies.is_empty()
        || !matches!(command.reuse_policy(), VerificationReusePolicy::NeverReuse)
    {
        return Err(
            "diagnostic terminal requires a pinned local platform and fresh isolated command",
        );
    }
    Ok(())
}

#[cfg(all(test, any(target_os = "linux", windows)))]
mod tests {
    use super::*;

    const TERMINAL: &str = "release-owned-native-test-terminal";
    const ENTRY: &str = "release_diagnostic_terminal::tests::owned_native_fixture_emit";

    #[test]
    #[ignore = "Spawned only by the real owned-native terminal regression"]
    fn owned_native_fixture_emit() {
        assert!(
            std::env::args()
                .skip(1)
                .eq(["--exact", ENTRY, "--ignored", "--nocapture"])
        );
        println!("\n{TERMINAL}");
    }

    fn pinned_local_fixture(directory: &Path) -> VerificationCommand {
        let executable = std::env::current_exe().unwrap().canonicalize().unwrap();
        let cargo_fixture = VerificationCommand::new(
            "local-native-case",
            executable.to_str().unwrap(),
            ["--exact", ENTRY, "--ignored", "--nocapture"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            VerificationReusePolicy::NeverReuse,
        )
        .with_current_dir(directory)
        .with_cleared_environment()
        .with_timeout_seconds(15);
        #[cfg(windows)]
        let cargo_fixture = cargo_fixture.with_environment(
            std::env::var_os("SystemRoot")
                .map(|value| (std::ffi::OsString::from("SystemRoot"), value))
                .into_iter()
                .collect(),
        );
        cargo_fixture
    }

    #[test]
    fn actual_fresh_owned_platform_child_reaches_legacy_success_and_keeps_unknown_red() {
        let directory = tempfile::tempdir().unwrap();
        let command = pinned_local_fixture(&directory.path().canonicalize().unwrap());

        #[cfg(target_os = "linux")]
        let receipt = {
            let supervisor = crate::VerificationSupervisorLaunch::test_harness(
                std::env::current_exe().unwrap(),
                vec![
                    "--exact".into(),
                    "tests::verifier_supervisor_worker_entry".into(),
                    "--nocapture".into(),
                ],
            );
            let start: crate::ProcessStartGate = std::sync::Arc::new(|_, spawn| spawn());
            crate::execute_bounded_with_process_observer_and_start_gate_supervised(
                vec![command.clone()],
                1,
                |_, _, _| Ok(()),
                start,
                supervisor,
            )
            .unwrap()
        };
        #[cfg(windows)]
        let receipt = crate::execute_bounded(vec![command.clone()], 1).unwrap();
        let [record] = receipt.execution_records.as_slice() else {
            panic!("expected one actual supervised child");
        };
        assert_eq!(record.command_result, None, "{record:?}");
        let output = from_owned_test_child(&command, record).unwrap();
        assert!(
            String::from_utf8(output.stdout)
                .unwrap()
                .lines()
                .any(|line| line == TERMINAL)
        );
        let mut unknown = record.clone();
        unknown.command_result = Some(ObservedCommandResult::Unknown);
        assert!(from_owned_test_child(&command, &unknown).is_err());

        let mut unscoped = command;
        unscoped.current_dir = None;
        let mut invalid = record.clone();
        invalid.command_digest = unscoped.command_digest();
        assert!(from_owned_test_child(&unscoped, &invalid).is_err());
    }

    #[test]
    fn owned_diagnostic_child_requires_exact_terminal_and_refuses_truncation_or_cross_command() {
        let directory = tempfile::tempdir().unwrap();
        let command = pinned_local_fixture(&directory.path().canonicalize().unwrap());
        let mut observed = VerificationExecutionRecord {
            node_id: command.id.clone(),
            command_digest: command.command_digest(),
            timeout_seconds: command.input_identity().timeout_seconds,
            deadline_ms: 900_000,
            spawned: true,
            passed: true,
            command_result: Some(ObservedCommandResult::Succeeded),
            unmanaged_descendants_unproved: false,
            cleanup_uncertainty: None,
            exit_code: Some(0),
            termination_signal: None,
            stdout_hex: crate::command_plan::encode_hex(b"fixed native phase terminal"),
            stderr_hex: String::new(),
            stdout_truncated: false,
            stderr_truncated: false,
            timed_out: false,
            elapsed_ms: 1,
            task_output_capture: None,
        };
        assert!(from_owned_test_child(&command, &observed).is_ok());
        observed.stdout_truncated = true;
        assert!(from_owned_test_child(&command, &observed).is_err());
        observed.stdout_truncated = false;
        observed.unmanaged_descendants_unproved = true;
        assert!(from_owned_test_child(&command, &observed).is_err());
        observed.unmanaged_descendants_unproved = false;
        observed.command_result = Some(ObservedCommandResult::Unknown);
        assert!(from_owned_test_child(&command, &observed).is_err());
        observed.command_result = Some(ObservedCommandResult::Succeeded);
        observed.command_digest = "earlier invocation".into();
        assert!(from_owned_test_child(&command, &observed).is_err());
        observed.command_digest = command.command_digest();
        observed.stdout_hex = "0".to_owned();
        assert!(matches!(
            from_owned_test_child(&command, &observed),
            Err("invalid diagnostic stdout capture")
        ));
        observed.stdout_hex = "00".to_owned();
        observed.stderr_hex = "xz".to_owned();
        assert!(matches!(
            from_owned_test_child(&command, &observed),
            Err("invalid diagnostic stderr capture")
        ));
    }
}
