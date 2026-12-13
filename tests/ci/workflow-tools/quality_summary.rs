use std::{env, fs::OpenOptions, io::Write};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Observed {
    Success,
    Failure,
    Skipped,
    Cancelled,
    Unknown,
}

impl Observed {
    fn from_provider(value: &str) -> Self {
        match value {
            "success" => Self::Success,
            "failure" => Self::Failure,
            "skipped" => Self::Skipped,
            "cancelled" => Self::Cancelled,
            _ => Self::Unknown,
        }
    }
}

const PHASES: [(&str, &str, &str, &str); 5] = [
    (
        "QUALITY_TOOLS_OUTCOME",
        "gate tools preparation",
        "environment prerequisite",
        "Inspect the gate-plan artifact and tool receipt for this run before running gates.",
    ),
    (
        "QUALITY_BINDING_OUTCOME",
        "tested-revision binding",
        "source or route prerequisite",
        "Compare the candidate, base and bound route before rerunning this candidate.",
    ),
    (
        "QUALITY_GATES_OUTCOME",
        "repository gates",
        "exact cause not bound at job level",
        "Open the repository-gate diagnostics; fix the first confirmed gate or test before rerunning.",
    ),
    (
        "QUALITY_PROOF_OUTCOME",
        "HCI proof and native coverage",
        "proof or native check; exact cause not bound at job level",
        "Inspect the HCI proof and native coverage step for the first failed proof or test.",
    ),
    (
        "QUALITY_COVERAGE_OUTCOME",
        "workspace coverage receipt",
        "receipt verification",
        "Check that the required workspace coverage receipt exists and matches this candidate.",
    ),
];

fn revision(value: &str) -> Option<&str> {
    (matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f')))
    .then_some(value)
}

fn render(tested: &str, workflow: &str, states: [Observed; PHASES.len()]) -> String {
    let mut text = String::from("### Linux quality phase evidence\n\n");
    if let Some(sha) = revision(tested).filter(|_| states[1] == Observed::Success) {
        text.push_str(&format!("Bound tested candidate: `{sha}`\n\n"));
    } else if let Some(sha) = revision(workflow) {
        text.push_str(&format!(
            "Workflow candidate: `{sha}`; tested revision not confirmed.\n\n"
        ));
    } else {
        text.push_str("Candidate unavailable; tested revision not confirmed.\n\n");
    }
    if let Some(index) = states.iter().position(|state| *state == Observed::Failure) {
        let (_, phase, kind, action) = PHASES[index];
        text.push_str(&format!(
            "**RED: first confirmed failed tracked phase: {phase}.** Classification: {kind}.\n\nNext: {action}\n\n"
        ));
    } else if states.iter().all(|state| *state == Observed::Success) {
        text.push_str(
            "All tracked phases succeeded; this is not a verdict for other jobs or phases.\n\n",
        );
    } else {
        text.push_str("No confirmed failure in the tracked phases; completion is not established.\n\nNext: open this job's timeline for the last observed phase and confirm a fresh run if necessary.\n\n");
    }
    for ((_, phase, _, _), state) in PHASES.iter().zip(states) {
        let outcome = match state {
            Observed::Success => "succeeded",
            Observed::Failure => "failed",
            Observed::Skipped => "did not execute (skipped)",
            Observed::Cancelled => "cancelled; completion unconfirmed",
            Observed::Unknown => "unobserved; execution unknown",
        };
        text.push_str(&format!("- {phase}: {outcome}\n"));
    }
    text
}

pub(super) fn run() -> crate::Result<()> {
    let value = |key: &str| env::var(key).unwrap_or_default();
    let rendered = render(
        &value("QUALITY_TESTED_REVISION"),
        &value("GITHUB_SHA"),
        PHASES.map(|(key, _, _, _)| Observed::from_provider(&value(key))),
    );
    let mut target = OpenOptions::new()
        .append(true)
        .create(true)
        .open(crate::path("GITHUB_STEP_SUMMARY")?)?;
    target.write_all(rendered.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failure_names_first_confirmed_phase_without_attributing_unknown_steps() {
        let sha = "a".repeat(40);
        let summary = render(
            &sha,
            "",
            [
                Observed::Success,
                Observed::Success,
                Observed::Failure,
                Observed::Skipped,
                Observed::Cancelled,
            ],
        );
        assert!(summary.contains(&format!("Bound tested candidate: `{sha}`")));
        assert!(summary.contains("RED: first confirmed failed tracked phase: repository gates"));
        assert!(summary.contains("HCI proof and native coverage: did not execute (skipped)"));
        assert!(summary.contains("workspace coverage receipt: cancelled; completion unconfirmed"));
        assert!(!summary.contains("All tracked phases succeeded"));
    }

    #[test]
    fn prerequisites_unbound_metadata_and_clean_control_remain_distinct() {
        let secret = "unknown SECRET-TEST-PAYLOAD";
        let bad = render(
            secret,
            "",
            [
                Observed::Failure,
                Observed::Skipped,
                Observed::from_provider(secret),
                Observed::Skipped,
                Observed::Skipped,
            ],
        );
        assert!(bad.contains("gate tools preparation"));
        assert!(bad.contains("environment prerequisite"));
        assert!(bad.contains("unobserved; execution unknown"));
        assert!(!bad.contains(secret));
        let unknown = render("", "", [Observed::Unknown; PHASES.len()]);
        assert!(!unknown.contains("RED:"));
        let clean = render(&"a".repeat(40), "", [Observed::Success; PHASES.len()]);
        assert!(clean.contains("All tracked phases succeeded"));
        assert!(!clean.contains("RED:"));
    }
}
