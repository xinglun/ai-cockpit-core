use std::{
    env,
    ffi::OsString,
    io,
    path::{Path, PathBuf},
};

pub(crate) fn for_cargo_tests(command: &[String]) -> io::Result<Vec<(OsString, OsString)>> {
    if !matches!(command, [cargo, test, ..] if cargo == "cargo" && test == "test") {
        return Ok(Vec::new());
    }
    let mut values = vec![
        ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        (
            "GIT_CONFIG_GLOBAL".into(),
            if cfg!(windows) { "NUL" } else { "/dev/null" }.into(),
        ),
    ];
    if cfg!(target_os = "macos") {
        values.push((
            "TMPDIR".into(),
            std::env::temp_dir().canonicalize()?.into_os_string(),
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
