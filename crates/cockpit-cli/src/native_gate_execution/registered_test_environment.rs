use std::{
    env,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

pub(crate) use cockpit_verification::workflow_structure::isolated_git_config;

#[path = "../../../cockpit-verification/src/workflow_structure/test_temp_environment.rs"]
mod test_temp_environment;

pub(crate) fn for_cargo_tests(command: &[String]) -> io::Result<Vec<(OsString, OsString)>> {
    if !matches!(command, [cargo, test, ..] if cargo == "cargo" && test == "test") {
        return Ok(Vec::new());
    }
    cargo_test_environment()
}

pub(crate) fn cargo_test_environment() -> io::Result<Vec<(OsString, OsString)>> {
    let mut values = isolated_git_config().to_vec();
    if cfg!(target_os = "macos") {
        let hosted = env::var_os("GITHUB_ACTIONS").is_some_and(|value| value == "true");
        values.push((
            "TMPDIR".into(),
            test_temp_environment::mac_test_temp_root(hosted)?.into_os_string(),
        ));
    }
    Ok(values)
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
        ("CARGO".into(), cargo.as_os_str().to_os_string()),
    ])
}

fn pinned_toolchain_path(cargo: &Path) -> io::Result<OsString> {
    let inherited = env::var_os("PATH").unwrap_or_default();
    let bins = cargo.parent().expect("absolute Cargo file has a parent");
    env::join_paths(
        std::iter::once(bins.to_owned())
            .chain(env::split_paths(&inherited).filter(|part| !part.as_os_str().is_empty())),
    )
    .map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[cfg(target_os = "macos")]
    #[test]
    fn hosted_cargo_temp_uses_the_same_runner_root_and_fails_without_it() {
        let fixture = tempfile::tempdir().unwrap();
        let runner = fixture.path().join("runner");
        let ambient = fixture.path().join("ambient");
        std::fs::create_dir(&runner).unwrap();
        std::fs::create_dir(&ambient).unwrap();
        let alias = fixture.path().join("runner-alias");
        std::os::unix::fs::symlink(&runner, &alias).unwrap();
        let child = |runner_root: Option<&Path>, expected: &Path, should_succeed: bool| {
            let mut command = Command::new(std::env::current_exe().unwrap());
            command.args([
                "--exact",
                "native_gate_execution::registered_test_environment::tests::hosted_temp_child",
                "--ignored",
                "--nocapture",
            ]);
            command.env("GITHUB_ACTIONS", "true");
            command.env("TMPDIR", &ambient);
            command.env("COCKPIT_EXPECT_TEMP_ROOT", expected);
            command.env(
                "COCKPIT_EXPECT_TEMP_SUCCESS",
                if should_succeed { "1" } else { "0" },
            );
            if let Some(root) = runner_root {
                command.env("RUNNER_TEMP", root);
            } else {
                command.env_remove("RUNNER_TEMP");
            }
            let result = command.output().unwrap();
            assert!(result.status.success(), "{result:?}");
            assert!(
                String::from_utf8_lossy(&result.stdout).contains("1 passed"),
                "{result:?}"
            );
        };
        child(Some(&alias), &runner.canonicalize().unwrap(), true);
        child(None, &runner, false);
        child(Some(&fixture.path().join("missing")), &runner, false);
        let file = fixture.path().join("not-a-directory");
        std::fs::write(&file, b"file").unwrap();
        child(Some(&file), &runner, false);
        assert_eq!(std::fs::read_dir(&runner).unwrap().count(), 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "subprocess environment fixture"]
    fn hosted_temp_child() {
        let expected = std::env::var_os("COCKPIT_EXPECT_TEMP_ROOT").unwrap();
        let should_succeed = std::env::var_os("COCKPIT_EXPECT_TEMP_SUCCESS").unwrap() == "1";
        let observed = cargo_test_environment();
        if should_succeed {
            let values = observed.unwrap();
            let (_, path) = values.iter().find(|(key, _)| key == "TMPDIR").unwrap();
            assert_eq!(path, &expected);
        } else {
            assert!(observed.is_err());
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
        if cfg!(target_os = "macos") {
            let temp = values.iter().find(|(name, _)| name == "TMPDIR").unwrap();
            assert_eq!(
                Path::new(&temp.1),
                if env::var_os("GITHUB_ACTIONS").is_some_and(|value| value == "true") {
                    PathBuf::from(env::var_os("RUNNER_TEMP").unwrap())
                        .canonicalize()
                        .unwrap()
                } else {
                    std::env::temp_dir().canonicalize().unwrap()
                }
            );
        }
    }

    #[test]
    fn isolated_gate_git_config_ignores_ambient_filters_but_keeps_repository_filters() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("candidate");
        std::fs::create_dir(&repo).unwrap();
        let system = temp.path().join("system.gitconfig");
        let global = temp.path().join("global.gitconfig");
        std::fs::write(&system, "[filter \"system_fixture\"]\nrequired = true\n").unwrap();
        std::fs::write(&global, "[filter \"global_fixture\"]\nrequired = true\n").unwrap();
        let git = |args: &[&str], isolated: bool| {
            let mut command = Command::new("git");
            command
                .current_dir(&repo)
                .args(args)
                .env("GIT_CONFIG_NOSYSTEM", "0")
                .env("GIT_CONFIG_SYSTEM", &system)
                .env("GIT_CONFIG_GLOBAL", &global)
                .env("GIT_CONFIG_COUNT", "0")
                .env("GIT_CONFIG_PARAMETERS", "");
            if isolated {
                command.envs(isolated_git_config());
            }
            command.output().unwrap()
        };
        assert!(git(&["init", "-q"], true).status.success());
        assert!(
            git(
                &["config", "--local", "filter.repo_fixture.required", "true"],
                true
            )
            .status
            .success()
        );
        for key in [
            "filter.system_fixture.required",
            "filter.global_fixture.required",
        ] {
            assert!(git(&["config", "--get", key], false).status.success());
            assert_eq!(git(&["config", "--get", key], true).status.code(), Some(1));
        }
        let local = git(&["config", "--get", "filter.repo_fixture.required"], true);
        assert!(local.status.success());
        assert_eq!(
            std::str::from_utf8(&local.stdout)
                .unwrap()
                .trim_end_matches(['\r', '\n']),
            "true"
        );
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
        assert_eq!(vars[2], ("CARGO".into(), cargo.into_os_string()));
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
