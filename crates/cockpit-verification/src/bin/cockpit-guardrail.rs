//! `cockpit-guardrail <repository> [revision]` judges a committed candidate.
//! `cockpit-guardrail plan-digest <decision.json>` prints what a reviewer accepts.

use cockpit_verification::guardrail::{Decision, evaluate};
use std::process::{Command, ExitCode};
use std::time::{SystemTime, UNIX_EPOCH};

fn run(args: &[String]) -> Result<bool, String> {
    if let [command, path] = args
        && command == "plan-digest"
    {
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        let decision: Decision =
            serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
        println!("{}", decision.plan_digest()?);
        return Ok(true);
    }
    let [repository, rest @ ..] = args else {
        return Err("usage: cockpit-guardrail <repository> [revision]".into());
    };
    let git = |arguments: &[&str]| {
        let output = Command::new("git")
            .arg("--no-replace-objects")
            .arg("-C")
            .arg(repository)
            .args(arguments)
            .output()
            .map_err(|error| error.to_string())?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(format!(
                "git {}: {}",
                arguments.join(" "),
                String::from_utf8_lossy(&output.stderr).trim()
            ))
        }
    };
    let revision = rest.first().map_or("HEAD", String::as_str);
    let head = String::from_utf8(git(&["rev-parse", "--verify", revision])?)
        .map_err(|error| error.to_string())?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_secs();
    let report = evaluate(&git, head.trim(), now)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&report).map_err(|error| error.to_string())?
    );
    for violation in &report.violations {
        eprintln!("guardrail: {violation}");
    }
    Ok(report.violations.is_empty())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(error) => {
            eprintln!("cockpit-guardrail: {error}");
            ExitCode::from(2)
        }
    }
}
