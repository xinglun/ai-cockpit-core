use crate::cargo_test_evidence;
use crate::no_warnings::child_exit_code;
use cockpit_verification::gate_plan::read_bounded_gate_evidence;
use std::io::{self, Seek, Write};
use std::process::{Command, Stdio};

pub(crate) fn run(
    gate_id: &str,
    source: &str,
    purpose: &str,
    success_message: Option<&str>,
    command: &mut Command,
) -> i32 {
    run_with_output(
        gate_id,
        source,
        purpose,
        success_message,
        command,
        &mut io::stdout(),
    )
}

fn run_with_output(
    gate_id: &str,
    source: &str,
    purpose: &str,
    success_message: Option<&str>,
    command: &mut Command,
    output: &mut impl Write,
) -> i32 {
    let arguments = std::iter::once(command.get_program())
        .chain(command.get_args())
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect::<Vec<_>>();
    let environment =
        match crate::native_gate_execution::registered_test_environment::for_cargo_tests(&arguments)
        {
            Ok(environment) => environment,
            Err(error) => {
                eprintln!("could not bind Cargo test environment for {gate_id}: {error}");
                return 1;
            }
        };
    command.envs(environment);
    let (mut capture, writer) = match tempfile::tempfile().and_then(|file| {
        let writer = file.try_clone()?;
        Ok((file, writer))
    }) {
        Ok(capture) => capture,
        Err(error) => {
            eprintln!("could not capture Cargo test evidence for {gate_id}: {error}");
            return 1;
        }
    };
    let status = match command.stdout(Stdio::from(writer)).status() {
        Ok(status) => status,
        Err(error) => {
            eprintln!("could not start source precheck {purpose}: {error}");
            return if error.kind() == io::ErrorKind::NotFound {
                127
            } else {
                126
            };
        }
    };
    let stdout = match capture
        .rewind()
        .and_then(|()| read_bounded_gate_evidence(capture))
    {
        Ok(stdout) => stdout,
        Err(error) => {
            eprintln!("could not read complete Cargo test evidence for {gate_id}: {error}");
            return if status.success() {
                1
            } else {
                child_exit_code(&status)
            };
        }
    };
    if (success_message.is_none() || !status.success())
        && let Err(error) = forward(output, &stdout, gate_id)
    {
        return if status.success() {
            error
        } else {
            child_exit_code(&status)
        };
    }
    if !status.success() {
        return child_exit_code(&status);
    }
    let stdout = match std::str::from_utf8(&stdout) {
        Ok(stdout) => stdout,
        Err(error) => {
            eprintln!("Cargo test evidence for {gate_id} is not UTF-8: {error}");
            return 1;
        }
    };
    match cargo_test_evidence::require_execution(gate_id, &arguments, stdout) {
        Ok(()) => {
            if let Some(message) = success_message {
                println!("{message}");
            }
            0
        }
        Err(mut issue) => {
            if success_message.is_some() {
                let _ = forward(output, stdout.as_bytes(), gate_id);
            }
            issue.authority_source = format!(
                "tests/ci/repository_gate_manifest.json gate {gate_id}, its registered child Cargo command in {source}, and the complete captured Cargo stdout"
            );
            eprintln!("{issue}");
            1
        }
    }
}

fn forward(output: &mut impl Write, stdout: &[u8], gate_id: &str) -> Result<(), i32> {
    output.write_all(stdout).map_err(|error| {
        eprintln!("could not forward Cargo test evidence for {gate_id}: {error}");
        1
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapper_distinguishes_missing_exact_empty_suite_and_native_success() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path();
        std::fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"fixture_regression\"\nversion = \"0.1.0\"\nedition = \"2024\"\n[workspace]\n",
        ).unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::create_dir(root.join("tests")).unwrap();
        std::fs::write(root.join("src/lib.rs"), "").unwrap();
        std::fs::write(root.join("tests/empty.rs"), "pub fn untested() {}").unwrap();
        std::fs::write(
            root.join("tests/named.rs"),
            "#[test] fn chosen() { if cfg!(target_os = \"macos\") { let root = std::env::temp_dir(); assert_eq!(root, root.canonicalize().unwrap()); } }\n#[test] fn real_failure() { assert_eq!(false, true); }\n",
        )
        .unwrap();
        let run_case = |target, selector| {
            let mut command = Command::new("cargo");
            command
                .current_dir(root)
                .env("CARGO_TARGET_DIR", root.join("build"))
                .args(["test", "--offline", "--test", target]);
            if let Some(name) = selector {
                command.args(["--", name, "--exact"]);
            }
            let mut output = Vec::new();
            let code = run_with_output(
                "ci_quality_route_regression",
                "crates/cockpit-cli/src/repository_precheck.rs",
                "fixture test",
                None,
                &mut command,
                &mut output,
            );
            (code, String::from_utf8(output).unwrap())
        };
        let (missing, output) = run_case("named", Some("not_registered"));
        assert_eq!(missing, 1);
        assert!(output.contains("0 passed"));
        let (empty, output) = run_case("empty", None);
        assert_eq!(empty, 1);
        assert!(output.contains("0 passed"));
        let (passed, output) = run_case("named", Some("chosen"));
        assert_eq!(passed, 0);
        assert!(output.contains("test chosen ... ok"));
        let (failed, output) = run_case("named", Some("real_failure"));
        assert_eq!(failed, 101);
        assert!(output.contains("test real_failure ... FAILED"));
    }
}
