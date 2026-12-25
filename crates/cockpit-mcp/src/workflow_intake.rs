use super::*;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Effect {
    Governance,
    DerivedCache,
    SupplementalEvidence,
    Local,
    Execution,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Listed {
    Start,
    Outcome,
    Knowledge,
    Freeze,
    MaterialReviewRecord,
    LegacyCloseoutSourceRecord,
    Recover,
    Controls,
    ArchiveSettlement,
    Verify,
    Parallel,
    Coordination,
    Environment,
}

#[derive(Clone, Copy)]
struct Obligation {
    effect: Effect,
    action: &'static str,
    gate: Option<&'static str>,
    proof: Option<&'static str>,
}

impl Obligation {
    const fn pending(effect: Effect, action: &'static str) -> Self {
        Self {
            effect,
            action,
            gate: None,
            proof: None,
        }
    }

    const fn covered(
        effect: Effect,
        action: &'static str,
        gate: &'static str,
        proof: Option<&'static str>,
    ) -> Self {
        Self {
            effect,
            action,
            gate: Some(gate),
            proof,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Boundary(BoundaryKind);

#[derive(Clone, Copy)]
enum BoundaryKind {
    Observed,
    Tracked(Obligation),
    Mixed(Listed),
}

impl Boundary {
    pub(super) const OBSERVED: Self = Self(BoundaryKind::Observed);
    pub(super) const fn covered(
        effect: Effect,
        action: &'static str,
        gate: &'static str,
        proof: &'static str,
    ) -> Self {
        Self(BoundaryKind::Tracked(Obligation::covered(
            effect,
            action,
            gate,
            Some(proof),
        )))
    }

    pub(super) const fn supplemental_evidence(action: &'static str, gate: &'static str) -> Self {
        Self(BoundaryKind::Tracked(Obligation::covered(
            Effect::SupplementalEvidence,
            action,
            gate,
            None,
        )))
    }

    pub(super) const fn mixed(listed: Listed) -> Self {
        Self(BoundaryKind::Mixed(listed))
    }
}

fn obligations(tool: ToolName, boundary: Boundary) -> Vec<Obligation> {
    use Effect::*;
    use Listed::*;
    use Obligation as O;

    let scope_proof = "crates/cockpit-core/tests/formal/scope_path_classification.rs";
    match boundary.0 {
        BoundaryKind::Observed => vec![],
        BoundaryKind::Tracked(obligation) => vec![obligation],
        BoundaryKind::Mixed(Start) => vec![
            O::covered(
                Governance,
                "prepared start",
                "ci_hci_prepared_start_mcp",
                Some("crates/cockpit-core/tests/formal/governance_reachability.rs"),
            ),
            O::covered(
                Governance,
                "unprepared start: exact scaffold resume and completed replay",
                "ci_hci_unprepared_start_mcp_intake",
                Some("crates/cockpit-repository/tests/formal/unprepared_start_scaffold.rs"),
            ),
            O::covered(
                Governance,
                "unprepared start: initial source activation or refuse changed existing declaration",
                "ci_hci_mcp_initial_activation_source_selection",
                Some(
                    "crates/cockpit-repository/tests/formal/initial_activation_source_selection.rs",
                ),
            ),
        ],
        BoundaryKind::Mixed(Outcome) => vec![O::covered(
            Execution,
            "explicit delivery",
            "ci_hci_outcome_host_entry",
            Some("crates/cockpit-agent/tests/formal/outcome_host_io.rs"),
        )],
        BoundaryKind::Mixed(Knowledge) => vec![O::covered(
            DerivedCache,
            "index materialization",
            "ci_hci_mcp_derived_knowledge_cache",
            None,
        )],
        BoundaryKind::Mixed(Freeze) => vec![
            O::covered(
                Governance,
                "apply freeze plan: first publication",
                "ci_hci_mcp_material_first_publication",
                Some(
                    "crates/cockpit-repository/tests/formal/material_candidate_first_publication.rs",
                ),
            ),
            O::covered(
                Governance,
                "apply freeze plan: exact published replay",
                "ci_hci_mcp_material_candidate_binding",
                Some("crates/cockpit-repository/tests/formal/material_candidate_replay.rs"),
            ),
        ],
        BoundaryKind::Mixed(MaterialReviewRecord) => vec![
            O::covered(
                Governance,
                "record material review: current receipt refusal and stale replacement admission",
                "ci_hci_mcp_material_review_record",
                Some("crates/cockpit-repository/tests/formal/material_review_record.rs"),
            ),
            O::covered(
                Governance,
                "record material review: exact intent and sidecar resume or unjournaled refusal",
                "ci_hci_material_review_intent_resume",
                Some("crates/cockpit-repository/tests/formal/material_review_record.rs"),
            ),
            O::covered(
                Governance,
                "record material review: post-Summary private intent cleanup",
                "ci_hci_material_review_intent_resume",
                Some("crates/cockpit-repository/tests/formal/material_review_record.rs"),
            ),
        ],
        BoundaryKind::Mixed(LegacyCloseoutSourceRecord) => vec![
            O::covered(
                Governance,
                "legacy root register and exact resume",
                "ci_hci_mcp_legacy_closeout_root_record",
                Some("crates/cockpit-repository/tests/formal/legacy_closeout_root_record.rs"),
            ),
            O::covered(
                Governance,
                "legacy closeout extension",
                "ci_hci_mcp_legacy_closeout_extension",
                Some("crates/cockpit-repository/tests/formal/legacy_closeout_extension_record.rs"),
            ),
            O::covered(
                Governance,
                "legacy closeout extension resume",
                "ci_hci_mcp_legacy_closeout_extension",
                Some("crates/cockpit-repository/tests/formal/legacy_closeout_extension_record.rs"),
            ),
        ],
        BoundaryKind::Mixed(Recover) => vec![
            O::covered(
                Governance,
                "retry",
                "ci_hci_mcp_work_item_retry_summary",
                Some("crates/cockpit-repository/tests/formal/work_item_retry_summary.rs"),
            ),
            O::covered(
                Governance,
                "successor",
                "ci_hci_mcp_successor_recovery",
                Some("crates/cockpit-repository/tests/formal/successor_projection_member.rs"),
            ),
            O::covered(
                Governance,
                "supersede",
                "ci_hci_mcp_supersede_recovery",
                Some("crates/cockpit-repository/tests/formal/supersede_recovery_binding.rs"),
            ),
        ],
        BoundaryKind::Mixed(Controls) => vec![
            O::covered(
                Governance,
                "archive recovery decision",
                "ci_hci_mcp_archived_recovery_decision_record",
                Some("crates/cockpit-repository/tests/formal/archived_recovery_decision_record.rs"),
            ),
            O::covered(
                Governance,
                "task authorization termination",
                "ci_hci_mcp_single_grant_termination",
                Some("crates/cockpit-repository/tests/formal/single_grant_termination.rs"),
            ),
            O::covered(
                Governance,
                "preflight decision evidence",
                "ci_hci_mcp_preflight_review_receipt",
                Some("crates/cockpit-repository/tests/formal/preflight_review_receipt_binding.rs"),
            ),
            O::covered(
                Governance,
                "test finding review",
                "ci_hci_mcp_test_finding_review_record",
                Some("crates/cockpit-repository/tests/formal/test_finding_review_record.rs"),
            ),
            O::covered(
                Governance,
                "scenario coverage only",
                "ci_hci_mcp_scenario_coverage_record",
                Some("crates/cockpit-repository/tests/formal/scenario_coverage_record.rs"),
            ),
            O::covered(
                Governance,
                "evidence classes only",
                "ci_hci_mcp_evidence_class_record",
                Some("crates/cockpit-repository/tests/formal/evidence_class_record.rs"),
            ),
            O::covered(
                Governance,
                "final dimensions only",
                "ci_hci_mcp_final_dimensions_control_boundary",
                Some("crates/cockpit-repository/tests/formal/final_dimensions_context.rs"),
            ),
            O::covered(
                Governance,
                "mixed decision and controls",
                "ci_hci_mcp_mixed_governance_publication",
                Some("crates/cockpit-repository/tests/formal/mixed_governance_publication.rs"),
            ),
            O::covered(
                Governance,
                "acceptance evidence only",
                "ci_hci_mcp_acceptance_control_binding",
                Some("crates/cockpit-repository/tests/formal/acceptance_control_binding.rs"),
            ),
            O::covered(
                Governance,
                "intent alignment only",
                "ci_hci_mcp_intent_alignment_control",
                Some("crates/cockpit-repository/tests/formal/intent_alignment_control_record.rs"),
            ),
            O::covered(
                Governance,
                "standard governance controls",
                "ci_hci_mcp_standard_controls_atomic_projection",
                Some("crates/cockpit-repository/tests/formal/intent_alignment_control_record.rs"),
            ),
        ],
        BoundaryKind::Mixed(ArchiveSettlement) => {
            vec![registered_recovery(tool, PROTECTED_ARCHIVE_SETTLEMENT.step)]
        }
        BoundaryKind::Mixed(Verify) => vec![
            registered_recovery(tool, RETAINED_VERIFICATION_RECORD.step),
            O::covered(
                Governance,
                "work-item plan rejection receipt",
                "ci_hci_scope_old_green_mcp",
                Some(scope_proof),
            ),
            O::covered(
                Execution,
                "explicit command execution",
                "ci_hci_mcp_explicit_verification_admission",
                Some("crates/cockpit-verification/tests/formal/ordinary_verification_reuse.rs"),
            ),
            O::covered(
                Execution,
                "detected command execution",
                "ci_hci_mcp_detected_verification_native",
                Some("crates/cockpit-verification/tests/formal/ordinary_verification_reuse.rs"),
            ),
        ],
        BoundaryKind::Mixed(Parallel) => vec![O::covered(
            Governance,
            "mutate slot lease (acquire/release)",
            "ci_hci_mcp_parallel_slot_entry",
            Some("crates/cockpit-repository/tests/formal/parallel_slot_identity.rs"),
        )],
        BoundaryKind::Mixed(Coordination) => vec![
            O::covered(
                Governance,
                "register",
                "ci_hci_mcp_coordination_registration_binding",
                Some("crates/cockpit-repository/tests/formal/coordination_registration_route.rs"),
            ),
            O::covered(
                Governance,
                "publish-outcome",
                "ci_hci_mcp_coordination_publish_outcome_binding",
                Some("crates/cockpit-repository/tests/formal/outcome_publication_binding.rs"),
            ),
            O::covered(
                Governance,
                "report-impact",
                "ci_hci_mcp_coordination_impact_binding",
                Some("crates/cockpit-repository/tests/formal/coordination_impact_binding.rs"),
            ),
            O::covered(
                Governance,
                "request-pause",
                "ci_hci_mcp_coordination_pause_request",
                Some("crates/cockpit-repository/tests/formal/coordination_pause_request.rs"),
            ),
            O::covered(
                Governance,
                "track-unknown-composition",
                "ci_hci_mcp_coordination_track_unknown",
                Some("crates/cockpit-repository/tests/formal/coordination_tracking_binding.rs"),
            ),
            O::covered(
                Governance,
                "pause-unknown-composition",
                "ci_hci_mcp_pause_unconfirmed_refusal",
                Some(
                    "crates/cockpit-repository/tests/formal/coordination_confirmed_pause_binding.rs",
                ),
            ),
            O::covered(
                Governance,
                "acknowledge",
                "ci_hci_mcp_coordination_acknowledge_binding",
                Some("crates/cockpit-repository/tests/formal/coordination_acknowledge_binding.rs"),
            ),
            O::covered(
                Governance,
                "resume",
                "ci_hci_mcp_coordination_resume_binding",
                Some("crates/cockpit-repository/tests/formal/coordination_resume_binding.rs"),
            ),
            O::covered(
                Governance,
                "recover",
                "ci_hci_mcp_coordination_recover_binding",
                Some("crates/cockpit-repository/tests/formal/coordination_recovery_binding.rs"),
            ),
        ],
        BoundaryKind::Mixed(Environment) => match tool.workflow_enrollment() {
            Some(entry) => vec![O::covered(
                Governance,
                entry.action,
                entry.gate,
                Some(entry.proof),
            )],
            None => vec![O::pending(Governance, "record")],
        },
    }
}

fn registered_recovery(tool: ToolName, expected_step: &'static str) -> Obligation {
    match tool.workflow_enrollment() {
        Some(entry) if entry.action == expected_step => Obligation::covered(
            Effect::Governance,
            entry.action,
            entry.gate,
            Some(entry.proof),
        ),
        _ => Obligation::pending(Effect::Governance, expected_step),
    }
}

fn decoded_action(call: &ToolCall<'_>) -> Option<&'static str> {
    match call {
        ToolCall::WorkItemStart(input) => Some(if input.prepare {
            "prepared start"
        } else {
            "unprepared start"
        }),
        ToolCall::WorkItemOutcome(OutcomeInput { delivery, .. }) => {
            delivery.then_some("explicit delivery")
        }
        ToolCall::KnowledgeQuery(input) => match input {
            KnowledgeInput::Experience(..) => None,
            KnowledgeInput::Index(..) => Some("index materialization"),
        },
        ToolCall::WorkItemMaterialCandidateFreeze(input) => match input {
            FreezeInput::Plan(..) => None,
            FreezeInput::Apply(..) => Some("apply freeze plan"),
        },
        ToolCall::WorkItemMaterialReviewRecord(..) => Some("record material review"),
        ToolCall::WorkItemLegacyCloseoutSourceRecord(_, plan) => {
            use cockpit_protocol::LegacyCloseoutSourceOperation::*;
            match plan.operation {
                Register | Resume => Some("legacy root register and exact resume"),
                Extend => Some("legacy closeout extension"),
                ResumeExtension => Some("legacy closeout extension resume"),
            }
        }
        ToolCall::WorkItemRecover(_, receipt) => {
            match receipt.get("decision").and_then(Value::as_str) {
                Some("retry") => Some("retry"),
                Some("successor") => Some("successor"),
                Some("supersede") => Some("supersede"),
                _ => None,
            }
        }
        ToolCall::WorkItemControls(_, controls) => {
            if controls.get("archivedRecoveryPlan").is_some() {
                None
            } else if controls.get("archivedRecoveryDecision").is_some() {
                Some("archive recovery decision")
            } else if controls.get("taskAuthorizationTermination").is_some() {
                Some("task authorization termination")
            } else if controls
                .as_object()
                .is_some_and(|object| object.len() == 1 && object.contains_key("decisionEvidence"))
            {
                Some("preflight decision evidence")
            } else if controls.get("testFindingReview").is_some() {
                Some("test finding review")
            } else if controls
                .as_object()
                .is_some_and(|object| object.len() == 1 && object.contains_key("scenarioCoverage"))
            {
                Some("scenario coverage only")
            } else if controls
                .as_object()
                .is_some_and(|object| object.len() == 1 && object.contains_key("evidenceClasses"))
            {
                Some("evidence classes only")
            } else if controls
                .as_object()
                .is_some_and(|object| object.len() == 1 && object.contains_key("finalDimensions"))
            {
                Some("final dimensions only")
            } else if controls.as_object().is_some_and(|object| {
                object.len() == 1 && object.contains_key("acceptanceEvidence")
            }) {
                Some("acceptance evidence only")
            } else if controls
                .as_object()
                .is_some_and(|object| object.len() == 1 && object.contains_key("intentAlignment"))
            {
                Some("intent alignment only")
            } else if controls.get("decisionEvidence").is_some() {
                Some("mixed decision and controls")
            } else {
                Some("standard governance controls")
            }
        }
        ToolCall::WorkItemSettleArchive(_, Some(_)) => Some(PROTECTED_ARCHIVE_SETTLEMENT.step),
        ToolCall::WorkItemSettleArchive(_, None) => None,
        ToolCall::Verify(input) => match input {
            VerifyInput::RecordExisting { .. } => Some(RETAINED_VERIFICATION_RECORD.step),
            VerifyInput::Declared { .. } => None,
            VerifyInput::Command {
                work_item_id,
                plan_only,
                program,
                ..
            } => match (work_item_id.is_some(), *plan_only, program.is_some()) {
                (true, true, _) => Some("work-item plan rejection receipt"),
                (false, true, _) => None,
                (_, false, true) => Some("explicit command execution"),
                (_, false, false) => Some("detected command execution"),
            },
        },
        ToolCall::WorkItemParallel(input) => match input {
            ParallelInput::Inspect(..) | ParallelInput::List => None,
            ParallelInput::Acquire(..) | ParallelInput::Release(..) => {
                Some("mutate slot lease (acquire/release)")
            }
        },
        ToolCall::WorkItemCoordination(input) => match input {
            CoordinationInput::Inspect => None,
            CoordinationInput::Register(..) => Some("register"),
            CoordinationInput::Publish(..) => Some("publish-outcome"),
            CoordinationInput::Impact(..) => Some("report-impact"),
            CoordinationInput::RequestPause(..) => Some("request-pause"),
            CoordinationInput::UnknownComposition(_, _, false) => Some("track-unknown-composition"),
            CoordinationInput::UnknownComposition(_, _, true) => Some("pause-unknown-composition"),
            CoordinationInput::Acknowledge(..) => Some("acknowledge"),
            CoordinationInput::Resume(..) => Some("resume"),
            CoordinationInput::Recover(..) => Some("recover"),
        },
        ToolCall::WorkItemEnvironmentDrift { mode, .. } => match mode {
            EnvironmentDriftMode::Check => None,
            EnvironmentDriftMode::Record(..) => Some("record"),
        },
        _ => None,
    }
}

fn explicitly_read_only_mixed_call(call: &ToolCall<'_>) -> bool {
    match call {
        ToolCall::WorkItemOutcome(OutcomeInput {
            delivery: false, ..
        })
        | ToolCall::KnowledgeQuery(KnowledgeInput::Experience(..))
        | ToolCall::WorkItemMaterialCandidateFreeze(FreezeInput::Plan(..))
        | ToolCall::WorkItemSettleArchive(_, None)
        | ToolCall::Verify(VerifyInput::Declared { .. })
        | ToolCall::Verify(VerifyInput::Command {
            work_item_id: None,
            plan_only: true,
            ..
        })
        | ToolCall::WorkItemParallel(ParallelInput::Inspect(..) | ParallelInput::List)
        | ToolCall::WorkItemCoordination(CoordinationInput::Inspect)
        | ToolCall::WorkItemEnvironmentDrift {
            mode: EnvironmentDriftMode::Check,
            ..
        } => true,
        ToolCall::WorkItemControls(_, controls) => controls.get("archivedRecoveryPlan").is_some(),
        _ => false,
    }
}

fn decoded_has_declared_mode(call: &ToolCall<'_>) -> bool {
    let tool = call.tool();
    let boundary = tool.workflow_boundary();
    let action = decoded_action(call);
    match (boundary.0, action) {
        (BoundaryKind::Mixed(_), Some(action)) => {
            obligations(tool, boundary).iter().any(|obligation| {
                obligation.action == action
                    || obligation
                        .action
                        .strip_prefix(action)
                        .is_some_and(|stage| stage.starts_with(": "))
            })
        }
        (BoundaryKind::Mixed(_), None) => explicitly_read_only_mixed_call(call),
        (_, None) => true,
        (_, Some(_)) => false,
    }
}

#[test]
fn conditional_modes_follow_the_actual_mcp_decoder() {
    for (tool, arguments, expected) in [
        (
            ToolName::KnowledgeQuery,
            json!({"topic":"fixture"}),
            Some("index materialization"),
        ),
        (ToolName::KnowledgeQuery, json!({"view":"experience"}), None),
        (
            ToolName::WorkItemRecover,
            json!({"workItemId":"WI-X","receipt":{"decision":"supersede"}}),
            Some("supersede"),
        ),
        (
            ToolName::WorkItemRecover,
            json!({"workItemId":"WI-X","receipt":{"decision":"successor"}}),
            Some("successor"),
        ),
        (
            ToolName::WorkItemRecover,
            json!({"workItemId":"WI-X","receipt":{"decision":"retry"}}),
            Some("retry"),
        ),
        (
            ToolName::WorkItemOutcome,
            json!({"workItemId":"WI-X","delivery":true}),
            Some("explicit delivery"),
        ),
        (
            ToolName::WorkItemOutcome,
            json!({"workItemId":"WI-X"}),
            None,
        ),
        (
            ToolName::WorkItemEnvironmentDrift,
            json!({"workItemId":"WI-X","generation":1,"action":"record"}),
            Some("record"),
        ),
        (
            ToolName::WorkItemEnvironmentDrift,
            json!({"workItemId":"WI-X","generation":1,"action":"check"}),
            None,
        ),
    ] {
        let decoded = decode_tool_arguments(tool, &arguments).expect("canonical request");
        assert_eq!(decoded.call.tool(), tool);
        assert_eq!(decoded_action(&decoded.call), expected);
        assert!(
            decoded_has_declared_mode(&decoded.call),
            "{tool:?}: {expected:?}"
        );
    }
    let tool = ToolName::WorkItemControls;
    for (controls, expected) in [
        (json!({"archivedRecoveryPlan": {}}), None),
        (
            json!({"archivedRecoveryDecision": {}}),
            Some("archive recovery decision"),
        ),
        (
            json!({"taskAuthorizationTermination": {}}),
            Some("task authorization termination"),
        ),
        (
            json!({"decisionEvidence": {}}),
            Some("preflight decision evidence"),
        ),
        (
            json!({"testFindingReview": {}}),
            Some("test finding review"),
        ),
        (
            json!({"scenarioCoverage": [{
                "scenario": "bounded", "required": true, "status": "unverified",
                "evidence": [], "expected": "bounded result", "verificationPlan": "git diff --check"
            }]}),
            Some("scenario coverage only"),
        ),
        (
            json!({"evidenceClasses": []}),
            Some("evidence classes only"),
        ),
        (
            json!({"finalDimensions": null}),
            Some("final dimensions only"),
        ),
        (
            json!({"decisionEvidence": {}, "acceptanceEvidence": []}),
            Some("mixed decision and controls"),
        ),
        (
            json!({"acceptanceEvidence": []}),
            Some("acceptance evidence only"),
        ),
        (
            json!({"intentAlignment": null}),
            Some("intent alignment only"),
        ),
        (
            json!({"scenarioCoverage": [], "evidenceClasses": []}),
            Some("standard governance controls"),
        ),
    ] {
        let arguments = json!({"workItemId": "WI-X", "controls": controls});
        let decoded = decode_tool_arguments(tool, &arguments).expect("canonical controls syntax");
        assert_eq!(decoded_action(&decoded.call), expected);
        assert!(decoded_has_declared_mode(&decoded.call), "{expected:?}");
    }
    let tool = ToolName::WorkItemCoordination;
    for (arguments, expected) in [
        (json!({"action":"inspect"}), None),
        (
            json!({"action":"publish-outcome","providerWorkItemId":"WI-X","providerGeneration":1,"outcomeId":"output"}),
            Some("publish-outcome"),
        ),
        (
            json!({"action":"track-unknown-composition","workItemId":"WI-X","attemptId":"attempt"}),
            Some("track-unknown-composition"),
        ),
        (
            json!({"action":"pause-unknown-composition","workItemId":"WI-X","attemptId":"attempt"}),
            Some("pause-unknown-composition"),
        ),
        (
            json!({"action":"acknowledge","requestId":"request","state":"safely_paused"}),
            Some("acknowledge"),
        ),
        (
            json!({"action":"resume","workItemId":"WI-X","generation":1}),
            Some("resume"),
        ),
        (
            json!({"action":"recover","eventId":"event","consumerWorkItemId":"WI-X","consumerGeneration":1}),
            Some("recover"),
        ),
    ] {
        let decoded =
            decode_tool_arguments(tool, &arguments).expect("canonical coordination action");
        assert_eq!(decoded_action(&decoded.call), expected);
        assert!(decoded_has_declared_mode(&decoded.call), "{expected:?}");
    }
}

fn issues(
    tool: ToolName,
    boundary: Boundary,
    gates: &BTreeSet<String>,
    source_root: &Path,
) -> Vec<String> {
    obligations(tool, boundary)
        .into_iter()
        .filter_map(|obligation| {
            let reason = match obligation.gate {
                None => "missing native workflow enrollment",
                Some(gate) if !gates.contains(gate) => "native gate is not registered",
                Some(_)
                    if matches!(obligation.effect, Effect::Governance | Effect::Execution)
                        && obligation.proof.is_none() =>
                {
                    "missing workflow proof"
                }
                Some(_)
                    if obligation
                        .proof
                        .is_some_and(|path| !source_root.join(path).is_file()) =>
                {
                    "formal root is missing"
                }
                Some(_) => return None,
            };
            Some(format!(
                "{}/{} ({:?}): {reason}",
                tool.name(),
                obligation.action,
                obligation.effect
            ))
        })
        .collect()
}

#[cfg(test)]
#[path = "workflow_intake/authority_gate.rs"]
mod authority_gate;

fn manifests() -> (BTreeSet<String>, std::path::PathBuf) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let content =
        std::fs::read(root.join("tests/ci/repository_gate_manifest.json")).expect("gate manifest");
    let manifest: Value = serde_json::from_slice(&content).expect("parse current gate manifest");
    let mut gates = BTreeSet::new();
    for gate in manifest["gates"].as_array().expect("gate array") {
        let id = gate["id"].as_str().expect("gate ID");
        assert!(gates.insert(id.to_owned()), "duplicate gate {id}");
    }
    (gates, root)
}

fn inventory_issues(gates: &BTreeSet<String>, root: &Path) -> Vec<String> {
    ToolName::ALL
        .iter()
        .copied()
        .flat_map(|tool| issues(tool, tool.workflow_boundary(), gates, root))
        .collect()
}

#[test]
fn all_mcp_workflow_intakes_are_enrolled() {
    let (gates, root) = manifests();
    let mut issues = inventory_issues(&gates, &root);
    issues.extend(authority_gate::check_current(&root));
    assert!(
        issues.is_empty(),
        "MCP workflow intake coverage gaps:\n{}",
        issues.join("\n")
    );
}

#[test]
fn execution_enrollment_requires_proof_even_with_a_registered_native_gate() {
    let (gates, root) = manifests();
    let boundary = Boundary(BoundaryKind::Tracked(Obligation::covered(
        Effect::Execution,
        "composition worktree and execution",
        "ci_hci_composition_launch_custody",
        None,
    )));
    assert_eq!(
        issues(ToolName::WorkItemComposition, boundary, &gates, &root),
        [
            "work_item_composition/composition worktree and execution (Execution): missing workflow proof"
        ]
    );
}

#[test]
fn missing_native_gate_for_a_real_record_intake_is_rejected() {
    let (mut gates, root) = manifests();
    let tool_name = "work_item_environment_drift";
    let tool = ToolName::parse(tool_name).expect("real production MCP tool remains available");
    let arguments = json!({"workItemId":"WI-X","generation":1,"action":"record"});
    let decoded = decode_tool_arguments(tool, &arguments).expect("real MCP record mode");
    assert_eq!(decoded.call.tool(), tool);
    assert_eq!(decoded_action(&decoded.call), Some("record"));
    assert!(decoded_has_declared_mode(&decoded.call));
    assert!(inventory_issues(&gates, &root).is_empty());
    assert!(gates.remove("ci_hci_mcp_environment_drift_enrollment"));
    assert_eq!(
        inventory_issues(&gates, &root),
        ["work_item_environment_drift/record (Governance): native gate is not registered"]
    );
}

#[test]
fn protected_archive_apply_requires_its_exact_recovery_mode() {
    let tool = ToolName::WorkItemSettleArchive;
    let plan_input = json!({"workItemId":"WI-X"});
    let plan = decode_tool_arguments(tool, &plan_input).unwrap();
    assert_eq!(decoded_action(&plan.call), None);
    let request = json!({
        "workItemId":"WI-X",
        "action":"apply",
        "settlementBindingDigest":format!("sha256:{}", "a".repeat(64)),
    });
    let apply = decode_tool_arguments(tool, &request).unwrap();
    assert!(matches!(
        apply.call,
        ToolCall::WorkItemSettleArchive(_, Some(_))
    ));
    assert_eq!(
        decoded_action(&apply.call),
        Some(PROTECTED_ARCHIVE_SETTLEMENT.step)
    );
    assert!(decoded_has_declared_mode(&apply.call));
    assert!(decoded_has_declared_mode(&plan.call));
    let enrollment = tool.workflow_enrollment().unwrap();
    assert_eq!(enrollment.gate, PROTECTED_ARCHIVE_SETTLEMENT.gate);
    assert_eq!(enrollment.proof, PROTECTED_ARCHIVE_SETTLEMENT.proof);
    let (mut gates, root) = manifests();
    assert!(issues(tool, tool.workflow_boundary(), &gates, &root).is_empty());
    assert!(gates.remove(PROTECTED_ARCHIVE_SETTLEMENT.gate));
    assert_eq!(
        issues(tool, tool.workflow_boundary(), &gates, &root),
        [
            "work_item_settle_archive/apply protected archive settlement (Governance): native gate is not registered"
        ]
    );
    let undeclared = json!({"workItemId":"WI-X","receipt":{"decision":"unknown"}});
    let decoded = decode_tool_arguments(ToolName::WorkItemRecover, &undeclared).unwrap();
    assert_eq!(decoded_action(&decoded.call), None);
    assert!(
        !decoded_has_declared_mode(&decoded.call),
        "unclassified accepted request is not a read-only mode"
    );
    let missing_ticket = json!({"workItemId":"WI-X","action":"apply"});
    assert!(decode_tool_arguments(tool, &missing_ticket).is_err());

    let retained =
        json!({"workItemId":"WI-X","recordExistingAttempt":format!("sha256:{}", "b".repeat(64))});
    let verify = decode_tool_arguments(ToolName::Verify, &retained).unwrap();
    assert_eq!(
        decoded_action(&verify.call),
        Some(RETAINED_VERIFICATION_RECORD.step)
    );
    assert!(decoded_has_declared_mode(&verify.call));
    let entry = ToolName::Verify.workflow_enrollment().unwrap();
    assert_eq!(entry.gate, RETAINED_VERIFICATION_RECORD.gate);
    assert_eq!(entry.proof, RETAINED_VERIFICATION_RECORD.proof);
    let manifest: Value = serde_json::from_slice(
        &std::fs::read(root.join("tests/ci/repository_gate_manifest.json")).unwrap(),
    )
    .unwrap();
    let rows = manifest["gates"].as_array().unwrap();
    for contract in [PROTECTED_ARCHIVE_SETTLEMENT, RETAINED_VERIFICATION_RECORD] {
        let visible = contract
            .visible_evidence
            .expect("real public recovery evidence");
        let covered = |rows: &[Value]| {
            root.join(visible.proof).is_file()
                && rows
                    .iter()
                    .filter(|row| {
                        visible.matches(
                            row["id"].as_str().unwrap_or_default(),
                            row["command"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_str),
                            row["impactInputs"]
                                .as_array()
                                .into_iter()
                                .flatten()
                                .filter_map(Value::as_str),
                        )
                    })
                    .count()
                    == 1
        };
        assert!(
            covered(rows),
            "missing public evidence binding: {}",
            contract.step
        );
        let mut wrong_proof = rows.clone();
        let row = wrong_proof
            .iter_mut()
            .find(|row| row["id"].as_str() == Some(visible.gate))
            .unwrap();
        row["impactInputs"]
            .as_array_mut()
            .unwrap()
            .retain(|path| path.as_str() != Some(visible.proof));
        assert!(
            !covered(&wrong_proof),
            "unbound public evidence proof looked valid"
        );
    }
    assert!(matches!(
        RETAINED_VERIFICATION_RECORD.credential,
        cockpit_interface::recovery_workflow::RecoveryCredential::AuthorizedStatus {
            cli_status: "work-item status",
            mcp_status: "work_item_status",
            binding: "attemptId"
        }
    ));
    let source = json!({"workItemId":"WI-X"});
    let caller_status = decode_tool_arguments(ToolName::WorkItemStatus, &source).unwrap();
    assert_eq!(caller_status.call.tool(), ToolName::WorkItemStatus);
}
