use crate::cognitive_benefit::{CASE_CONFIGURATION, applicability_archive_inputs};
use anyhow::Result;
use std::{path::Path, process::Command};

pub(crate) const COGNITIVE_COMMAND: &str = "__historical-cognitive-benefit";
const COGNITIVE_EVALUATION: &str = "cognitive-benefit";
const AVAILABILITY_ONLY: &str = "--availability-only";
const CONFIGURED_WITHOUT_EVALUATION_REASON: &str =
    "configured_corpus_requires_authenticated_evaluator";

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

fn cognitive_missing_inputs(repo: &Path) -> Result<(Vec<String>, usize), String> {
    use crate::reference_inventory_gate::readable_input;
    let inputs = if readable_input(repo, CASE_CONFIGURATION)? {
        applicability_archive_inputs(repo).map_err(|error| format!("{error:#}"))?
    } else {
        vec![CASE_CONFIGURATION.to_owned()]
    };
    let count = inputs.len();
    let mut missing = Vec::new();
    for path in inputs {
        if !readable_input(repo, &path)? {
            missing.push(path);
        }
    }
    Ok((missing, count))
}

#[cfg(target_os = "linux")]
pub(crate) fn cognitive_availability_arguments(
    gate_id: &str,
    command: &[String],
    repo: &Path,
) -> Option<Vec<std::ffi::OsString>> {
    let registered = registered_arguments(gate_id, command)?;
    Some(
        registered
            .into_iter()
            .map(std::ffi::OsString::from)
            .chain([
                "--repo".into(),
                repo.as_os_str().to_owned(),
                AVAILABILITY_ONLY.into(),
            ])
            .collect(),
    )
}

fn cognitive_invocation(arguments: &[std::ffi::OsString]) -> Option<(&str, &Path, bool)> {
    let (mode, repo, availability_only) = match arguments {
        [mode] => (mode, Path::new("."), false),
        [mode, flag, repo] if flag == "--repo" => (mode, Path::new(repo), false),
        [mode, flag, repo, policy]
            if mode == "optional" && flag == "--repo" && policy == AVAILABILITY_ONLY =>
        {
            (mode, Path::new(repo), true)
        }
        _ => return None,
    };
    let mode @ ("optional" | "required") = mode.to_str()? else {
        return None;
    };
    Some((mode, repo, availability_only))
}

pub(crate) fn configured_without_evaluation() -> serde_json::Value {
    serde_json::json!({
        "schemaVersion":1, "evaluation":COGNITIVE_EVALUATION, "mode":"optional",
        "coverageClaimed":false, "state":"configured",
        "reason":CONFIGURED_WITHOUT_EVALUATION_REASON,
    })
}

pub(crate) fn run_cognitive(arguments: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    use crate::reference_inventory_gate::LegacyJsonSpacing;
    use serde::Serialize;
    use serde_json::json;
    use std::io::Write;

    let arguments = arguments.collect::<Vec<_>>();
    let Some((mode, repo, availability_only)) = cognitive_invocation(&arguments) else {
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
    let code = match cognitive_missing_inputs(&repo) {
        Ok((missing, _)) if missing.is_empty() && availability_only => {
            report = configured_without_evaluation();
            4
        }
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

#[cfg(all(test, target_os = "linux"))]
#[test]
fn cognitive_availability_command_never_admits_configured_evaluation() {
    let temp = tempfile::tempdir().unwrap();
    let command = REGISTERED_PREFIX
        .into_iter()
        .chain([COGNITIVE_COMMAND, "optional"])
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let args =
        cognitive_availability_arguments("evaluation_cognitive_benefit", &command, temp.path())
            .unwrap();
    assert!(args[4] == "--availability-only");
    assert!(args[3] == temp.path().as_os_str());
    assert!(cognitive_invocation(&args[1..]).unwrap().2);
    let mut required = args[1..].to_vec();
    required[0] = "required".into();
    assert!(cognitive_invocation(&required).is_none());
    assert!(!cognitive_invocation(&args[1..4]).unwrap().2);
}
