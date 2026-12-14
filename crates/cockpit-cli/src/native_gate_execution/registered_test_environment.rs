use std::{ffi::OsString, io};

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

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, process::Command};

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
}
