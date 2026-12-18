use std::{
    env,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

pub(crate) fn git_test_configuration() -> [(OsString, OsString); 2] {
    [
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        (
            "GIT_CONFIG_GLOBAL".into(),
            if cfg!(windows) { "NUL" } else { "/dev/null" }.into(),
        ),
    ]
}

pub(crate) fn for_cargo_tests(command: &[String]) -> io::Result<Vec<(OsString, OsString)>> {
    if !matches!(command, [cargo, test, ..] if cargo == "cargo" && test == "test") {
        return Ok(Vec::new());
    }
    let mut values = Vec::from(git_test_configuration());
    if cfg!(target_os = "macos") {
        values.push((
            "TMPDIR".into(),
            std::env::temp_dir().canonicalize()?.into_os_string(),
        ));
    }
    Ok(values)
}

pub(crate) fn rule_publication_capture(
    gate_id: &str,
    command: &[String],
) -> Option<(OsString, OsString)> {
    crate::cargo_test_evidence::rule_publication_requires_unix_evidence(gate_id, command)
        .then(|| ("RUST_TEST_NOCAPTURE".into(), "0".into()))
}

pub(crate) fn sibling_compiler(cargo: &Path) -> PathBuf {
    cargo.with_file_name(if cfg!(windows) { "rustc.exe" } else { "rustc" })
}

pub(crate) fn for_cargo_tests_with_executable(
    command: &[String],
    executable: &Path,
) -> io::Result<Vec<(OsString, OsString)>> {
    let mut values = for_cargo_tests(command)?;
    if values.is_empty() || !executable.is_absolute() {
        return Ok(values);
    }
    let rustc = sibling_compiler(executable);
    if !rustc.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "pinned Cargo needs a sibling Rust compiler for registered tests",
        ));
    }
    values.push(("PATH".into(), pinned_toolchain_path(executable)?));
    values.push(("RUSTC".into(), rustc.into_os_string()));
    Ok(values)
}

pub(crate) fn for_pinned_cargo_format(cargo: &Path) -> io::Result<Vec<(OsString, OsString)>> {
    if !cargo.is_absolute() {
        return Ok(Vec::new());
    }
    let suffix = std::env::consts::EXE_SUFFIX;
    let rustfmt = cargo.with_file_name(format!("rustfmt{suffix}"));
    let cargo_fmt = cargo.with_file_name(format!("cargo-fmt{suffix}"));
    if !rustfmt.is_file() || !cargo_fmt.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "pinned Cargo needs sibling cargo-fmt and rustfmt components for the format gate",
        ));
    }
    Ok(vec![
        ("PATH".into(), pinned_toolchain_path(cargo)?),
        ("RUSTFMT".into(), rustfmt.into_os_string()),
    ])
}

pub(super) fn pinned_toolchain_path(cargo: &Path) -> io::Result<OsString> {
    let inherited = env::var_os("PATH").unwrap_or_default();
    let bins = cargo.parent().expect("absolute Cargo file has a parent");
    env::join_paths(
        std::iter::once(bins.to_owned())
            .chain(env::split_paths(&inherited).filter(|part| !part.as_os_str().is_empty())),
    )
    .map_err(io::Error::other)
}

pub(super) fn registered_manifest_paths(argv: &[String]) -> anyhow::Result<Vec<&Path>> {
    let mut paths = Vec::new();
    let mut args = argv
        .iter()
        .map(String::as_str)
        .take_while(|arg| *arg != "--");
    while let Some(arg) = args.next() {
        let value = if arg == "--manifest-path" {
            Some(
                args.next()
                    .ok_or_else(|| anyhow::anyhow!("missing registered Cargo manifest path"))?,
            )
        } else {
            arg.strip_prefix("--manifest-path=")
        };
        if let Some(value) = value {
            let path = Path::new(value);
            anyhow::ensure!(
                paths.is_empty()
                    && !value.is_empty()
                    && !value.contains(['\\', ':'])
                    && !path.is_absolute()
                    && path
                        .components()
                        .all(|part| matches!(part, std::path::Component::Normal(_))),
                "registered Cargo argv requires one repository-relative manifest path"
            );
            paths.push(path);
        }
    }
    Ok(paths)
}

pub(crate) fn registered_cargo_test_shape(
    argv: &[String],
    environment_enforces_offline: bool,
) -> bool {
    if registered_manifest_paths(argv).is_err() {
        return false;
    }
    let split = argv
        .iter()
        .position(|value| value == "--")
        .unwrap_or(argv.len());
    argv.iter()
        .take(2)
        .map(String::as_str)
        .eq(["cargo", "test"])
        && argv[..split].iter().any(|arg| arg == "--locked")
        && (environment_enforces_offline || argv[..split].iter().any(|arg| arg == "--offline"))
        && !argv
            .iter()
            .any(|arg| matches!(arg.as_str(), "--no-run" | "--list"))
        && !argv[..split].iter().any(|arg| {
            let option = arg.split_once('=').map_or(arg.as_str(), |(flag, _)| flag);
            matches!(option, "--target" | "--target-dir" | "--config")
        })
        && crate::cargo_test_evidence::exact_selector_registered(argv)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn registered_manifest_argv_refuses_absolute_parent_foreign_and_duplicate_paths() {
        let command = |tail: &[&str]| {
            ["cargo", "test", "--locked", "--offline"]
                .into_iter()
                .chain(tail.iter().copied())
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        for input in [
            "--manifest-path=../Cargo.toml",
            "--manifest-path=/tmp/Cargo.toml",
            "--manifest-path=C:/outside/Cargo.toml",
            "--manifest-path=tests/../../Cargo.toml",
        ] {
            assert!(registered_manifest_paths(&command(&[input])).is_err());
        }
        assert!(
            registered_manifest_paths(&command(&[
                "--manifest-path",
                "Cargo.toml",
                "--manifest-path=tests/Cargo.toml",
            ]))
            .is_err()
        );
        assert_eq!(
            registered_manifest_paths(&command(&[
                "--manifest-path",
                "tests/ci/gate-plan-artifact/Cargo.toml",
            ]))
            .unwrap(),
            [Path::new("tests/ci/gate-plan-artifact/Cargo.toml")],
        );
    }

    #[test]
    fn only_registered_rule_publication_overrides_ambient_libtest_capture() {
        let manifest = cockpit_verification::gate_plan::load_manifest(
            cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
        )
        .unwrap();
        let gate = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "ci_hci_governance_rule_publication")
            .unwrap();
        assert_eq!(
            rule_publication_capture(&gate.id, &gate.command),
            Some(("RUST_TEST_NOCAPTURE".into(), "0".into())),
        );
        assert!(rule_publication_capture("other", &gate.command).is_none());
        for harness in ["--nocapture", "--show-output", "--ignored"] {
            let mut changed = gate.command.clone();
            changed.extend(["--".into(), harness.into()]);
            assert!(rule_publication_capture(&gate.id, &changed).is_none());
        }
    }

    #[test]
    fn each_rule_publication_capture_input_selects_the_existing_gate_incrementally() {
        use cockpit_verification::incremental_impact::{
            ChangeKind, ChangedPath, SelectionMode, select_manifest_development_gates,
        };
        let manifest = cockpit_verification::gate_plan::load_manifest(
            cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
        )
        .unwrap();
        let id = "ci_hci_governance_rule_publication";
        let inventory = manifest
            .gates
            .iter()
            .map(|gate| gate.id.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            inventory.iter().filter(|gate| gate.as_str() == id).count(),
            1
        );
        for path in [
            "crates/cockpit-cli/src/native_gate_execution.rs",
            "crates/cockpit-cli/src/native_gate_execution/registered_test_environment.rs",
            "crates/cockpit-cli/src/repository_gate_inventory/preflight.rs",
            "crates/cockpit-cli/tests/native_local_gate_dispatch/rule_publication_receipt.rs",
        ] {
            let selection = select_manifest_development_gates(
                &manifest,
                &inventory,
                &[ChangedPath {
                    path: path.into(),
                    kind: ChangeKind::Modified,
                }],
                false,
            );
            assert_eq!(selection.mode, SelectionMode::Incremental, "{path}");
            assert!(selection.gate_ids.iter().any(|gate| gate == id), "{path}");
        }
    }

    #[test]
    fn registered_cargo_tests_ignore_ambient_git_config_but_commands_do_not() {
        let temp = tempfile::tempdir().unwrap();
        let global = temp.path().join("test.gitconfig");
        std::fs::write(&global, "[filter \"fixture\"]\nrequired = true\n").unwrap();
        let observe = |values: Vec<(OsString, OsString)>| {
            Command::new("git")
                .args(["config", "--get", "filter.fixture.required"])
                .current_dir(temp.path())
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", &global)
                .env("GIT_CONFIG_COUNT", "0")
                .env("GIT_CONFIG_PARAMETERS", "")
                .envs(values)
                .output()
                .unwrap()
        };
        let values = for_cargo_tests(&["cargo".into(), "test".into()]).unwrap();
        assert!(
            !values
                .iter()
                .any(|(key, _)| { key == "GIT_CONFIG_COUNT" || key == "GIT_CONFIG_PARAMETERS" })
        );
        let clean = observe(values.clone());
        assert_eq!(clean.status.code(), Some(1));
        assert!(clean.stdout.is_empty() && clean.stderr.is_empty());
        let ordinary = for_cargo_tests(&["cargo".into(), "run".into()]).unwrap();
        assert!(ordinary.is_empty());
        let inherited = observe(ordinary);
        assert!(inherited.status.success());
        assert_eq!(inherited.stdout, b"true\n");
        let fixture_git = |arguments: &[&str]| {
            Command::new("git")
                .args(arguments)
                .current_dir(temp.path())
                .envs(git_test_configuration())
                .status()
                .unwrap()
        };
        assert!(fixture_git(&["init", "--quiet"]).success());
        assert!(fixture_git(&["config", "--local", "filter.fixture.required", "false"]).success());
        let local = observe(values.clone());
        assert!(local.status.success());
        assert_eq!(local.stdout, b"false\n");
        assert!(fixture_git(&["config", "--local", "filter.fixture.clean", "false"]).success());
        let local_guard = cockpit_git::with_read_only_observation(|| {
            cockpit_git::GitRepository::discover(temp.path())?
                .require_observation_without_project_helpers()
        });
        assert!(matches!(
            local_guard,
            Err(cockpit_git::GitError::Command(ref cause))
                if cause == "declared planning does not support Git filters"
        ));
        if cfg!(target_os = "macos") {
            let temp = values.iter().find(|(name, _)| name == "TMPDIR").unwrap();
            assert_eq!(
                Path::new(&temp.1),
                std::env::temp_dir().canonicalize().unwrap()
            );
        }
    }

    #[test]
    fn pinned_format_gate_requires_sibling_components() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let suffix = std::env::consts::EXE_SUFFIX;
        let cargo = root.join(format!("cargo{suffix}"));
        let rustfmt = root.join(format!("rustfmt{suffix}"));
        let cargo_fmt = root.join(format!("cargo-fmt{suffix}"));
        assert_eq!(
            for_pinned_cargo_format(&cargo).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
        std::fs::write(&rustfmt, []).unwrap();
        assert!(for_pinned_cargo_format(&cargo).is_err());
        std::fs::write(cargo_fmt, []).unwrap();
        let vars = for_pinned_cargo_format(&cargo).unwrap();
        assert_eq!(vars[0].0, "PATH");
        assert_eq!(
            env::split_paths(&vars[0].1).next().as_deref(),
            Some(root.as_path())
        );
        assert_eq!(vars[1], ("RUSTFMT".into(), rustfmt.into_os_string()));
    }

    #[test]
    fn pinned_registered_cargo_tests_bind_the_sibling_compiler() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().canonicalize().unwrap();
        let cargo = root.join(if cfg!(windows) { "cargo.exe" } else { "cargo" });
        let rustc = root.join(if cfg!(windows) { "rustc.exe" } else { "rustc" });
        let test = ["cargo".into(), "test".into()];
        assert!(for_cargo_tests_with_executable(&test, &cargo).is_err());
        std::fs::write(&rustc, []).unwrap();
        let values = for_cargo_tests_with_executable(&test, &cargo).unwrap();
        let path = &values.iter().find(|(key, _)| key == "PATH").unwrap().1;
        assert_eq!(
            env::split_paths(path).next().as_deref(),
            Some(root.as_path())
        );
        assert!(
            values
                .iter()
                .any(|(key, value)| key == "RUSTC" && value == rustc.as_os_str())
        );
        assert_eq!(
            for_cargo_tests_with_executable(&test, Path::new("cargo")).unwrap(),
            for_cargo_tests(&test).unwrap()
        );
        assert!(
            for_cargo_tests_with_executable(&["cargo".into(), "run".into()], &cargo)
                .unwrap()
                .is_empty()
        );
    }
}
