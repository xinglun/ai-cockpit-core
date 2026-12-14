use crate::local_repository_gates::impact_handoff_rule::may_accept_local_behavior_handoff;
use cockpit_core::core_source_file_budget::BudgetClass;
use cockpit_verification::gate_plan::{
    CandidatePreflightKind, GateDefinition, GateManifest, NativeEvidencePlatform, PrePushRegression,
};
use serde::Serialize;
use std::collections::BTreeSet;

enum Check<'a> {
    Gate(&'a GateDefinition),
    Regression(&'a PrePushRegression),
}

struct Obligation<'a> {
    check: Check<'a>,
    matched: Vec<&'a str>,
}

pub(super) struct Plan<'a> {
    obligations: Vec<Obligation<'a>>,
    unmapped: Vec<&'a str>,
    host: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Report<'a> {
    required_behavior_evidence: Vec<Row<'a>>,
    unmapped_behavior_inputs: Vec<&'a str>,
    behavior_evidence_state: State,
    behavior_execution_host: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row<'a> {
    check_id: &'a str,
    registration: &'static str,
    package: Option<&'a str>,
    test_target: Option<&'a str>,
    exact_tests: &'a [String],
    required_native_host: Option<NativeEvidencePlatform>,
    matched_inputs: &'a [&'a str],
    state: Observation,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum State {
    NoAffectedEntries,
    Pending,
    VerifiedRegisteredEffects,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Observation {
    PendingExecution,
    PendingRequiredNativeHost,
    VerifiedLocalExecution,
}

impl Check<'_> {
    fn required_host(&self) -> Option<NativeEvidencePlatform> {
        match self {
            Self::Gate(_) => None,
            Self::Regression(regression) => regression.native_platform,
        }
    }

    fn runnable(&self, host: &str) -> bool {
        self.required_host()
            .is_none_or(|platform| platform.as_os() == host)
    }

    fn id(&self) -> &str {
        match self {
            Self::Gate(gate) => &gate.id,
            Self::Regression(test) => &test.id,
        }
    }

    fn arguments(&self) -> Vec<String> {
        match self {
            Self::Gate(gate) => gate.command[1..].to_vec(),
            Self::Regression(test) => test.arguments(),
        }
    }
}

impl<'a> Plan<'a> {
    pub(super) fn discover(
        manifest: &'a GateManifest,
        gates: &[&'a GateDefinition],
        paths: &'a [String],
        manifest_path: &str,
    ) -> Self {
        let mut obligations = Vec::new();
        let mut mapped = BTreeSet::new();
        for gate in gates
            .iter()
            .copied()
            .filter(|gate| gate.candidate_preflight == Some(CandidatePreflightKind::Behavior))
        {
            let matched = paths
                .iter()
                .filter(|path| gate.matches_impact_input(path) || path == &manifest_path)
                .map(String::as_str)
                .collect::<Vec<_>>();
            mapped.extend(matched.iter().copied());
            obligations.push(Obligation {
                check: Check::Gate(gate),
                matched,
            });
        }
        for regression in &manifest.pre_push_regressions {
            let matched = paths
                .iter()
                .filter(|path| regression.matches_impact_input(path) || path == &manifest_path)
                .map(String::as_str)
                .collect::<Vec<_>>();
            if !matched.is_empty() {
                mapped.extend(matched.iter().copied());
                obligations.push(Obligation {
                    check: Check::Regression(regression),
                    matched,
                });
            }
        }
        let unmapped = paths
            .iter()
            .map(String::as_str)
            .filter(|path| !confirmed_documentation(path) && !mapped.contains(path))
            .collect();
        Self {
            obligations,
            unmapped,
            host: std::env::consts::OS,
        }
    }

    pub(super) fn commands(&self) -> impl Iterator<Item = (&str, Vec<String>)> {
        self.obligations
            .iter()
            .filter(|item| item.check.runnable(self.host))
            .map(|item| (item.check.id(), item.check.arguments()))
    }

    pub(super) fn unmapped(&self) -> &[&str] {
        &self.unmapped
    }

    pub(super) fn ready(&self, verified: &BTreeSet<String>) -> bool {
        may_accept_local_behavior_handoff!(
            self.unmapped.is_empty(),
            self.obligations
                .iter()
                .all(|item| !item.check.runnable(self.host) || verified.contains(item.check.id()))
        )
    }

    pub(super) fn awaiting_native_host(&self) -> bool {
        self.obligations
            .iter()
            .any(|item| !item.check.runnable(self.host))
    }

    pub(super) fn report(&'a self, verified: &BTreeSet<String>) -> Report<'a> {
        let pending = !self.ready(verified) || self.awaiting_native_host();
        let required_behavior_evidence = self
            .obligations
            .iter()
            .map(|item| {
                let check_id = item.check.id();
                let state = if !item.check.runnable(self.host) {
                    Observation::PendingRequiredNativeHost
                } else if verified.contains(check_id) {
                    Observation::VerifiedLocalExecution
                } else {
                    Observation::PendingExecution
                };
                let (registration, package, test_target, exact_tests) = match item.check {
                    Check::Gate(_) => ("candidate_gate", None, None, &[][..]),
                    Check::Regression(regression) => (
                        "pre_push_regression",
                        Some(regression.package.as_str()),
                        Some(regression.test_target.as_str()),
                        regression.exact_tests.as_slice(),
                    ),
                };
                Row {
                    check_id,
                    registration,
                    package,
                    test_target,
                    exact_tests,
                    required_native_host: item.check.required_host(),
                    matched_inputs: &item.matched,
                    state,
                }
            })
            .collect();
        Report {
            required_behavior_evidence,
            behavior_execution_host: self.host,
            unmapped_behavior_inputs: self.unmapped.clone(),
            behavior_evidence_state: if pending {
                State::Pending
            } else if self.obligations.is_empty() {
                State::NoAffectedEntries
            } else {
                State::VerifiedRegisteredEffects
            },
        }
    }
}

pub(super) fn confirmed_documentation(path: &str) -> bool {
    matches!(
        BudgetClass::for_path(path.as_bytes()),
        Some(BudgetClass::Markdown | BudgetClass::GeneratedReference)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_verification::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};
    const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";

    #[test]
    fn unrelated_entry_is_discovered_without_special_casing_and_missing_stays_pending() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let paths = vec![
            "crates/cockpit-cli/tests/release_package_scheduling.rs".into(),
            "crates/cockpit-repository/tests/lifecycle_entry.rs".into(),
        ];
        let plan = Plan::discover(&manifest, &[], &paths, MANIFEST);
        let commands = plan.commands().collect::<Vec<_>>();
        assert!(commands.iter().any(|(id, args)| {
            *id == "release_dispatch_root_cause"
                && args
                    .windows(2)
                    .any(|pair| pair == ["--test", "release_package_scheduling"])
        }));
        assert!(commands.iter().any(|(id, _)| *id == "projection_lifecycle"));
        let partial = ["release_dispatch_root_cause".to_owned()]
            .into_iter()
            .collect();
        let report = serde_json::to_value(plan.report(&partial)).unwrap();
        assert!(!plan.ready(&partial));
        assert_eq!(report["behaviorEvidenceState"], "pending");
        assert!(
            report["requiredBehaviorEvidence"]
                .as_array()
                .unwrap()
                .iter()
                .any(|row| {
                    row["checkId"] == "projection_lifecycle" && row["state"] == "pending_execution"
                })
        );
        let complete = commands.iter().map(|(id, _)| (*id).to_owned()).collect();
        assert!(plan.ready(&complete));
    }

    #[test]
    fn unknown_inputs_stay_pending_but_affirmative_documentation_needs_no_behavior_check() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let paths = vec![
            "Makefile".into(),
            "fixtures/reference.tsv".into(),
            ".ai/governance.md".into(),
            "docs/reference/getting-started.md".into(),
        ];
        let plan = Plan::discover(&manifest, &[], &paths, MANIFEST);
        let none = BTreeSet::new();
        let report = serde_json::to_value(plan.report(&none)).unwrap();
        assert!(!plan.ready(&none));
        assert_eq!(
            report["unmappedBehaviorInputs"],
            serde_json::json!(&paths[..3])
        );
        assert!(plan.commands().next().is_none());
        let notes = Plan::discover(&manifest, &[], &paths[3..], MANIFEST);
        assert!(notes.ready(&none));
        assert_eq!(
            serde_json::to_value(notes.report(&none)).unwrap()["behaviorEvidenceState"],
            "no_affected_entries"
        );
    }

    #[test]
    fn a_required_native_host_remains_pending_on_another_host_even_with_a_recorded_id() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let changed =
            vec!["tests/ci/gate-plan-artifact/src/bin/macos_observation_plan/portable.rs".into()];
        let mut plan = Plan::discover(&manifest, &[], &changed, MANIFEST);
        plan.host = "linux";
        assert!(plan.commands().next().is_none());
        let forged = ["mac_portable_role_units".to_owned()].into_iter().collect();
        let report = serde_json::to_value(plan.report(&forged)).unwrap();
        assert_eq!(report["behaviorEvidenceState"], "pending");
        assert_eq!(
            report["requiredBehaviorEvidence"][0]["state"],
            "pending_required_native_host"
        );
        assert!(plan.ready(&BTreeSet::new()));
        plan.host = "macos";
        assert!(!plan.ready(&BTreeSet::new()));
        assert_eq!(plan.commands().next().unwrap().0, "mac_portable_role_units");
    }
}
