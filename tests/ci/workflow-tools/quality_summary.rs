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

type Phase = (&'static str, &'static str, &'static str, &'static str);

const PHASES: [Phase; 5] = [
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

const MAC_PHASES: [Phase; 8] = [
    (
        "MAC_SUMMARY_BINDING",
        "tested-revision binding",
        "source prerequisite",
        "Verify the reported workflow candidate and Mac revision-binding receipt.",
    ),
    (
        "MAC_SUMMARY_FETCH",
        "locked workspace dependency fetch",
        "input prerequisite",
        "Inspect pinned native Cargo fetch.",
    ),
    (
        "MAC_SUMMARY_PRECOMPILE",
        "workspace and live-owner cleanup precompile",
        "compilation prerequisite",
        "Inspect the first reported Cargo error or timeout.",
    ),
    (
        "MAC_SUMMARY_PLAN",
        "sealed role inventory",
        "plan verification",
        "Compare the candidate, pinned compiler and native target namespace.",
    ),
    (
        "MAC_SUMMARY_SCANNER",
        "native scanner fixture",
        "native test",
        "Inspect the native scanner plan and its observation.",
    ),
    (
        "MAC_SUMMARY_RUN",
        "exact Mac workspace shards",
        "native suite",
        "Inspect the per-role command phase, exit code and receipt.",
    ),
    (
        "MAC_SUMMARY_CLEANUP",
        "independent live owner cleanup",
        "native cleanup test",
        "Inspect the exact cleanup regression output.",
    ),
    (
        "MAC_SUMMARY_AGGREGATE",
        "exact role receipt reconciliation",
        "candidate evidence validation",
        "Check candidate, run, attempt and every required role receipt.",
    ),
];

const WINDOWS_PHASES: [Phase; 2] = [
    (
        "WINDOWS_SUMMARY_SUITES",
        "Windows native suites",
        "aggregate job observation; failing suite or test not bound",
        "Open the Windows native suite jobs to find the first confirmed failure; check cancellation separately.",
    ),
    (
        "WINDOWS_SUMMARY_RECEIPTS",
        "same-run Windows suite receipt reconciliation",
        "receipt verification",
        "Check that every selected Windows suite has a valid, bound same-run receipt.",
    ),
];

#[derive(Clone, Copy)]
pub(super) enum Platform {
    Linux,
    Mac,
    Windows,
}

impl Platform {
    fn contract(self) -> (&'static str, &'static [Phase]) {
        match self {
            Self::Linux => ("Linux", &PHASES),
            Self::Mac => ("macOS", &MAC_PHASES),
            Self::Windows => ("Windows", &WINDOWS_PHASES),
        }
    }
}

fn revision(value: &str) -> Option<&str> {
    (matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f')))
    .then_some(value)
}

fn render(platform: Platform, tested: &str, workflow: &str, states: &[Observed]) -> String {
    let (name, phases) = platform.contract();
    let mut text = format!("### {name} quality phase evidence\n\n");
    if let Some(sha) = revision(tested) {
        text.push_str(&format!("Bound tested candidate: `{sha}`\n\n"));
    } else if let Some(sha) = revision(workflow) {
        text.push_str(&format!(
            "Workflow candidate: `{sha}`; tested revision not confirmed.\n\n"
        ));
    } else {
        text.push_str("Candidate unavailable; tested revision not confirmed.\n\n");
    }
    if let Some(index) = states.iter().position(|state| *state == Observed::Failure) {
        let (_, phase, kind, action) = phases[index];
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
    for ((_, phase, _, _), state) in phases.iter().zip(states) {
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

pub(super) fn run(platform: Platform) -> crate::Result<()> {
    let value = |key: &str| env::var(key).unwrap_or_default();
    let (_, phases) = platform.contract();
    let states: Vec<_> = phases
        .iter()
        .map(|(key, _, _, _)| Observed::from_provider(&value(key)))
        .collect();
    let workflow = value("GITHUB_SHA");
    let linux_tested = value("QUALITY_TESTED_REVISION");
    let tested = match platform {
        Platform::Linux if states[1] == Observed::Success => linux_tested.as_str(),
        Platform::Mac if states[0] == Observed::Success => workflow.as_str(),
        _ => "",
    };
    let rendered = render(platform, tested, &workflow, &states);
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
            Platform::Linux,
            &sha,
            "",
            &[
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
            Platform::Linux,
            secret,
            "",
            &[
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
        let unknown = render(Platform::Linux, "", "", &[Observed::Unknown; PHASES.len()]);
        assert!(!unknown.contains("RED:"));
        let clean = render(
            Platform::Linux,
            &"a".repeat(40),
            "",
            &[Observed::Success; PHASES.len()],
        );
        assert!(clean.contains("All tracked phases succeeded"));
        assert!(!clean.contains("RED:"));
    }
}
