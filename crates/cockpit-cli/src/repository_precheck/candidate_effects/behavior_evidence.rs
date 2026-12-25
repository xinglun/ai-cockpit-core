use crate::local_repository_gates::impact_handoff_rule::{
    local_behavior_observation, local_behavior_requirement_satisfied,
    may_accept_local_behavior_handoff,
};
use cockpit_core::core_source_file_budget::BudgetClass;
use cockpit_verification::gate_plan::{
    CandidatePreflightKind, GateDefinition, GateManifest, NativeEvidencePlatform,
    NativeEvidenceTarget, NativeExecutionHost, PrePushRegression,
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
    host: NativeExecutionHost,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Report<'a> {
    required_behavior_evidence: Vec<Row<'a>>,
    unmapped_behavior_inputs: Vec<&'a str>,
    missing_local_behavior_check_ids: Vec<&'a str>,
    behavior_evidence_state: State,
    behavior_execution_host: &'static str,
    behavior_execution_target: Option<NativeEvidenceTarget>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row<'a> {
    check_id: &'a str,
    registration: &'static str,
    package: Option<&'a str>,
    test_target: Option<&'a str>,
    exact_tests: &'a [String],
    planned_cargo_arguments: Vec<String>,
    required_native_host: Option<NativeEvidencePlatform>,
    required_native_target: Option<NativeEvidenceTarget>,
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

    fn required_target(&self) -> Option<NativeEvidenceTarget> {
        match self {
            Self::Gate(_) => None,
            Self::Regression(regression) => regression.native_target,
        }
    }

    fn runnable(&self, host: NativeExecutionHost) -> bool {
        match self {
            Self::Gate(_) => true,
            Self::Regression(regression) => regression.can_execute_on(host),
        }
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
            host: NativeExecutionHost::current(),
        }
    }

    pub(super) fn commands(&self) -> impl Iterator<Item = (&str, Vec<String>)> {
        self.obligations
            .iter()
            .filter(|item| item.check.runnable(self.host))
            .map(|item| (item.check.id(), item.check.arguments()))
    }

    pub(super) fn is_shared_gate(&self, id: &str) -> bool {
        self.obligations
            .iter()
            .any(|item| matches!(item.check, Check::Gate(gate) if gate.id == id))
    }

    pub(super) fn reconcile_execution(
        &self,
        verified: &mut BTreeSet<String>,
        id: &str,
        arguments: &[std::ffi::OsString],
    ) -> anyhow::Result<()> {
        let mut matching = self.obligations.iter().filter(|item| item.check.id() == id);
        let item = matching
            .next()
            .ok_or_else(|| anyhow::anyhow!("unassigned candidate behavior execution: {id}"))?;
        anyhow::ensure!(
            matching.next().is_none(),
            "ambiguous candidate behavior registration: {id}"
        );
        anyhow::ensure!(
            item.check.runnable(self.host),
            "candidate behavior execution has wrong host: {id}"
        );
        anyhow::ensure!(
            arguments.iter().map(std::ffi::OsString::as_os_str).eq(item
                .check
                .arguments()
                .iter()
                .map(std::ffi::OsStr::new)),
            "candidate behavior execution has a different command: {id}"
        );
        anyhow::ensure!(
            verified.insert(id.to_owned()),
            "duplicate candidate behavior execution: {id}"
        );
        Ok(())
    }

    pub(super) fn assigned_obligations(
        &self,
    ) -> impl Iterator<Item = cockpit_verification::incremental_impact::ObligationId> + '_ {
        use cockpit_verification::incremental_impact::ObligationId;
        self.obligations.iter().map(|item| match item.check {
            Check::Gate(gate) => ObligationId::Gate(gate.id.clone()),
            Check::Regression(regression) => ObligationId::PrePush(regression.id.clone()),
        })
    }

    pub(super) fn unmapped(&self) -> &[&str] {
        &self.unmapped
    }

    pub(super) fn ready(&self, verified: &BTreeSet<String>) -> bool {
        may_accept_local_behavior_handoff!(
            self.unmapped.is_empty(),
            self.obligations
                .iter()
                .all(|item| local_behavior_requirement_satisfied!(
                    item.check.runnable(self.host),
                    verified.contains(item.check.id())
                ))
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
                let state = match local_behavior_observation!(
                    item.check.runnable(self.host),
                    verified.contains(check_id)
                ) {
                    (true, _) => Observation::PendingRequiredNativeHost,
                    (false, true) => Observation::VerifiedLocalExecution,
                    (false, false) => Observation::PendingExecution,
                };
                let (registration, package, test_target, exact_tests) = match item.check {
                    Check::Gate(_) => ("candidate_gate", None, None, &[][..]),
                    Check::Regression(regression) => (
                        "pre_push_regression",
                        Some(regression.package.as_str()),
                        regression.named_test_target(),
                        regression.exact_tests.as_slice(),
                    ),
                };
                Row {
                    check_id,
                    registration,
                    package,
                    test_target,
                    exact_tests,
                    planned_cargo_arguments: item.check.arguments(),
                    required_native_host: item.check.required_host(),
                    required_native_target: item.check.required_target(),
                    matched_inputs: &item.matched,
                    state,
                }
            })
            .collect();
        Report {
            required_behavior_evidence,
            behavior_execution_host: self.host.os(),
            behavior_execution_target: self.host.target(),
            unmapped_behavior_inputs: self.unmapped.clone(),
            missing_local_behavior_check_ids: self
                .commands()
                .filter_map(|(id, _)| (!verified.contains(id)).then_some(id))
                .collect(),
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
        assert!(!plan.is_shared_gate("release_dispatch_root_cause"));
        let shared = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "ci_release_source_quality_failure_receipt")
            .unwrap();
        let shared_plan = Plan::discover(&manifest, &[shared], &paths, MANIFEST);
        assert!(shared_plan.is_shared_gate(&shared.id));
        assert!(!shared_plan.is_shared_gate("release_dispatch_root_cause"));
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
        let expected_missing: BTreeSet<_> = commands
            .iter()
            .filter_map(|(id, _)| (!partial.contains(*id)).then_some(*id))
            .collect();
        let reported_missing: BTreeSet<_> = report["missingLocalBehaviorCheckIds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|id| id.as_str().unwrap())
            .collect();
        assert_eq!(reported_missing, expected_missing);
        for (id, args) in &commands {
            let row = report["requiredBehaviorEvidence"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["checkId"] == *id)
                .unwrap();
            assert_eq!(row["plannedCargoArguments"], serde_json::json!(args));
        }
        let complete = commands.iter().map(|(id, _)| (*id).to_owned()).collect();
        assert!(plan.ready(&complete));
        let mut reconciled = BTreeSet::new();
        for (id, args) in &commands {
            let args: Vec<_> = args.iter().map(std::ffi::OsString::from).collect();
            assert!(plan.reconcile_execution(&mut reconciled, id, &[]).is_err());
            plan.reconcile_execution(&mut reconciled, id, &args)
                .unwrap();
            assert!(
                plan.reconcile_execution(&mut reconciled, id, &args)
                    .is_err()
            );
        }
        assert_eq!(reconciled, complete);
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
        plan.host = NativeExecutionHost::from_target_facts("linux", "x86_64", true);
        assert!(plan.commands().next().is_none());
        let forged = ["mac_portable_role_units".to_owned()].into_iter().collect();
        let report = serde_json::to_value(plan.report(&forged)).unwrap();
        assert_eq!(report["behaviorEvidenceState"], "pending");
        assert_eq!(
            report["requiredBehaviorEvidence"][0]["state"],
            "pending_required_native_host"
        );
        assert!(plan.ready(&BTreeSet::new()));
        plan.host = NativeExecutionHost::from_target_facts("macos", "x86_64", false);
        assert!(!plan.ready(&BTreeSet::new()));
        assert_eq!(plan.commands().next().unwrap().0, "mac_portable_role_units");
    }
    #[test]
    fn release_smoke_requires_linux_x86_64_gnu_before_running_its_exact_test() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let changed = vec!["crates/cockpit-cli/tests/selected_smoke.rs".into()];
        let mut plan = Plan::discover(&manifest, &[], &changed, MANIFEST);
        let check = "cli_selected_linux_release_smoke_pre_push";
        let verified = [check.to_owned()].into_iter().collect();
        for host in [
            NativeExecutionHost::from_target_facts("linux", "aarch64", true),
            NativeExecutionHost::from_target_facts("linux", "x86_64", false),
            NativeExecutionHost::from_target_facts("macos", "x86_64", false),
        ] {
            plan.host = host;
            assert!(!plan.commands().any(|(id, _)| id == check));
            let report = serde_json::to_value(plan.report(&verified)).unwrap();
            assert_eq!(report["behaviorEvidenceState"], "pending");
            let row = report["requiredBehaviorEvidence"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["checkId"] == check)
                .unwrap();
            assert_eq!(row["requiredNativeHost"], "linux");
            assert_eq!(row["requiredNativeTarget"], "x86_64-unknown-linux-gnu");
            assert_eq!(row["state"], "pending_required_native_host");
        }
        plan.host = NativeExecutionHost::from_target_facts("linux", "x86_64", true);
        let (_, args) = plan.commands().find(|(id, _)| *id == check).unwrap();
        assert!(args.ends_with(&[
            "selected_linux_release_smoke_runs_the_verified_archive_executable".to_owned()
        ]));
        assert!(!plan.ready(&BTreeSet::new()));
    }
}
