use crate::native_gate_execution::mixed_governance_paired_gate as paired;
use anyhow::Result;
use std::{path::Path, time::Duration};

pub(super) fn run_specialized(
    id: &str,
    repository: &Path,
    cargo: &str,
    args: &[String],
    timeout: u64,
) -> Result<Option<()>> {
    let argv = std::iter::once("cargo".to_owned())
        .chain(args.iter().cloned())
        .collect::<Vec<_>>();
    let Some(profile) = paired::selected(id, &argv)? else {
        return Ok(None);
    };
    let capture = tempfile::tempdir()?;
    let capture_path = capture.path().canonicalize()?;
    let result = paired::run_until_with_cargo(
        profile,
        repository,
        &capture_path,
        Duration::from_secs(timeout),
        None,
        cargo,
    );
    if let Err(error) = result {
        if error
            .downcast_ref::<paired::PhaseStop>()
            .is_some_and(|stop| stop.cleanup_uncertain)
        {
            let _retained_capture = capture.keep();
        }
        return Err(error);
    }
    Ok(Some(()))
}

#[cfg(test)]
mod tests {
    use super::super::run_cargo_test_check_with_executable;
    use cockpit_verification::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};
    use std::ffi::{OsStr, OsString};

    #[test]
    fn candidate_preflight_rejects_paired_id_with_wrong_test_tuple_before_launch() {
        let root = tempfile::tempdir().unwrap();
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let gate = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "ci_hci_archive_native_output_paired")
            .unwrap();
        let mut args: Vec<_> = gate.command.iter().skip(1).map(OsString::from).collect();
        assert_eq!(args.pop().unwrap(), "--ignored");
        let error = run_cargo_test_check_with_executable(
            &gate.id,
            root.path(),
            OsStr::new("never-launch-a-mismatched-cargo"),
            args,
            1,
        )
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("same enrolled ID and exact test tuple"),
            "{error:#}"
        );
    }
}
