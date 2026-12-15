use anyhow::{Context, Result};
use std::{env, ffi::OsStr, path::Path, process::Command};

const STRICT_FLAGS: [(&str, &str); 2] = [
    ("RUSTFLAGS", "-D warnings"),
    ("RUSTDOCFLAGS", "-D warnings"),
];
const ENCODED_OVERRIDES: [&str; 2] = ["CARGO_ENCODED_RUSTFLAGS", "CARGO_ENCODED_RUSTDOCFLAGS"];

fn apply(command: &mut Command) {
    command.envs(STRICT_FLAGS);
    for key in ENCODED_OVERRIDES {
        command.env_remove(key);
    }
}

fn matches_ordinary_ci() -> bool {
    STRICT_FLAGS
        .iter()
        .all(|(key, expected)| env::var_os(key).as_deref() == Some(OsStr::new(expected)))
        && ENCODED_OVERRIDES
            .iter()
            .all(|key| env::var_os(key).is_none())
}

pub(super) fn reenter_if_needed(
    root: &Path,
    base: &str,
    head: &str,
    cargo: &Path,
    diagnose_from: Option<&str>,
) -> Result<Option<i32>> {
    if matches_ordinary_ci() {
        return Ok(None);
    }
    let mut command =
        Command::new(env::current_exe().context("resolve candidate preflight Runtime")?);
    command
        .arg("__source-repository-prechecks")
        .arg("--repo")
        .arg(root)
        .args(["--candidate-base", base, "--expected-head", head])
        .arg("--candidate-cargo")
        .arg(cargo)
        .current_dir(root);
    if let Some(id) = diagnose_from {
        command.args(["--diagnose-from", id]);
    }
    apply(&mut command);
    let output = command
        .status()
        .context("run preflight with ordinary CI warning policy")?;
    Ok(Some(super::child_exit_code(&output)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn candidate_warning_policy_matches_hosted_and_rejects_real_compiler_warnings() {
        let workflow = include_str!("../../../../.github/workflows/ci.yml");
        assert!(workflow.contains(&format!(
            "\nenv:\n  {}: {}\n  {}: {}\n",
            STRICT_FLAGS[0].0, STRICT_FLAGS[0].1, STRICT_FLAGS[1].0, STRICT_FLAGS[1].1
        )));
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='warning-policy-fixture'\nversion='0.1.0'\nedition='2024'\n",
        )
        .unwrap();
        fs::write(
            root.join("Cargo.lock"),
            "version = 4\n\n[[package]]\nname = \"warning-policy-fixture\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(
            root.join("src/lib.rs"),
            "pub fn fixture() { let unused_fixture_value = 7; }\n",
        )
        .unwrap();
        let make = || {
            let mut cargo = Command::new(env!("CARGO"));
            cargo
                .current_dir(root)
                .args(["check", "--locked", "--offline", "--color", "never"])
                .env("CARGO_TERM_COLOR", "always")
                .env("CARGO_TARGET_DIR", root.join("target"))
                .env("CARGO_ENCODED_RUSTFLAGS", "-A\x1fwarnings")
                .env("CARGO_ENCODED_RUSTDOCFLAGS", "-A\x1fwarnings");
            cargo
        };
        assert!(make().output().unwrap().status.success());
        let mut strict = make();
        apply(&mut strict);
        let output = strict.output().unwrap();
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("error: unused variable: `unused_fixture_value`"),
            "{output:?}"
        );
    }
}
