use crate::local_repository_gates::impact_handoff_rule::{
    local_behavior_observation, may_accept_local_behavior_handoff,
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
    use cockpit_verification::{
        gate_plan::{
            GatePlanInput, REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest, plan_gate_route,
        },
        incremental_impact::{ChangeKind, ChangedPath, select_manifest_development_gates},
    };
    const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";

    #[test]
    fn composition_worktree_only_delta_selects_the_real_native_regression() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        for path in [
            "crates/cockpit-verification/src/composition/worktree.rs",
            "crates/cockpit-verification/src/composition/runner.rs",
        ] {
            let changed = [path.into()];
            let gates = super::super::selected(&manifest, &manifest, &changed).unwrap();
            let plan = Plan::discover(&manifest, &gates, &changed, MANIFEST);
            let gate = plan
                .obligations
                .iter()
                .find(|obligation| obligation.check.id() == "ci_hci_composition_launch_custody")
                .expect("a worktree-only change must run launch-custody behavior");
            assert_eq!(gate.matched, [path]);
            assert!(plan.unmapped.is_empty());
            assert_eq!(
                gate.check.arguments(),
                [
                    "test",
                    "--locked",
                    "--offline",
                    "-p",
                    "cockpit-verification",
                    "--test",
                    "composition",
                    "--",
                    "--exact",
                    "attempt_record_filename_is_portable_and_preserves_logical_identity",
                    "persistence_error_after_worktree_creation_cleans_the_temporary_worktree"
                ]
            );
        }
    }

    #[test]
    fn cross_wi_source_only_delta_selects_linux_native_candidate_and_keeps_release_route() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let source_paths = [
            "crates/cockpit-repository/src/collaboration.rs",
            "crates/cockpit-repository/src/collaboration/composition_supervision.rs",
            "crates/cockpit-repository/src/collaboration/composition_supervision/composition_admission_tests.rs",
            "crates/cockpit-repository/src/coordination_store.rs",
            "crates/cockpit-repository/src/coordination_store/environment_drift_inspection.rs",
            "crates/cockpit-repository/src/collaboration/outcome_publication_tests/composition_provider_drift_stale_write_tests.rs",
            "crates/cockpit-repository/src/collaboration/outcome_publication_tests.rs",
            "crates/cockpit-repository/src/environment_drift_record_rule.rs",
            "crates/cockpit-cli/examples/coordination_worktree_processes/acceptance.rs",
            "crates/cockpit-cli/src/cross_wi_acceptance/refusal_diagnostic.rs",
            "crates/cockpit-cli/src/dispatch/collaboration.rs",
            "crates/cockpit-repository/src/collaboration/outcome_publication_tests/composition_effect_boundary_tests.rs",
            "crates/cockpit-git/src/lib.rs",
            "crates/cockpit-git/src/topology_path_pair.rs",
            "crates/cockpit-git/src/topology_path_pair_rule.rs",
        ];
        let gate_id = "ci_hci_composition_registered_scope";
        let shared = manifest
            .gates
            .iter()
            .filter(|gate| gate.id == gate_id)
            .collect::<Vec<_>>();
        assert_eq!(shared.len(), 1);
        assert!(shared[0].candidate_preflight.is_some());
        for path in source_paths {
            let changed = [path.into()];
            let gates = super::super::selected(&manifest, &manifest, &changed).unwrap();
            let plan = Plan::discover(&manifest, &gates, &changed, MANIFEST);
            let obligation = plan
                .obligations
                .iter()
                .find(|obligation| {
                    matches!(
                        &obligation.check,
                        Check::Regression(regression)
                            if regression.id == "cross_wi_coordination_candidate"
                    )
                })
                .expect("each shared source must independently select the Linux candidate check");
            assert_eq!(obligation.matched, [path]);
            assert!(plan.unmapped.is_empty());
            if path.contains("topology_path_pair") {
                let command = plan
                    .commands()
                    .find_map(|(id, command)| {
                        (id == "ci_git_local_transport_portable_tests").then_some(command)
                    })
                    .expect("pair-only delta must schedule its exact native library tests");
                assert!(command.windows(2).any(|args| args == ["-p", "cockpit-git"]));
                assert!(command.iter().any(|arg| arg == "--lib"));
                assert!(command.iter().any(|arg| arg == "topology_path_pair::tests::complete_canonical_pair_saves_one_command_and_rejects_caps_or_ambiguous_frames"));
                assert!(command.iter().any(|arg| arg == "topology_path_pair::tests::every_capture_error_unknown_exit_or_exhausted_deadline_stops_without_fallback"));
                assert!(command.iter().any(|arg| arg == "topology_path_pair::tests::bounded_topology_matches_legacy_git_for_primary_linked_unborn_and_detached"));
            }
            let boundary = plan
                .commands()
                .filter(|(id, _)| *id == gate_id)
                .map(|(_, command)| command)
                .collect::<Vec<_>>();
            assert_eq!(boundary.len(), 1);
            assert!(
                boundary[0]
                    .windows(2)
                    .any(|args| args == ["-p", "cockpit-repository"])
            );
            assert!(boundary[0].iter().any(|arg| arg == "--lib"));
            assert!(boundary[0].iter().any(|arg| arg ==
                "collaboration::outcome_publication_tests::composition_effect_boundary_tests::cross_wi_composition_effect_rechecks_identity_and_budget"));
            assert!(boundary[0].iter().any(|arg| arg ==
                "collaboration::outcome_publication_tests::composition_effect_boundary_tests::unknown_only_prepare_refuses_before_launching_supervisor"));
            assert!(boundary[0].iter().any(|arg| arg ==
                "collaboration::outcome_publication_tests::composition_effect_boundary_tests::composition_drift_history_does_not_reverify_unrelated_worktrees_in_strict_subreads"));
            assert!(boundary[0].iter().any(|arg| arg == "collaboration::outcome_publication_tests::composition_provider_drift_stale_write_tests::composition_drift_never_appends_against_a_replaced_provider_registration"));
        }
        let unrelated = ["crates/cockpit-cli/tests/release_package_scheduling.rs".into()];
        let unrelated_gates = super::super::selected(&manifest, &manifest, &unrelated).unwrap();
        let unrelated = Plan::discover(&manifest, &unrelated_gates, &unrelated, MANIFEST);
        assert!(!unrelated.obligations.iter().any(|obligation| {
            matches!(&obligation.check, Check::Regression(regression)
                if regression.id == "cross_wi_coordination_candidate")
        }));
        assert!(!unrelated.is_shared_gate(gate_id));

        let changes = source_paths
            .iter()
            .map(|path| ChangedPath {
                path: (*path).into(),
                kind: ChangeKind::Modified,
            })
            .collect::<Vec<_>>();
        let gate_ids = manifest
            .gates
            .iter()
            .map(|gate| gate.id.clone())
            .collect::<Vec<_>>();
        let ordinary_ci = select_manifest_development_gates(&manifest, &gate_ids, &changes, false);
        assert!(
            ordinary_ci
                .gate_ids
                .contains(&"workspace_package_tests".to_owned())
        );
        let coordination_id = "conformance_cross_wi_coordination_processes";
        assert!(ordinary_ci.gate_ids.contains(&coordination_id.to_owned()));
        let coordination = manifest
            .gates
            .iter()
            .find(|gate| gate.id == coordination_id)
            .unwrap();
        assert_eq!(
            coordination.command.first().map(String::as_str),
            Some("cargo")
        );
        assert!(coordination.command.iter().any(|arg| arg == "--example"));
        assert!(
            coordination
                .command
                .iter()
                .any(|arg| arg == "coordination_worktree_processes")
        );

        let release = plan_gate_route(
            &manifest,
            &GatePlanInput {
                stage: "release".into(),
                changed_paths: changes.iter().map(|change| change.path.clone()).collect(),
                ..GatePlanInput::default()
            },
        )
        .unwrap();
        assert!(
            release
                .execution_order
                .contains(&coordination_id.to_owned())
        );
        assert_eq!(
            release.execution_order,
            cockpit_verification::gate_plan::full_gate_inventory(&manifest)
                .unwrap()
                .1
        );
    }

    fn windows_adapter_resume_registry_parity() {
        use cockpit_verification::gate_plan::PrePushTargetKind;
        const CASE: &str = "adapter_install_interruption_tests::subprocess_exit_after_adapter_publication_leaves_an_exact_resume";
        const ID: &str = "windows_adapter_resume_native_pre_push";
        const OWNER: &str = "crates/cockpit-agent/src/lib.rs";
        const PARITY_OWNER: &str =
            "crates/cockpit-cli/src/repository_precheck/candidate_effects/behavior_evidence.rs";
        const PARITY: &str = "repository_precheck::candidate_effects::behavior_evidence::tests::evidence_ownership_leaves_select_real_checks_without_a_manifest_delta";
        const PARITY_ID: &str = "cli_native_release_smoke_host_pre_push";

        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let ordinary_ids = manifest
            .gates
            .iter()
            .map(|gate| gate.id.clone())
            .collect::<Vec<_>>();
        let paths = [OWNER.to_owned()];
        let win = NativeExecutionHost::from_target_facts("windows", "x86_64", false);
        let linux = NativeExecutionHost::from_target_facts("linux", "x86_64", true);
        let mac = NativeExecutionHost::from_target_facts("macos", "x86_64", false);
        let exact_row = |candidate: &GateManifest| {
            let mut matches = candidate
                .pre_push_regressions
                .iter()
                .filter(|row| row.id == ID);
            let Some(row) = matches.next() else {
                return false;
            };
            matches.next().is_none()
                && row.native_platform == Some(NativeEvidencePlatform::Windows)
                && row.native_target.is_none()
                && row.target_kind == PrePushTargetKind::Library
                && row.package == "cockpit-agent"
                && row.exact_tests == [CASE]
                && row.matches_impact_input(OWNER)
        };
        assert!(
            exact_row(&manifest),
            "missing exact Windows adapter resumption preflight"
        );
        let gates = super::super::selected(&manifest, &manifest, &paths).unwrap();
        let mut plan = Plan::discover(&manifest, &gates, &paths, MANIFEST);
        plan.host = win;
        let mut actual = plan.commands().filter(|(id, _)| *id == ID);
        assert_eq!(
            actual.next().unwrap().1,
            [
                "test",
                "--locked",
                "-p",
                "cockpit-agent",
                "--lib",
                "--",
                "--exact",
                CASE
            ]
        );
        assert!(actual.next().is_none());
        drop(actual);
        let report = serde_json::to_value(plan.report(&BTreeSet::new())).unwrap();
        let rows = report["requiredBehaviorEvidence"].as_array().unwrap();
        let row = rows.iter().find(|row| row["checkId"] == ID).unwrap();
        assert_eq!(row["state"], "pending_execution");
        assert_eq!(row["requiredNativeHost"], "windows");
        assert_eq!(row["matchedInputs"], serde_json::json!([OWNER]));

        for host in [linux, mac] {
            plan.host = host;
            assert!(plan.commands().all(|(id, _)| id != ID));
            assert!(plan.awaiting_native_host());
            let observed = BTreeSet::from([ID.to_owned()]);
            let report = serde_json::to_value(plan.report(&observed)).unwrap();
            let rows = report["requiredBehaviorEvidence"].as_array().unwrap();
            let row = rows.iter().find(|row| row["checkId"] == ID).unwrap();
            assert_eq!(row["state"], "pending_required_native_host");
        }

        let mut omitted = manifest.clone();
        omitted.pre_push_regressions.retain(|row| row.id != ID);
        assert!(!exact_row(&omitted));
        let gates = super::super::selected(&omitted, &omitted, &paths).unwrap();
        let mut missing = Plan::discover(&omitted, &gates, &paths, MANIFEST);
        missing.host = win;
        assert!(
            missing.unmapped().is_empty(),
            "other behavior rows still map lib.rs"
        );
        assert!(
            missing
                .commands()
                .any(|(id, _)| id == "ci_governance_github_rule_observation")
        );
        let report = serde_json::to_value(missing.report(&BTreeSet::new())).unwrap();
        assert!(
            report["requiredBehaviorEvidence"]
                .as_array()
                .unwrap()
                .iter()
                .all(|row| row["checkId"] != ID)
        );
        let mut altered = manifest.clone();
        let row = altered
            .pre_push_regressions
            .iter_mut()
            .find(|row| row.id == ID)
            .unwrap();
        row.exact_tests[0].push_str("_wrong");
        assert!(!exact_row(&altered));
        let row = altered
            .pre_push_regressions
            .iter_mut()
            .find(|row| row.id == ID)
            .unwrap();
        row.exact_tests[0] = CASE.into();
        row.native_platform = Some(NativeEvidencePlatform::Linux);
        assert!(!exact_row(&altered));
        let row = altered
            .pre_push_regressions
            .iter_mut()
            .find(|row| row.id == ID)
            .unwrap();
        row.native_platform = Some(NativeEvidencePlatform::Windows);
        row.target_kind = PrePushTargetKind::IntegrationTest;
        row.test_target = "wrong_harness".into();
        assert!(!exact_row(&altered));

        let mut incompatible: serde_json::Value =
            serde_json::from_slice(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let row = incompatible["prePushRegressions"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|row| row["id"] == ID)
            .unwrap();
        row["nativeTarget"] = serde_json::json!("x86_64-unknown-linux-gnu");
        assert!(load_manifest(&serde_json::to_vec(&incompatible).unwrap()).is_err());

        for path in [MANIFEST, PARITY_OWNER] {
            let change = [ChangedPath {
                path: path.into(),
                kind: ChangeKind::Modified,
            }];
            assert!(
                select_manifest_development_gates(&manifest, &ordinary_ids, &change, false)
                    .gate_ids
                    .iter()
                    .any(|id| id == "workspace_package_tests")
            );
            let paths = [path.to_owned()];
            let gates = super::super::selected(&manifest, &manifest, &paths).unwrap();
            let parity = Plan::discover(&manifest, &gates, &paths, MANIFEST);
            assert!(
                parity
                    .commands()
                    .any(|(id, args)| id == PARITY_ID && args.iter().any(|arg| arg == PARITY))
            );
        }
    }

    fn linux_common_configuration_refusal_registry_parity() {
        const ID: &str = "linux_common_cargo_configuration_refusal_pre_push";
        const CASE: &str = "local_repository_gates::hosted::release_tests_source::real_common_registered_cargo_runs_exact_fixture_and_refuses_zero_selected";
        const OWNER: &str =
            "crates/cockpit-cli/src/local_repository_gates/hosted/release_tests_source.rs";
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let linux = NativeExecutionHost::from_target_facts("linux", "x86_64", true);
        let windows = NativeExecutionHost::from_target_facts("windows", "x86_64", false);
        let mac = NativeExecutionHost::from_target_facts("macos", "x86_64", false);
        let check = |registry: &GateManifest, host, path: &str| {
            let paths = [path.to_owned()];
            let gates = super::super::selected(registry, registry, &paths).unwrap();
            let mut plan = Plan::discover(registry, &gates, &paths, MANIFEST);
            plan.host = host;
            let selected = plan
                .commands()
                .filter(|(id, args)| *id == ID || args.iter().any(|arg| arg == CASE))
                .map(|(id, args)| (id.to_owned(), args))
                .collect::<Vec<_>>();
            let rows = serde_json::to_value(plan.report(&BTreeSet::new())).unwrap();
            let reported = rows["requiredBehaviorEvidence"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["checkId"] == ID)
                .map(|row| row["state"].as_str().unwrap().to_owned());
            (selected, reported)
        };
        let expected = [(
            ID.to_owned(),
            [
                "test",
                "--locked",
                "-p",
                "cockpit-cli",
                "--bin",
                "ai-cockpit",
                "--",
                "--exact",
                CASE,
            ]
            .map(str::to_owned)
            .to_vec(),
        )];
        for path in [OWNER, ".cargo/config.toml"] {
            let (selected, state) = check(&manifest, linux, path);
            assert_eq!(
                selected, expected,
                "missing or changed exact Linux Common configuration refusal"
            );
            assert_eq!(state.as_deref(), Some("pending_execution"));
        }
        for host in [windows, mac] {
            let (selected, state) = check(&manifest, host, OWNER);
            assert!(selected.is_empty());
            assert_eq!(state.as_deref(), Some("pending_required_native_host"));
        }
        let mut omitted = manifest.clone();
        omitted.pre_push_regressions.retain(|row| row.id != ID);
        assert_eq!(check(&omitted, linux, OWNER), (vec![], None));
        let mut misplaced = manifest;
        misplaced
            .pre_push_regressions
            .iter_mut()
            .find(|row| row.id == ID)
            .unwrap()
            .native_platform = Some(NativeEvidencePlatform::Windows);
        let (selected, state) = check(&misplaced, linux, OWNER);
        assert!(selected.is_empty());
        assert_eq!(state.as_deref(), Some("pending_required_native_host"));
    }

    #[test]
    fn evidence_ownership_leaves_select_real_checks_without_a_manifest_delta() {
        windows_adapter_resume_registry_parity();
        linux_common_configuration_refusal_registry_parity();
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let ordinary_gate_ids = manifest
            .gates
            .iter()
            .map(|gate| gate.id.clone())
            .collect::<Vec<_>>();
        let linux = NativeExecutionHost::from_target_facts("linux", "x86_64", true);
        let mac = NativeExecutionHost::from_target_facts("macos", "x86_64", false);
        let windows = NativeExecutionHost::from_target_facts("windows", "x86_64", false);
        let fixture = "crates/cockpit-cli/tests/support/cargo_suite_evidence_fixture.rs";
        let export = "crates/cockpit-evidence/src/lib.rs";
        let drift_proof = "crates/cockpit-repository/tests/formal/environment_drift_record.rs";
        let mac_id = "cargo_suite_receipt_fixture_macos_pre_push";
        let linux_id = "cargo_suite_receipt_fixture_linux_pre_push";
        let optional_id = "ci_hci_optional_verification_dispatch";
        let drift_id = "ci_hci_mcp_environment_drift_enrollment";
        let parity = "local_and_hosted_entries_bind_exact_test_verdict_to_its_own_terminal";

        for (path, hosted_id) in [
            (fixture, "workspace_package_tests"),
            (export, optional_id),
            (drift_proof, drift_id),
        ] {
            let paths = [path.into()];
            let change = [ChangedPath {
                path: path.into(),
                kind: if path == fixture {
                    ChangeKind::Added
                } else {
                    ChangeKind::Modified
                },
            }];
            let gates = super::super::selected(&manifest, &manifest, &paths).unwrap();
            let mut plan = Plan::discover(&manifest, &gates, &paths, MANIFEST);
            plan.host = linux;
            assert!(plan.unmapped().is_empty(), "{path}");
            assert!(!plan.ready(&BTreeSet::new()), "{path}");
            let ordinary =
                select_manifest_development_gates(&manifest, &ordinary_gate_ids, &change, false);
            assert!(ordinary.gate_ids.iter().any(|id| id == hosted_id));
            let release = plan_gate_route(
                &manifest,
                &GatePlanInput {
                    stage: "release".into(),
                    changed_paths: paths.to_vec(),
                    ..GatePlanInput::default()
                },
            )
            .unwrap();
            assert_eq!(
                release.execution_order,
                cockpit_verification::gate_plan::full_gate_inventory(&manifest)
                    .unwrap()
                    .1
            );
            assert_eq!(
                release
                    .execution_order
                    .iter()
                    .filter(|id| *id == hosted_id)
                    .count(),
                1
            );
            if path == fixture {
                let report =
                    |plan: &Plan<'_>| serde_json::to_value(plan.report(&BTreeSet::new())).unwrap();
                for (host, runnable, target, selectors) in [
                    (
                        mac,
                        mac_id,
                        "repository_prechecks_regression",
                        &[
                            "candidate_diagnostic_binds_exact_cargo_evidence_without_authorizing_handoff",
                            "source_precheck_binds_exact_cargo_evidence_to_its_own_suite",
                        ][..],
                    ),
                    (linux, linux_id, "native_local_gate_dispatch", &[parity][..]),
                    (windows, "", "", &[][..]),
                ] {
                    plan.host = host;
                    let commands = plan.commands().collect::<Vec<_>>();
                    assert_eq!(commands.len(), if runnable.is_empty() { 0 } else { 1 });
                    if let Some((id, args)) = commands.first() {
                        assert_eq!(*id, runnable);
                        assert!(args.windows(2).any(|pair| pair == ["--test", target]));
                        let separator = args.iter().position(|arg| arg == "--exact").unwrap();
                        assert!(
                            args[separator + 1..]
                                .iter()
                                .map(String::as_str)
                                .eq(selectors.iter().copied())
                        );
                    }
                    let receipt = report(&plan);
                    let rows = receipt["requiredBehaviorEvidence"].as_array().unwrap();
                    assert_eq!(rows.len(), 2);
                    for row in rows {
                        let expected = if row["checkId"] == runnable {
                            "pending_execution"
                        } else {
                            "pending_required_native_host"
                        };
                        assert_eq!(row["state"], expected);
                    }
                }
                let direct = manifest
                    .gates
                    .iter()
                    .find(|gate| gate.id == "ci_manifest_regression")
                    .unwrap();
                assert!(direct.command.iter().all(|arg| arg != parity));
            } else {
                let command = plan
                    .commands()
                    .find_map(|(id, args)| (id == hosted_id).then_some(args))
                    .unwrap();
                if path == export {
                    assert!(
                        command
                            .windows(2)
                            .any(|pair| pair == ["--test", "verification_dispatch_contract"])
                    );
                    assert!(command.iter().any(|arg| arg == "diagnostic_single_suite_cannot_borrow_a_named_footer_or_official_evidence"));
                    assert!(command.iter().any(|arg| arg == "real_dispatcher_executes_one_fixed_case_and_keeps_its_receipt_diagnostic"));
                } else {
                    assert!(
                        command
                            .windows(2)
                            .any(|pair| pair == ["--test", "collaboration_rpc"])
                    );
                    assert!(command.iter().any(|arg| arg == "canonical_tool_contract_tests::environment_drift_record_requires_workflow_enrollment"));
                    assert!(command.iter().any(|arg| arg == "environment_drift_mcp_check_is_read_only_and_record_is_exact_and_idempotent"));
                }
            }
        }

        assert_release_test_only_behavior_routes(&manifest, &ordinary_gate_ids);
        assert_retained_amendment_behavior_route(&manifest);
        let mcp = ["crates/cockpit-mcp/tests/rpc/verification_execution.rs".into()];
        let gates = super::super::selected(&manifest, &manifest, &mcp).unwrap();
        let mut plan = Plan::discover(&manifest, &gates, &mcp, MANIFEST);
        plan.host = mac;
        assert!(plan.unmapped().is_empty());
        let commands = plan.commands().collect::<Vec<_>>();
        assert!(commands.iter().any(|(id, args)| {
            *id == "ci_hci_mcp_detected_verification_native"
                && args.iter().any(|arg| {
                    arg == "mcp_detected_cargo_test_reports_success_without_minting_unproved_reuse"
                })
        }));
        assert!(!commands.iter().flat_map(|(_, args)| args).any(|arg| {
            arg == "mcp_auto_verify_uses_the_same_profile_authorized_cross_process_service"
        }));

        let unregistered =
            ["crates/cockpit-cli/tests/support/unregistered_suite_evidence_neighbor.rs".into()];
        let gates = super::super::selected(&manifest, &manifest, &unregistered).unwrap();
        let plan = Plan::discover(&manifest, &gates, &unregistered, MANIFEST);
        assert_eq!(plan.unmapped(), [unregistered[0].as_str()]);
        assert_eq!(plan.commands().count(), 0);
        assert!(!plan.ready(&BTreeSet::new()));
    }

    fn assert_retained_amendment_behavior_route(manifest: &GateManifest) {
        let retained = "crates/cockpit-cli/tests/contract_amendment_retained_processes.rs";
        let helper = "crates/cockpit-cli/tests/contract_amendment_processes/process_fixtures.rs";
        let unknown = "crates/cockpit-cli/tests/contract_amendment_retained_unregistered.rs";
        let retained_id = "cli_contract_amendment_retained_pre_push";
        let full = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "conformance_contract_amendment_retained_processes")
            .unwrap();
        for input in [retained, helper] {
            let paths = [input.to_owned(), unknown.to_owned()];
            let gates = super::super::selected(manifest, manifest, &paths).unwrap();
            let plan = Plan::discover(manifest, &gates, &paths, MANIFEST);
            assert_eq!(plan.unmapped(), [unknown]);
            let commands = plan
                .commands()
                .filter(|(id, _)| *id == retained_id)
                .map(|(_, args)| args)
                .collect::<Vec<_>>();
            assert_eq!(commands, [full.command[1..].to_vec()]);
            assert!(!plan.ready(&BTreeSet::new()));
        }
    }

    fn assert_release_test_only_behavior_routes(
        manifest: &GateManifest,
        ordinary_gate_ids: &[String],
    ) {
        let release_paths = [
            "crates/cockpit-release/src/lib.rs",
            "crates/cockpit-release/src/release_native_test_lane.rs",
            "crates/cockpit-release/src/version_consistency/observed_tests.rs",
        ];
        let release_tests = [
            "release_native_test_lane::tests::registered_lanes_match_exactly_the_five_official_runner_pairs",
            "release_native_test_lane::tests::os_architecture_and_abi_must_match_independently",
            "version_consistency::observed_tests::observed_workspace_versions_apply_existing_locked_member_and_singularity_validation",
            "version_consistency::observed_tests::observed_workspace_versions_refuse_missing_and_duplicate_local_lock_rows",
        ];
        let dispatch_paths = [
            "crates/cockpit-verification/src/github_dispatch_identity.rs",
            "crates/cockpit-verification/src/github_dispatch_identity_tests.rs",
            "crates/cockpit-verification/src/github_dispatch_observation.rs",
            "crates/cockpit-verification/src/github_dispatch_observation_tests.rs",
        ];
        let dispatch_tests = [
            "github_dispatch_identity::tests::exact_api_run_path_actor_and_attempt_match_without_a_permission_decision",
            "github_dispatch_identity::tests::existing_lexical_owner_route_keeps_workflows_and_actors_separate",
            "github_dispatch_identity::tests::controller_and_candidate_are_independently_exact_lowercase_git_objects",
            "github_dispatch_observation::tests::diagnostics_match_distinct_source_and_controller_without_publisher_authority",
            "github_dispatch_observation::tests::rejects_foreign_identity_actor_and_attempt",
            "github_dispatch_observation::tests::phase_match_is_explicit_and_does_not_expand_formal_publication_auth",
        ];
        for (paths, id, package, tests) in [
            (
                &release_paths[..],
                "ci_workflow_acceptance_wiring_fixtures",
                "cockpit-release",
                &release_tests[..],
            ),
            (
                &dispatch_paths[..],
                "ci_workflow_execution_inventory",
                "cockpit-verification",
                &dispatch_tests[..],
            ),
        ] {
            for &path in paths {
                let changed = [path.into()];
                let gates = super::super::selected(manifest, manifest, &changed).unwrap();
                let plan = Plan::discover(manifest, &gates, &changed, MANIFEST);
                assert!(plan.unmapped().is_empty(), "{path}");
                assert!(!plan.ready(&BTreeSet::new()), "{path}");
                let command = plan
                    .commands()
                    .find_map(|(key, command)| (key == id).then_some(command))
                    .unwrap();
                assert!(command.windows(2).any(|pair| pair == ["-p", package]));
                for test in tests {
                    assert_eq!(
                        command.iter().filter(|arg| *arg == test).count(),
                        1,
                        "{path}: {test}"
                    );
                }
                let change = [ChangedPath {
                    path: path.into(),
                    kind: ChangeKind::Modified,
                }];
                let ci =
                    select_manifest_development_gates(manifest, ordinary_gate_ids, &change, false);
                assert!(ci.gate_ids.iter().any(|key| key == id), "{path}");
                let release = plan_gate_route(
                    manifest,
                    &GatePlanInput {
                        stage: "release".into(),
                        changed_paths: changed.to_vec(),
                        ..GatePlanInput::default()
                    },
                )
                .unwrap();
                assert_eq!(
                    release
                        .execution_order
                        .iter()
                        .filter(|key| *key == id)
                        .count(),
                    1
                );
            }
        }
        let changed = ["crates/cockpit-verification/src/release_diagnostic_terminal.rs".into()];
        let gates = super::super::selected(manifest, manifest, &changed).unwrap();
        let mut plan = Plan::discover(manifest, &gates, &changed, MANIFEST);
        let ids = [
            "linux_release_diagnostic_terminal_pre_push",
            "windows_release_diagnostic_terminal_pre_push",
        ];
        let names = [
            "release_diagnostic_terminal::tests::actual_fresh_owned_platform_child_reaches_legacy_success_and_keeps_unknown_red",
            "release_diagnostic_terminal::tests::owned_diagnostic_child_requires_exact_terminal_and_refuses_truncation_or_cross_command",
        ];
        assert!(plan.unmapped().is_empty());
        for (host, wanted) in [
            (
                NativeExecutionHost::from_target_facts("linux", "x86_64", true),
                Some(ids[0]),
            ),
            (
                NativeExecutionHost::from_target_facts("windows", "x86_64", false),
                Some(ids[1]),
            ),
            (
                NativeExecutionHost::from_target_facts("macos", "x86_64", false),
                None,
            ),
        ] {
            plan.host = host;
            let local = plan
                .commands()
                .filter(|(id, _)| ids.contains(id))
                .collect::<Vec<_>>();
            assert_eq!(local.len(), usize::from(wanted.is_some()));
            if let Some(id) = wanted {
                assert_eq!(local[0].0, id);
                assert!(
                    local[0]
                        .1
                        .windows(2)
                        .any(|pair| pair == ["-p", "cockpit-verification"])
                );
                for name in names {
                    assert_eq!(
                        local[0].1.iter().filter(|arg| arg.as_str() == name).count(),
                        1
                    );
                }
            }
            let report = serde_json::to_value(plan.report(&BTreeSet::new())).unwrap();
            let rows = report["requiredBehaviorEvidence"].as_array().unwrap();
            for id in ids {
                let row = rows.iter().find(|row| row["checkId"] == id).unwrap();
                assert_eq!(
                    row["state"],
                    if Some(id) == wanted {
                        "pending_execution"
                    } else {
                        "pending_required_native_host"
                    }
                );
            }
        }
    }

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
