use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::io::Write;
use std::path::PathBuf;

const SCOPE: &str = "cheap tier only; the gates listed in notRun still run in the release workflow's source_quality job and are NOT claimed here";

#[derive(Deserialize)]
#[serde(
    tag = "operation",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Request {
    CandidateFinal {
        report_path: Option<PathBuf>,
        report: CandidateReport,
    },
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct CandidateReport {
    candidate: String,
    to_tag: String,
    gates: Vec<CandidateGate>,
    not_run: Vec<Value>,
    problems: Vec<String>,
    tag: CandidateTag,
    #[serde(flatten)]
    facts: Map<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct CandidateGate {
    id: String,
    result: GateResult,
    #[serde(flatten)]
    detail: Map<String, Value>,
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum GateResult {
    Passed,
    Failed,
    Skipped,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct CandidateTag {
    state: TagState,
    peeled_commit: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum TagState {
    Absent,
    Bound,
    Reserved,
}

pub(crate) fn finish(bytes: &[u8], terminal: &mut impl Write) -> Result<i32> {
    let Request::CandidateFinal {
        report_path,
        mut report,
    } = serde_json::from_slice(bytes).context("parse candidate report request")?;

    let failed = report
        .gates
        .iter()
        .filter(|gate| gate.result == GateResult::Failed)
        .map(|gate| gate.id.as_str())
        .collect::<Vec<_>>();
    let passed = failed.is_empty() && report.problems.is_empty();
    let verdict = if passed { "pass" } else { "fail" };
    report.facts.insert("verdict".into(), verdict.into());
    report.facts.insert("scope".into(), SCOPE.into());
    if let Some(path) = report_path {
        super::write_json_atomically(&path, &report).context("write candidate report")?;
    }

    let ran = report
        .gates
        .iter()
        .filter(|gate| gate.result != GateResult::Skipped)
        .count();
    let short_id = report.candidate.chars().take(12).collect::<String>();
    let tag_state = match report.tag.state {
        TagState::Absent => "absent",
        TagState::Bound => "bound",
        TagState::Reserved => "reserved",
    };
    writeln!(
        terminal,
        "candidate {short_id} tag {}: {tag_state}; gates run {ran}, failed {}, not run {}; verdict {verdict}",
        report.to_tag,
        failed.len(),
        report.not_run.len(),
    )?;
    for id in failed {
        writeln!(terminal, "  FAILED {id}")?;
    }
    for problem in &report.problems {
        writeln!(terminal, "  PROBLEM {problem}")?;
    }
    terminal.flush().context("flush candidate report summary")?;

    Ok(match (passed, &report.tag.state) {
        (true, _) => 0,
        (false, TagState::Reserved) => 3,
        (false, _) => 1,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reserved_candidate_preserves_the_exit_code_and_summary_without_a_file() {
        let request = json!({
            "operation": "candidate-final",
            "report": {
                "candidate": "0123456789abcdef",
                "toTag": "v9.9.9",
                "gates": [{"id": "workspace_format", "result": "passed"}],
                "notRun": [],
                "problems": ["tag is already reserved"],
                "tag": {"state": "reserved", "peeledCommit": "fedcba"}
            }
        });
        let mut terminal = Vec::new();
        let status = finish(&serde_json::to_vec(&request).unwrap(), &mut terminal).unwrap();
        assert_eq!(status, 3);
        assert_eq!(
            String::from_utf8(terminal).unwrap(),
            "candidate 0123456789ab tag v9.9.9: reserved; gates run 1, failed 0, not run 0; verdict fail\n  PROBLEM tag is already reserved\n"
        );
    }

    #[test]
    fn candidate_report_rejects_missing_gate_results_and_evidence_requests() {
        let mut request = json!({
            "operation": "candidate-final",
            "report": {
                "candidate": "0123456789abcdef",
                "toTag": "v9.9.9",
                "notRun": [],
                "problems": [],
                "tag": {"state": "absent", "peeledCommit": null}
            }
        });
        let mut terminal = Vec::new();
        let missing = finish(&serde_json::to_vec(&request).unwrap(), &mut terminal).unwrap_err();
        assert!(format!("{missing:#}").contains("missing field `gates`"));

        request["report"]["gates"] = json!([]);
        request["gateReceipt"] = json!(null);
        let evidence = finish(&serde_json::to_vec(&request).unwrap(), &mut terminal).unwrap_err();
        assert!(format!("{evidence:#}").contains("unknown field `gateReceipt`"));
        assert!(terminal.is_empty());
    }
}
