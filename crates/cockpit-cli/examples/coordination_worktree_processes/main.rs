mod acceptance;
mod coordination_receipt;
mod current_interface_report;
mod interface_observation;
mod inventory_observation;
mod recovery_observation;

use cockpit_cli::cross_wi_acceptance::{
    DEPENDENT_PROCESSES, LINKED_WORKTREE_COUNT, SEPARATE_PROCESSES,
};
use coordination_receipt::ExpectedExecution;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;

fn checked(command: &mut Command) -> io::Result<Output> {
    let output = command
        .output()
        .map_err(|error| io::Error::new(error.kind(), format!("{command:?}: {error}")))?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "{command:?} exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(output)
}

fn git(root: &Path) -> Command {
    let mut command = Command::new("git");
    command.current_dir(root);
    command
}

fn prepare_worktrees(binary: &Path, fixture: &Path) -> io::Result<usize> {
    let root = fixture.join("root");
    for args in [
        &["init", "-q"][..],
        &["config", "user.email", "acceptance@example.invalid"],
        &["config", "user.name", "Acceptance"],
        &["add", "."],
        &["commit", "-qm", "initial"],
        &["branch", "-M", "main"],
    ] {
        checked(git(&root).args(args))?;
    }
    let origin = fixture.join("origin.git");
    checked(git(fixture).args(["init", "--bare", "-q"]).arg(&origin))?;
    checked(git(&root).args(["remote", "add", "origin"]).arg(&origin))?;
    checked(git(&root).args(["push", "-qu", "origin", "main"]))?;
    checked(git(&root).args(["remote", "set-head", "origin", "main"]))?;
    checked(Command::new(binary).args(["attach", "--repo"]).arg(&root))?;
    let worktrees: [PathBuf; LINKED_WORKTREE_COUNT] =
        ["wi-a", "wi-b", "wi-c"].map(|name| fixture.join(name));
    for (checkout, branch) in worktrees
        .iter()
        .zip(["codex/wi-a", "codex/wi-b", "codex/wi-c"])
    {
        checked(
            git(&root)
                .args(["worktree", "add", "-qb", branch])
                .arg(checkout)
                .arg("main"),
        )?;
    }
    for checkout in &worktrees {
        checked(git(checkout).args(["branch", "--set-upstream-to=origin/main"]))?;
    }
    for checkout in &worktrees {
        checked(
            Command::new(binary)
                .args(["attach", "--repo"])
                .arg(checkout),
        )?;
    }
    let inventory = checked(git(&root).args(["worktree", "list", "--porcelain", "-z"]))?;
    let fields = inventory.stdout.split(|byte| *byte == 0);
    let count = fields
        .clone()
        .filter(|field| field.starts_with(b"worktree "))
        .count();
    let mut branches: Vec<_> = fields
        .filter_map(|field| field.strip_prefix(b"branch refs/heads/"))
        .collect();
    branches.sort_unstable();
    if count != 4
        || branches
            != [
                b"codex/wi-a".as_slice(),
                b"codex/wi-b",
                b"codex/wi-c",
                b"main",
            ]
    {
        return Err(io::Error::other(
            "Git did not report main and the three expected linked worktrees",
        ));
    }
    Ok(count - 1)
}

fn start_work_items(binary: &Path, fixture: &Path) -> io::Result<()> {
    for (worktree, id) in [("wi-a", "WI-A"), ("wi-b", "WI-B"), ("wi-c", "WI-C")] {
        checked(
            Command::new(binary)
                .args(["start", "--deliverable", "repository_work", "--repo"])
                .arg(fixture.join(worktree))
                .args([
                    "--id",
                    id,
                    "--intent",
                    "process acceptance",
                    "--goal",
                    "bind coordination to observed repository facts",
                    "--scope",
                    ".ai/**,README.md",
                    "--out-of-scope",
                    "target/**",
                    "--authority",
                    "authorized",
                    "--acceptance",
                    "registration and composition identity are verified",
                ]),
        )?;
    }
    Ok(())
}

fn concurrent_inputs(binary: &Path, action: &str, inputs: &[(PathBuf, PathBuf)]) -> io::Result<()> {
    thread::scope(|scope| {
        let mut calls = Vec::with_capacity(inputs.len());
        for (root, input) in inputs {
            calls.push(thread::Builder::new().spawn_scoped(scope, move || {
                checked(
                    Command::new(binary)
                        .args(["work-item", "coordination", action, "--repo"])
                        .arg(root)
                        .arg("--input")
                        .arg(input),
                )
                .map(|_| ())
            })?);
        }
        for call in calls {
            call.join()
                .map_err(|_| io::Error::other("coordination observer thread panicked"))??;
        }
        Ok(())
    })
}

fn register_and_inspect(
    binary: &Path,
    fixture: &Path,
    event_id: &str,
) -> io::Result<serde_json::Value> {
    let registrations = ["a", "b", "c"].map(|suffix| {
        (
            fixture.join(format!("wi-{suffix}")),
            fixture.join(format!("registration-{suffix}.json")),
        )
    });
    concurrent_inputs(binary, "register", &registrations)?;
    let impact = (fixture.join("wi-a"), fixture.join("event.json"));
    concurrent_inputs(binary, "report-impact", &[impact.clone(), impact])?;
    inventory_observation::observe(
        binary,
        fixture,
        event_id,
        inventory_observation::Stage::Registered,
    )
    .map_err(io::Error::other)
}

fn dependent_result(
    binary: &Path,
    fixture: &Path,
    phase: &str,
    mut trace: Option<&mut acceptance::Trace>,
) -> io::Result<Vec<u8>> {
    if let Some(trace) = trace.as_deref_mut() {
        trace.next("first-composition-hash");
    }
    let digest = coordination_receipt::binary_digest(binary)?;
    if let Some(trace) = trace.as_deref_mut() {
        trace.next("first-composition-command");
    }
    let mut command = Command::new(binary);
    command
        .args(["work-item", "composition", "--repo"])
        .arg(fixture.join("wi-b"))
        .args(["--id", "WI-B", "--generation", "1", "--input"])
        .arg(fixture.join("composition.json"));
    let output = command
        .output()
        .map_err(|error| io::Error::new(error.kind(), format!("{phase}: {error}")))?;
    if !output.status.success() {
        if trace.is_some() {
            eprintln!(
                "COCKPIT_CROSS_WI_DETAIL:{}",
                coordination_receipt::diagnostic_failure_class(
                    &output.stdout,
                    &output.stderr,
                    false
                )
            );
        }
        return Err(io::Error::other(format!(
            "{phase}: composition child exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    if let Some(trace) = trace.as_deref_mut() {
        trace.next("first-composition-verify");
    }
    if let Err(error) = coordination_receipt::verify(
        &output.stdout,
        &digest,
        ExpectedExecution::Spawned(DEPENDENT_PROCESSES),
    ) {
        if trace.is_some() {
            eprintln!(
                "COCKPIT_CROSS_WI_DETAIL:{}",
                coordination_receipt::diagnostic_failure_class(
                    &output.stdout,
                    &output.stderr,
                    true
                )
            );
        }
        return Err(io::Error::new(error.kind(), format!("{phase}: {error}")));
    }
    Ok(output.stdout)
}

fn observe_recovered_composition(binary: &Path, fixture: &Path) -> io::Result<Vec<u8>> {
    let marker = fixture.join("environment-command-started");
    match std::fs::remove_file(&marker) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let raw = dependent_result(binary, fixture, "dependent_after_recovery", None)?;
    if !marker.try_exists()? {
        return Err(io::Error::other("post-recovery validation did not spawn"));
    }
    Ok(raw)
}

fn observe_unrelated_compositions(
    binary: &Path,
    fixture: &Path,
) -> io::Result<Vec<serde_json::Value>> {
    let mut observations = Vec::new();
    let digest = coordination_receipt::binary_digest(binary)?;
    let mut last_environment = None;
    for (phase, temporary, expected) in [
        (
            "unrelated_first",
            None,
            ExpectedExecution::Spawned(SEPARATE_PROCESSES),
        ),
        ("unrelated_reuse", None, ExpectedExecution::Reused),
        (
            "unrelated_environment_change",
            Some(fixture.join("composition-tmp-two")),
            ExpectedExecution::Spawned(SEPARATE_PROCESSES),
        ),
    ] {
        let mut command = Command::new(binary);
        command
            .args(["work-item", "composition", "--repo"])
            .arg(fixture.join("wi-c"))
            .args(["--id", "WI-C", "--generation", "1", "--input"])
            .arg(fixture.join("unrelated-composition.json"));
        if let Some(temporary) = &temporary {
            command.env("TMPDIR", temporary);
        }
        let observed = checked(&mut command)?;
        let environment = coordination_receipt::verify(&observed.stdout, &digest, expected)
            .map_err(|error| io::Error::new(error.kind(), format!("{phase}: {error}")))?;
        if temporary.is_some() && last_environment.as_ref() == Some(&environment) {
            return Err(io::Error::other(
                "changing TMPDIR did not change the observed environment digest",
            ));
        }
        last_environment = Some(environment);
        observations.push(serde_json::from_slice(&observed.stdout)?);
    }
    Ok(observations)
}

fn doctor(binary: &Path, repo: &Path) -> io::Result<serde_json::Value> {
    let output = Command::new(binary)
        .args(["agent", "doctor", "--repo"])
        .arg(repo)
        .arg("--json")
        .output()?;
    let report: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    if report.pointer("/manifest/state").and_then(|v| v.as_str()) != Some("valid")
        || !matches!(report["state"].as_str(), Some("VERIFIED" | "ATTACHED"))
        || !report["problems"].as_array().is_some_and(Vec::is_empty)
    {
        return Err(io::Error::other(format!(
            "invalid agent doctor observation: {report}"
        )));
    }
    let code = output.status.code();
    #[cfg(unix)]
    let code = {
        use std::os::unix::process::ExitStatusExt;
        code.or_else(|| output.status.signal().map(|signal| -signal))
    };
    let code =
        code.ok_or_else(|| io::Error::other("agent doctor has no observable exit status"))?;
    Ok(serde_json::json!({"report": report, "exitCode": code}))
}

fn amend_help(binary: &Path) -> io::Result<String> {
    let output = checked(Command::new(binary).args(["work-item", "amend", "--help"]))?;
    String::from_utf8(output.stdout)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn current_interface(binary: &Path, repo: &Path) -> io::Result<serde_json::Value> {
    let interface = interface_observation::read(binary, repo)?;
    let help = amend_help(binary)?;
    let doctor = doctor(binary, repo)?;
    let commands = checked(
        Command::new(binary)
            .args(["__coordination-cli-help-acceptance", "--binary"])
            .arg(binary),
    )?;
    let commands: serde_json::Value = serde_json::from_slice(&commands.stdout)?;
    current_interface_report::current(repo, &interface, &help, &doctor, &commands)
        .map_err(io::Error::other)
}

#[derive(clap::Parser)]
struct Options {
    #[arg(long)]
    binary: PathBuf,
}

fn main() -> anyhow::Result<()> {
    use clap::Parser;
    let binary = Options::parse().binary.canonicalize()?;
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let report = acceptance::run(&binary, &repository)?;
    let mut stdout = io::stdout().lock();
    serde_json::to_writer(&mut stdout, &report)?;
    writeln!(stdout)?;
    Ok(())
}
