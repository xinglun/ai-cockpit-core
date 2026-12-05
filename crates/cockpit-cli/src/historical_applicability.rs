use crate::cognitive_benefit::{CASE_CONFIGURATION, applicability_archive_inputs};
use anyhow::Result;
use std::{path::Path, process::Command};

pub(crate) const COGNITIVE_COMMAND: &str = "__historical-cognitive-benefit";
const COGNITIVE_EVALUATION: &str = "cognitive-benefit";

pub(crate) fn registered_arguments(id: &str, command: &[String]) -> Option<Vec<String>> {
    let args = [COGNITIVE_COMMAND, "optional"];
    (id == "evaluation_cognitive_benefit"
        && command
            .iter()
            .map(String::as_str)
            .eq(REGISTERED_PREFIX.into_iter().chain(args)))
    .then(|| args.into_iter().map(str::to_owned).collect())
}

pub(crate) fn matches_frozen_optional_command(evaluation: &str, command: &[String]) -> bool {
    matches!(
        evaluation,
        "coordination-compatibility" | "evidence-stage-compatibility"
    ) && command
        .iter()
        .map(String::as_str)
        .eq(REGISTERED_PREFIX.into_iter().chain([
            "__historical-compatibility",
            evaluation,
            "optional",
        ]))
}

const REGISTERED_PREFIX: [&str; 10] = [
    "cargo",
    "run",
    "--locked",
    "--offline",
    "--quiet",
    "-p",
    "cockpit-cli",
    "--bin",
    "ai-cockpit",
    "--",
];

pub(crate) fn run_cognitive(arguments: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    use crate::reference_inventory_gate::{LegacyJsonSpacing, readable_input};
    use serde::Serialize;
    use serde_json::json;
    use std::io::Write;

    let arguments = arguments.collect::<Vec<_>>();
    let (mode, repo) = match arguments.as_slice() {
        [mode] => (mode, Path::new(".")),
        [mode, flag, repo] if flag == "--repo" => (mode, Path::new(repo)),
        _ => return 2,
    };
    let Some(mode @ ("optional" | "required")) = mode.to_str() else {
        return 2;
    };
    let repo = match repo.canonicalize() {
        Ok(repo) if repo.is_dir() => repo,
        _ => {
            eprintln!("historical evaluation requires a repository directory");
            return 1;
        }
    };
    let mut report = json!({
        "schemaVersion":1, "evaluation":COGNITIVE_EVALUATION, "mode":mode,
        "coverageClaimed":false,
    });
    let observe = || -> Result<(Vec<String>, usize), String> {
        let inputs = if readable_input(&repo, CASE_CONFIGURATION)? {
            applicability_archive_inputs(&repo).map_err(|error| format!("{error:#}"))?
        } else {
            vec![CASE_CONFIGURATION.to_owned()]
        };
        let count = inputs.len();
        let mut missing = Vec::new();
        for path in inputs {
            if !readable_input(&repo, &path)? {
                missing.push(path);
            }
        }
        Ok((missing, count))
    };
    let code = match observe() {
        Ok((missing, _)) if missing.is_empty() => {
            return match Command::new(repo.join("target/release/ai-cockpit"))
                .args(["audit", COGNITIVE_EVALUATION, "--repo", "."])
                .current_dir(&repo)
                .status()
            {
                Ok(status) => status.code().unwrap_or(1),
                Err(error) => {
                    eprintln!("strict {COGNITIVE_EVALUATION} evaluator could not start: {error}");
                    1
                }
            };
        }
        Ok((missing, count)) => {
            let unavailable = mode == "optional" && missing.len() == count;
            report["state"] = json!(if unavailable { "unavailable" } else { "failed" });
            report["reason"] = json!(if unavailable {
                "optional_historical_corpus_not_configured"
            } else {
                "historical_corpus_required_or_incomplete"
            });
            report["missingInputs"] = json!(missing);
            if unavailable { 3 } else { 1 }
        }
        Err(detail) => {
            report["state"] = json!("failed");
            report["reason"] = json!("historical_corpus_unreadable");
            report["detail"] = json!(detail);
            1
        }
    };
    let mut stdout = std::io::stdout().lock();
    if let Err(error) = report
        .serialize(&mut serde_json::Serializer::with_formatter(
            &mut stdout,
            LegacyJsonSpacing,
        ))
        .map_err(std::io::Error::other)
        .and_then(|()| writeln!(stdout))
    {
        eprintln!("{error}");
        return 1;
    }
    code
}
