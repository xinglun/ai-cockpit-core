#![cfg(unix)]
#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

#[path = "support/native_fixture.rs"]
mod native_fixture;

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn fake_runtime(scratch: &Path) -> PathBuf {
    native_fixture::compile_with_json(
        scratch,
        "synthetic runtime",
        include_str!("support/hosted_runtime_fixture.rs"),
    )
}

fn invoke(
    operation: &str,
    runtime: &Path,
    repository: &Path,
    (stdout, stderr): (&Path, &Path),
    log: &Path,
    exit: i32,
    options: &[&str],
) -> Output {
    Command::new(crate::stable_fixture_cli::path())
        .arg("__hosted-runtime-command")
        .arg(operation)
        .arg(runtime)
        .arg(repository)
        .arg("WI-SYNTH")
        .arg(stdout)
        .arg(stderr)
        .args(options)
        .env("FAKE_RUNTIME_LOG", log)
        .env("FAKE_RUNTIME_EXIT", exit.to_string())
        .output()
        .unwrap()
}

#[test]
fn synthetic_runtime_commands_preserve_arguments_streams_and_failure_status() {
    let scratch = tempfile::tempdir().unwrap();
    let repository = scratch.path().join("synthetic repository");
    fs::create_dir_all(&repository).unwrap();
    let runtime = fake_runtime(scratch.path());
    let contract = scratch.path().join("synthetic contract.json");
    let caller = scratch.path().join("synthetic caller.json");
    fs::write(&contract, "{}\n").unwrap();
    fs::write(&caller, "{}\n").unwrap();

    let cases = [
        (
            "status",
            vec![
                "work-item",
                "status",
                "--repo",
                "<repo>",
                "--id",
                "WI-SYNTH",
                "--json",
            ],
            vec![],
        ),
        (
            "validate",
            vec![
                "work-item",
                "validate",
                "--repo",
                "<repo>",
                "--id",
                "WI-SYNTH",
                "--json",
            ],
            vec![],
        ),
        (
            "preflight",
            vec![
                "preflight",
                "--repo",
                "<repo>",
                "--contract",
                "<contract>",
                "--task-caller",
                "<caller>",
            ],
            vec!["--contract", "<contract>", "--task-caller", "<caller>"],
        ),
        (
            "verify",
            vec![
                "verify",
                "--repo",
                "<repo>",
                "--work-item",
                "WI-SYNTH",
                "--workers",
                "1",
                "--timeout-seconds",
                "321",
                "--task-caller",
                "<caller>",
            ],
            vec!["--timeout-seconds", "321", "--task-caller", "<caller>"],
        ),
    ];
    for (index, (operation, expected, options)) in cases.into_iter().enumerate() {
        let stdout = scratch.path().join(format!("stdout-{index}"));
        let stderr = scratch.path().join(format!("stderr-{index}"));
        let log = scratch.path().join(format!("invocation-{index}.json"));
        let expanded_options = options
            .iter()
            .map(|option| match *option {
                "<contract>" => contract.to_str().unwrap(),
                "<caller>" => caller.to_str().unwrap(),
                value => value,
            })
            .collect::<Vec<_>>();
        let result = invoke(
            operation,
            &runtime,
            &repository,
            (&stdout, &stderr),
            &log,
            0,
            &expanded_options,
        );
        assert_eq!(result.status.code(), Some(0), "{operation}: {result:?}");
        assert_eq!(fs::read_to_string(&stdout).unwrap(), "synthetic stdout\n");
        assert_eq!(fs::read_to_string(&stderr).unwrap(), "synthetic stderr\n");

        let actual: Vec<String> = serde_json::from_slice(&fs::read(&log).unwrap()).unwrap();
        let expected = expected
            .iter()
            .map(|argument| match *argument {
                "<repo>" => repository.to_str().unwrap(),
                "<contract>" => contract.to_str().unwrap(),
                "<caller>" => caller.to_str().unwrap(),
                value => value,
            })
            .map(str::to_owned)
            .collect::<Vec<_>>();
        assert_eq!(actual, expected, "{operation}");
    }

    let stdout = scratch.path().join("failed-stdout");
    let stderr = scratch.path().join("failed-stderr");
    let log = scratch.path().join("failed-invocation.json");
    let failed = invoke(
        "verify",
        &runtime,
        &repository,
        (&stdout, &stderr),
        &log,
        23,
        &["--timeout-seconds", "321"],
    );
    assert_eq!(failed.status.code(), Some(23), "{failed:?}");
    assert_eq!(fs::read_to_string(&stdout).unwrap(), "synthetic stdout\n");
    assert_eq!(fs::read_to_string(&stderr).unwrap(), "synthetic stderr\n");
}
