use crate::native_gate_execution::mixed_governance_paired_gate as paired;
use anyhow::{Context, Result, ensure};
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

pub(super) fn warning_wrapped(
    id: &str,
    cargo: &str,
    args: Vec<String>,
) -> Result<(String, Vec<String>)> {
    if id != "v1_behavioral_corpus_pre_push" {
        return Ok((cargo.to_owned(), args));
    }
    ensure!(
        args == [
            "test",
            "--locked",
            "-p",
            "cockpit-core",
            "--test",
            "conformance"
        ],
        "v1 corpus requires the registered full conformance target"
    );
    let runtime = std::env::current_exe()?
        .into_os_string()
        .into_string()
        .ok()
        .context("v1 warning gate Runtime path is not UTF-8")?;
    let mut wrapped = ["__no-warnings", "--require-test-result", "--", cargo]
        .map(str::to_owned)
        .to_vec();
    wrapped.extend(args);
    wrapped.extend(["--".into(), "--test-threads=1".into()]);
    Ok((runtime, wrapped))
}

#[cfg(test)]
mod tests {
    use super::super::run_cargo_test_check_with_executable;
    use cockpit_verification::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};
    use std::ffi::{OsStr, OsString};

    #[test]
    fn v1_corpus_uses_the_exact_serial_warning_gate() {
        let id = "v1_behavioral_corpus_pre_push";
        let cargo = "/fixture/pinned-cargo";
        let args = [
            "test",
            "--locked",
            "-p",
            "cockpit-core",
            "--test",
            "conformance",
        ]
        .map(str::to_owned)
        .to_vec();
        let (runtime, wrapped) = super::warning_wrapped(id, cargo, args.clone()).unwrap();
        assert_eq!(
            std::path::PathBuf::from(runtime),
            std::env::current_exe().unwrap()
        );
        assert_eq!(
            wrapped,
            [
                "__no-warnings",
                "--require-test-result",
                "--",
                cargo,
                "test",
                "--locked",
                "-p",
                "cockpit-core",
                "--test",
                "conformance",
                "--",
                "--test-threads=1",
            ]
        );
        let mut changed = args.clone();
        changed.push("--no-run".into());
        assert!(super::warning_wrapped(id, cargo, changed).is_err());
        assert_eq!(
            super::warning_wrapped("unrelated", cargo, args.clone()).unwrap(),
            (cargo.into(), args)
        );
    }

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
