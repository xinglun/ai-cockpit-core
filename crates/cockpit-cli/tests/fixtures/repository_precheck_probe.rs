use std::env;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args_os().collect();
    let program = Path::new(&arguments[0])
        .file_name()
        .unwrap()
        .to_str()
        .unwrap();
    let args: Vec<_> = arguments[1..]
        .iter()
        .map(|arg| arg.to_str().unwrap())
        .collect();
    let repo = PathBuf::from(env::var_os("PRECHECK_PROBE_REPO").unwrap());
    let tool_source = PathBuf::from(env::var_os("PRECHECK_PROBE_SOURCE").unwrap());
    let root = repo.to_str().unwrap();
    let cwd = env::current_dir().unwrap();
    let phase = match (program, args.as_slice()) {
        (
            "cargo",
            [
                "run",
                "--locked",
                "--quiet",
                "-p",
                "cockpit-verification",
                "--bin",
                "cockpit-documentation-reader",
                "--",
                repository,
                "--budget-only",
            ],
        ) if *repository == root && cwd == tool_source => "budget",
        (
            "cargo",
            [
                "run",
                "--locked",
                "--quiet",
                "-p",
                "cockpit-verification",
                "--bin",
                "cockpit-action-runtime-policy",
                "--",
                repository,
            ],
        ) if *repository == root && cwd == tool_source => "pins",
        (
            "cargo",
            [
                "run",
                "--locked",
                "--quiet",
                "-p",
                "cockpit-cli",
                "--bin",
                "ai-cockpit",
                "--",
                "__workflow-source-facts",
                "--repo",
                repository,
                "full-shared-convergence",
            ],
        ) if *repository == root && cwd == repo => {
            if let Some(binary) = env::var_os("PRECHECK_PROBE_FULL_EXECUTABLE") {
                let status = std::process::Command::new(binary)
                    .args(&args[8..])
                    .status()
                    .unwrap();
                return ExitCode::from(status.code().unwrap_or(1) as u8);
            }
            "consumers"
        }
        (
            "cargo",
            [
                "test",
                "--locked",
                "--quiet",
                "-p",
                "cockpit-verification",
                "--lib",
                "resource_finalization_documents::tests::bounded_current_registration_is_accepted_but_historical_claim_is_not",
                "--",
                "--exact",
            ],
        ) if cwd == repo => "crlf",
        (
            "cargo",
            [
                "test",
                "--locked",
                "-p",
                "cockpit-verification",
                "--lib",
                "gate_plan::tests::canonical_candidate_checks_keep_their_local_coverage",
                "--",
                "--exact",
            ],
        ) if cwd == repo => "candidate",
        (
            "cargo",
            [
                "test",
                "--locked",
                "-p",
                "cockpit-cli",
                "--test",
                "windows_suite_aggregation",
                "--",
                "--test-threads=1",
            ],
        ) if cwd == repo => "windows",
        (
            "cargo",
            [
                "test",
                "--locked",
                "-p",
                "cockpit-cli",
                "--test",
                "impact_plan",
                "--",
                "--exact",
                "workflow_convergence_exercises_native_local_gate_reports",
                "--test-threads=1",
            ],
        ) if cwd == repo => "impact",
        (
            "cargo",
            [
                "run",
                "--locked",
                "--offline",
                "--quiet",
                "-p",
                "cockpit-cli",
                "--bin",
                "ai-cockpit",
                "--",
                "__workflow-source-facts",
                "--repo",
                repository,
                phase @ ("convergence" | "local-convergence"),
            ],
        ) if *repository == root && cwd == repo => match *phase {
            "convergence" => "cold-facts",
            _ => "cold-local-facts",
        },
        (
            "prebuilt runtime",
            [
                "__workflow-source-facts",
                "--repo",
                repository,
                phase @ ("convergence" | "local-convergence"),
            ],
        ) if *repository == root && cwd == repo => match *phase {
            "convergence" => "prebuilt-facts",
            _ => "prebuilt-local-facts",
        },
        _ => {
            eprintln!("unexpected probe invocation: {program} {args:?} at {cwd:?}");
            return ExitCode::from(24);
        }
    };
    let log = env::var_os("PRECHECK_PROBE_LOG").unwrap();
    writeln!(
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .unwrap(),
        "{phase}"
    )
    .unwrap();
    if env::var("PRECHECK_PROBE_FAIL").as_deref() == Ok(phase) {
        ExitCode::from(23)
    } else {
        if matches!(phase, "candidate" | "impact") {
            println!("running 1 test");
        }
        if phase == "candidate" {
            println!("test {} ... ok", args[5]);
        }
        if phase == "impact" {
            println!("test workflow_convergence_exercises_native_local_gate_reports ... ok");
        }
        if matches!(phase, "crlf" | "candidate" | "windows" | "impact") {
            println!(
                "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s"
            );
        }
        ExitCode::SUCCESS
    }
}
