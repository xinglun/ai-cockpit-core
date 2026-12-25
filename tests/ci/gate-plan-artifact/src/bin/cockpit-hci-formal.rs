use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
};

#[path = "../tested_impact.rs"]
mod tested_impact;
use tested_impact::is_commit_id;
#[cfg(test)]
#[path = "../tested_impact_revision_git.rs"]
mod tested_impact_revision_git;

#[path = "../../../../../crates/cockpit-verification/src/gate_scope_matching.rs"]
mod gate_scope_matching;
#[path = "../../../../../crates/cockpit-verification/src/gate_wire_schema.rs"]
mod gate_wire_schema;
#[path = "../../../../../crates/cockpit-verification/src/incremental_impact/hosted_hci.rs"]
mod hosted_hci;
#[path = "../../../../../crates/cockpit-verification/src/incremental_impact/selection.rs"]
mod selection;
#[path = "../../../../../crates/cockpit-verification/src/incremental_impact/skip_rule.rs"]
mod skip_rule;
use hosted_hci::{
    HostedHciImpact, hosted_hci_impact, supports_hosted_impact_stage, unchanged_hci_witness,
};

#[cfg(test)]
#[path = "cockpit_hci_formal/bounded_phase_tests.rs"]
mod bounded_phase_tests;

#[path = "cockpit_hci_formal/impact_observation_rule.rs"]
mod impact_observation_rule;
use impact_observation_rule::observed_impact_or_failure;

#[path = "cockpit_hci_formal/blob_custody.rs"]
mod blob_custody;
use blob_custody::bind_blob_command;

#[path = "cockpit_hci_formal/bounded_child.rs"]
mod bounded_child;
#[path = "../../../hci_formal_budget.rs"]
mod hci_formal_budget;
#[path = "cockpit_hci_formal/phase_report.rs"]
mod phase_report;
#[path = "cockpit_hci_formal/proof_phase_diagnostic.rs"]
mod proof_phase_diagnostic;
#[path = "cockpit_hci_formal/proof_rustup.rs"]
mod proof_rustup;
#[path = "cockpit_hci_formal/proof_schedule.rs"]
mod proof_schedule;
#[path = "cockpit_hci_formal/review_admission.rs"]
mod review_admission;
#[path = "cockpit_hci_formal/run.rs"]
mod run;
#[cfg(test)]
use bounded_child::check_output;
use bounded_child::{Deadline, capture, check_output_until};

#[path = "../../../../../crates/cockpit-cli/src/mixed_governance_paired_contract.rs"]
mod mixed_governance_paired_contract;

#[path = "cockpit_hci_formal/native_gates.rs"]
mod native_gates;
use native_gates::{EXPLICIT_EXACT_GATES, GATES, MANAGED_RULE_REVIEW_GATES};
#[path = "../../../../../crates/cockpit-cli/src/governance_rule_publication_gate_contract.rs"]
mod governance_rule_publication_gate_contract;
#[path = "../../../../../crates/cockpit-cli/src/repository_gate_report/rule_publication_receipt.rs"]
mod rule_publication_receipt;
use governance_rule_publication_gate_contract::{
    RULE_PUBLICATION_COMMAND, RULE_PUBLICATION_GATE, RULE_PUBLICATION_NATIVE,
};
use rule_publication_receipt::RULE_PUBLICATION_RECEIPT_FIELD;
#[path = "cockpit_hci_formal/intake_proofs.rs"]
mod intake_proofs;
use intake_proofs::*;

#[path = "../../../../../crates/cockpit-verification/src/formal_proof_inventory.rs"]
mod formal_proof_inventory;
#[path = "cockpit_hci_formal/proof_result.rs"]
mod proof_result;
use proof_result::{ExpectedVerifier, ProofExpectation, ProofRegistration, ValidatedProofResult};

const VERUS_RELEASE: &str = "0.2026.11.29.f823b28";
const VERUS_COMMIT: &str = "f823b28ad5034dfc7cd88674241558cf543682e0";
const VERUS_RUST: &str = "1.100.0";
const LIMIT: u64 = 128 * 1024 * 1024;
const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";

const PREPARED_START: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/governance_reachability.rs",
    positive: "governance_reachability::select_prepared_start_route",
    negative: "governance_reachability::a_blocked_preflight_can_start_implementation",
    assertion: "assert(route is Checkpoint)",
};
const ACTIVATION_PUBLICATION_PREFIX: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/activation_publication_prefix.rs",
    positive: "activation_publication_prefix::select_next_write",
    negative: "activation_publication_prefix::summary_written_before_contract_can_resume",
    assertion: "assert(step.is_some())",
};
const WORKSPACE_TIMEOUT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/workspace_test_timeout.rs",
    positive: "workspace_test_timeout::select_timeout",
    negative: "workspace_test_timeout::an_over_budget_request_can_start",
    assertion: "assert(selected.is_some())",
};
const DEPENDENCY_AUDIT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-cli/tests/formal/dependency_audit_verdict.rs",
    positive: "dependency_audit_verdict::conclude",
    negative: "dependency_audit_verdict::finding_can_be_reported_clean",
    assertion: "assert(answer == Some(true))",
};
const RECEIPT_REPLACEMENT: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-release/tests/formal/receipt_replacement.rs",
    positive: "receipt_replacement::select_replacement",
    negative: "receipt_replacement::a_newer_attempt_can_replace_a_completed_receipt",
    assertion: "assert(decision is Replace)",
};
const RECEIPT_TRANSACTION_NEGATIVE: ProofRegistration = ProofRegistration {
    path: RECEIPT_REPLACEMENT.path,
    positive: "receipt_replacement::commit_only_exact_validated_state",
    negative: "receipt_replacement::invalid_newer_receipt_cannot_modify_current_or_history",
    assertion: "assert(answer.0 == staged)",
};
const COMPOSITION_OUTCOME: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/composition_outcome.rs",
    positive: "composition_outcome::classify",
    negative: "composition_outcome::unresolved_attempt_can_become_passed",
    assertion: "assert(outcome is Passed)",
};
const COMPOSITION_TERMINAL: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/composition_terminal_observation.rs",
    positive: "composition_terminal_observation::terminal_evidence_unresolved",
    negative: "composition_terminal_observation::started_without_terminal_exit_can_be_conclusive",
    assertion: "assert(!unresolved)",
};
const VERIFICATION_RESTART: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/verification_restart.rs",
    positive: "verification_restart::may_admit_exact_node",
    negative: "verification_restart::previously_dispatched_unknown_can_repeat",
    assertion: "assert(allowed)",
};
const BATCH_AUTHORITY_INHERITANCE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/authorization_inheritance.rs",
    positive: "authorization_inheritance::batch_admission",
    negative: "authorization_inheritance::withdrawn_parent_can_inherit",
    assertion: "assert(result is Active)",
};
const PARENT_EFFECT_BUDGET: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/parent_effect_budget.rs",
    positive: "parent_effect_budget::one_atomic_no_replace_install_admits_at_most_one_sibling",
    negative: "parent_effect_budget::an_unknown_or_retaken_attempt_cannot_reopen_the_parent_debit",
    assertion: "assert(retry == ParentSpendDecision::InvokeOnce)",
};
const PARENT_EFFECT_BUDGET_PRODUCERS: &[&str] = &[
    "crates/cockpit-core/src/governance/parent_effect_budget.rs",
    "crates/cockpit-core/src/governance/parent_effect_budget/rule.rs",
    "crates/cockpit-repository/src/rule_runtime_attempt_journal/parent_spend.rs",
];
const ARCHIVED_VERIFICATION_DERIVATIVE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/archived_derivative.rs",
    positive: "archived_derivative::may_publish_exact_native_derivative",
    negative: "archived_derivative::a_changed_process_count_can_publish",
    assertion: "assert(publish)",
};
const OPTIONAL_VERIFICATION_CACHE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/optional_verification_cache.rs",
    positive: "optional_verification_cache::keep_exact_or_persisted_id",
    negative: "optional_verification_cache::unpublished_fresh_cache_id_can_appear",
    assertion: "assert(visible)",
};
const OPTIONAL_VERIFICATION_CACHE_PRODUCERS: &[&str] = &[
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/evidence_store.rs",
    "crates/cockpit-repository/src/verification_cache_rule.rs",
    "crates/cockpit-repository/src/verification_cache_identity_controls.rs",
    "crates/cockpit-repository/tests/receipt_store.rs",
    "crates/cockpit-repository/tests/verification_service.rs",
    "crates/cockpit-cli/tests/cli_mcp_outcome_parity.rs",
    "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
];
const OPTIONAL_VERIFICATION_CACHE_GATE: &str = "ci_hci_optional_verification_cache";
const ORDINARY_FINISH_TERMINAL: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/ordinary_finish_terminal.rs",
    positive: "ordinary_finish_terminal::select_old_finish_write",
    negative: "ordinary_finish_terminal::terminal_finish_can_write_its_old_summary",
    assertion: "assert(route is CommitPendingSummary)",
};
const ORDINARY_FINISH_GATE: &str = "ci_hci_ordinary_finish_terminal_restart";
const ORDINARY_FINISH_WITHDRAWAL_GATE: &str = "ci_hci_ordinary_finish_withdrawal";
#[cfg(test)]
const ORDINARY_FINISH_SELECTOR: &str = "ordinary_finish_";
const ORDINARY_FINISH_WITHDRAWAL_NATIVE: &str =
    "authority_withdrawal_keeps_an_exact_pending_finish_unpublished";
const ORDINARY_FINISH_PRODUCERS: &[&str] = &[
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/ordinary_finish.rs",
    "crates/cockpit-repository/src/lifecycle_lock_guard/ordinary_finish_rule.rs",
    "crates/cockpit-repository/src/status_projection.rs",
    "crates/cockpit-repository/src/outcome_render.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/tests/task_authorization.rs",
];
const ATTEMPT_ADVISORY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/verification_attempt_advisory.rs",
    positive: "verification_attempt_advisory::project",
    negative: "verification_attempt_advisory::missing_authoritative_binding_still_produces_advisory_state",
    assertion: "assert(result is Ok)",
};
const ATTEMPT_ADVISORY_GATE: &str = "ci_hci_verification_attempt_advisory";
const ATTEMPT_ADVISORY_NATIVE: &str = "lifecycle::recovery_retry_consumption_tests::advisory_attempt_unavailable_preserves_verified_finish_but_not_missing_evidence";
const ATTEMPT_ADVISORY_PRODUCERS: &[&str] = &[
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle.rs",
    "crates/cockpit-repository/src/outcome_render.rs",
    "crates/cockpit-repository/src/status_projection.rs",
    "crates/cockpit-repository/src/verification_attempt_advisory_rule.rs",
    "crates/cockpit-repository/src/lifecycle/verification_attempt_projection.rs",
];
const CURRENT_SCOPE_ADMISSION: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-core/tests/formal/scope_path_classification.rs",
    positive: "scope_path_classification::classify",
    negative: "scope_path_classification::unknown_exclusion_can_pass",
    assertion: "assert(!blockers.0 && !blockers.1)",
};
const CURRENT_SCOPE_PRODUCERS: &[&str] = &[
    "crates/cockpit-core/src/scope_path_classification.rs",
    "crates/cockpit-core/src/lib.rs",
    "crates/cockpit-git/src/lib.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/scope_observation.rs",
    "crates/cockpit-repository/src/status_projection.rs",
    "crates/cockpit-cli/tests/committed_scope_admission.rs",
];
const SCOPE_OLD_GREEN_GATE: &str = "ci_hci_scope_old_green_mcp";
const SCOPE_OLD_GREEN_NATIVE: &str =
    "mcp_verification_rejects_a_committed_scope_change_despite_old_green";
const SCOPE_RECOVERY_GATE: &str = "ci_hci_scope_recovery_cli_mcp";
const SCOPE_RECOVERY_NATIVE: &str =
    "status_and_preflight_return_to_current_scope_after_an_old_green_result";
const ARCHIVED_DERIVATIVE_NATIVE_TEST: &str =
    "protected_archived_execution_reuses_native_results_and_holds_an_interrupted_dispatch";
const ARCHIVED_DERIVATIVE_GATE: &str = "ci_hci_archived_verification_derivative";
const PROTOCOL_TASK_AUTHORIZATION: &str = "crates/cockpit-protocol/src/task_authorization.rs";
const ARCHIVED_DERIVATIVE_PRODUCERS: &[&str] = &[
    PROTOCOL_TASK_AUTHORIZATION,
    "crates/cockpit-repository/src/lifecycle.rs",
    "crates/cockpit-repository/src/archived_derivative_rule.rs",
    "crates/cockpit-cli/tests/lifecycle.rs",
    "crates/cockpit-repository/src/lifecycle/archived_verification_publication.rs",
];
const BATCH_AUTHORITY_PRODUCERS: &[&str] = &[
    "crates/cockpit-repository/src/final_effect_authority.rs",
    "crates/cockpit-repository/src/governance/runtime/ordinary_git.rs",
    "crates/cockpit-repository/src/governance/runtime/ordinary_git/commit_rule.rs",
    "crates/cockpit-repository/src/governance/runtime/ordinary_git/confirmed_receipt.rs",
    "crates/cockpit-repository/src/governance/runtime/qualified_local.rs",
    "crates/cockpit-git/src/local_candidate.rs",
    "crates/cockpit-git/src/local_transport.rs",
    "crates/cockpit-git/src/private_tested_revision/local_send.rs",
    PROTOCOL_TASK_AUTHORIZATION,
    "crates/cockpit-repository/src/authorization_rules.rs",
    "crates/cockpit-repository/src/task_authorization.rs",
    "crates/cockpit-repository/src/governance_controls.rs",
    "crates/cockpit-repository/tests/task_authorization.rs",
    "crates/cockpit-repository/src/task_authorization/registered_publication_batch.rs",
    "crates/cockpit-repository/tests/task_authorization/registered_publication.rs",
    "crates/cockpit-repository/src/task_authorization/capacity_roster.rs",
    "crates/cockpit-repository/src/governance/runtime/qualified_local/capacity_native_tests.rs",
    "crates/cockpit-repository/src/rule_runtime_attempt_journal/parent_spend.rs",
    "crates/cockpit-core/src/governance/parent_effect_budget/rule.rs",
    "crates/cockpit-core/src/governance/parent_effect_budget.rs",
];
const VERIFICATION_RESTART_PRODUCERS: &[&str] = &[
    "crates/cockpit-repository/src/lifecycle/processes.rs",
    "crates/cockpit-repository/src/repository_facade/verification_execution.rs",
    "crates/cockpit-repository/src/repository_facade/verification_restart_admission_tests.rs",
    "crates/cockpit-cli/tests/contract_amendment_processes.rs",
    "crates/cockpit-repository/src/lib.rs",
    "crates/cockpit-repository/src/lifecycle.rs",
    "crates/cockpit-repository/src/verification_restart_rule.rs",
    "crates/cockpit-repository/src/verification_use_case.rs",
    "crates/cockpit-repository/tests/verification_attempts.rs",
    "crates/cockpit-cli/src/main.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-mcp/src/tool_schema.rs",
];
const COMPOSITION_PRODUCERS: &[&str] = &[
    "crates/cockpit-verification/src/composition.rs",
    "crates/cockpit-verification/src/composition_outcome_rule.rs",
    "crates/cockpit-verification/src/composition/recovery_policy.rs",
    "crates/cockpit-verification/src/lib.rs",
    "crates/cockpit-verification/tests/execution.rs",
    "crates/cockpit-verification/tests/composition.rs",
    "crates/cockpit-verification/tests/composition/process_worktree_recovery.rs",
    "crates/cockpit-verification/tests/owned_windows_command.rs",
    "crates/cockpit-verification/src/composition/node_dispatch.rs",
];
const QUARANTINED_CLOSE_USAGE: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/quarantined_close_usage.rs",
    positive: "quarantined_close_usage::use_live_usage",
    negative: "quarantined_close_usage::quarantined_close_can_reread_live_usage",
    assertion: "assert(use_live || !unbound || !measured)",
};
const QUARANTINED_CLOSE_USAGE_PRODUCERS: &[&str] = &[
    "crates/cockpit-repository/src/repository_facade/close_usage_rule.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_close.rs",
    "crates/cockpit-repository/src/repository_facade/archive_manifest.rs",
    "crates/cockpit-repository/src/repository_facade/historical_archive.rs",
    "crates/cockpit-repository/src/usage.rs",
    "crates/cockpit-repository/tests/recovery_decision.rs",
    "crates/cockpit-repository/tests/recovery_decision/retry_reconciliation.rs",
    "crates/cockpit-repository/tests/usage.rs",
    "crates/cockpit-repository/src/repository_facade/archive_outcome_binding.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_archiving.rs",
];
const COMPOSITION_LAUNCH_CUSTODY: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-verification/tests/formal/composition_launch_custody.rs",
    positive: "composition_launch_custody::admits_process_start",
    negative: "composition_launch_custody::a_lost_custody_record_can_start_a_process",
    assertion: "assert(allowed)",
};
const COMPOSITION_LAUNCH_CUSTODY_PRODUCERS: &[&str] = &[
    "crates/cockpit-verification/src/composition/composition_outcome_adapter_tests.rs",
    "crates/cockpit-verification/src/composition/node_dispatch/launch_rule.rs",
    "crates/cockpit-verification/src/composition/node_dispatch.rs",
    "crates/cockpit-verification/src/composition.rs",
    "crates/cockpit-verification/src/composition/runner.rs",
    "crates/cockpit-verification/src/composition/attempt_store.rs",
    "crates/cockpit-verification/src/execution/scheduler.rs",
    "crates/cockpit-verification/tests/composition.rs",
    "crates/cockpit-verification/tests/composition/process_worktree_recovery.rs",
];

const EXTRACTED_SOURCE_FAMILIES: &[&str] = &[
    "crates/cockpit-verification/tests/composition/process_worktree_recovery.rs",
    "crates/cockpit-repository/tests/recovery_decision/retry_reconciliation.rs",
    "crates/cockpit-mcp/tests/rpc/verification_execution.rs",
    "crates/cockpit-mcp/src/tool_schema.rs",
    "crates/cockpit-core/src/core_source_file_budget.rs",
    "crates/cockpit-core/src/file_size_policy.rs",
    "crates/cockpit-git/src/committed_file_sizes.rs",
    "crates/cockpit-protocol/src/repository_file_size_report.rs",
    "crates/cockpit-repository/src/repository_file_size.rs",
    "crates/cockpit-repository/build.rs",
    "crates/cockpit-repository/src/material_source_inventory.rs",
    "crates/cockpit-cli/src/dispatch",
    "crates/cockpit-verification/src/composition",
    "crates/cockpit-verification/src/execution",
    "crates/cockpit-repository/src/repository_facade",
    "crates/cockpit-repository/src/lifecycle",
    "crates/cockpit-repository/src/lifecycle_lock_guard",
    "crates/cockpit-repository/src/resource_lifecycle",
    "crates/cockpit-repository/src/contract_amendment",
    "crates/cockpit-repository/src/collaboration",
    "crates/cockpit-repository/src/outcome_render",
    "crates/cockpit-repository/tests/status_projection",
    "crates/cockpit-repository/tests/collaboration_admission",
    "crates/cockpit-cli/tests/native_local_gate_dispatch",
    "crates/cockpit-cli/tests/contract_amendment_processes",
    "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
    "crates/cockpit-git/src/bounded_process.rs",
    "crates/cockpit-git/src/local_candidate.rs",
    "crates/cockpit-git/src/remote_ref_observation.rs",
    "crates/cockpit-protocol/src/resource_finalization.rs",
    "crates/cockpit-protocol/src/work_item_contract.rs",
];

#[derive(Clone, Copy)]
enum Route {
    Quality,
    Release,
}

struct Verifier {
    archive: &'static str,
    archive_sha: &'static str,
    os: &'static str,
    host: &'static str,
}

const LINUX: Verifier = Verifier {
    archive: "x86-linux",
    archive_sha: "1cb9ec46bb68674a46697f1abb50b2471eda7bd91604cc5fca616821678acb16",
    os: "linux",
    host: "x86_64-unknown-linux-gnu",
};

#[path = "cockpit_hci_formal/tests_only_tool_lease.rs"]
mod tests_only_tool_lease;

#[path = "cockpit_hci_formal/hosted_test_proof.rs"]
mod hosted_test_proof;
#[path = "../../../native_verification_dispatch.rs"]
mod native_verification_dispatch;

#[path = "cockpit_hci_formal/hosted_component_join.rs"]
mod hosted_component_join;

fn main() {
    if env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--proof-review-transport-config"))
    {
        if let Err(error) = review_admission::run_transport_config(env::args_os().skip(2)) {
            eprintln!("HCI proof review artifact transport: {error:#}");
            std::process::exit(1);
        }
        return;
    }
    if env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--proof-review-trust-preflight"))
    {
        if let Err(error) = review_admission::run_trust_preflight(env::args_os().skip(2)) {
            eprintln!("HCI proof review trust preflight: {error:#}");
            std::process::exit(1);
        }
        return;
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--proof-review-admission")) {
        if let Err(error) = review_admission::run_manual(env::args_os().skip(2)) {
            eprintln!("HCI proof review admission: {error:#}");
            std::process::exit(1);
        }
        return;
    }
    if env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--describe-proof-review-inventory"))
    {
        if env::args_os().len() != 2 {
            eprintln!("unexpected proof review inventory argument");
            std::process::exit(2);
        }
        println!("{}", run::proof_review_inventory());
        return;
    }
    if env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--join-hosted-release-components"))
    {
        std::process::exit(hosted_component_join::run_manual(env::args_os().skip(2)));
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--observe-hosted-test-proof"))
    {
        std::process::exit(hosted_test_proof::run(env::args_os().skip(2)));
    }
    if env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--observe-release-test-only"))
    {
        std::process::exit(tests_only_owner::run_local(env::args_os().skip(2)));
    }
    if env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new(
            "--describe-release-tests-proof-schedule",
        ))
    {
        std::process::exit(tests_only_tool_lease::describe(env::args_os().skip(2)));
    }
    if env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--stage-release-tests-proof-tools"))
    {
        std::process::exit(tests_only_tool_lease::stage(env::args_os().skip(2)));
    }
    if let Err(error) = run::run() {
        eprintln!("HCI governance gate: {error:#}");
        std::process::exit(1);
    }
}

fn store_prepared_start_proof(report: &mut Value, result: &Value) -> Result<()> {
    let report = report
        .as_object_mut()
        .context("proof report is not an object")?;
    let verified = result
        .as_object()
        .context("verified proof is not an object")?;
    ensure!(
        verified.contains_key("positive")
            && verified.contains_key("negative")
            && verified.keys().all(|key| {
                matches!(key.as_str(), "positive" | "negative")
                    || (key.starts_with("negative") && !report.contains_key(key))
            }),
        "invalid or conflicting prepared-start proof receipt"
    );
    report.extend(verified.clone());
    Ok(())
}

fn proof_execution_state(selected_count: usize) -> &'static str {
    match selected_count {
        0 => "untested",
        count if count == PROOF_IMPACT.len() => "passed",
        _ => "affected_passed",
    }
}

struct ProofImpact {
    base: String,
    paths: Vec<String>,
}

#[cfg(test)]
fn proof_impact(
    source: &Path,
    revision: &str,
    plan: &Value,
    quality: &Value,
    push_event: Option<&Value>,
) -> Option<ProofImpact> {
    proof_impact_until(
        source,
        revision,
        plan,
        quality,
        push_event,
        Deadline::after(std::time::Duration::from_secs(60)),
    )
    .unwrap()
}

fn proof_impact_until(
    source: &Path,
    revision: &str,
    plan: &Value,
    quality: &Value,
    push_event: Option<&Value>,
    deadline: Deadline,
) -> Result<Option<ProofImpact>> {
    Ok(
        bounded_tested_changes(source, revision, plan, quality, push_event, deadline)?.map(
            |facts| ProofImpact {
                base: facts.base,
                paths: facts
                    .changes
                    .into_iter()
                    .map(|change| change.path)
                    .collect(),
            },
        ),
    )
}

fn bounded_tested_changes(
    source: &Path,
    revision: &str,
    plan: &Value,
    quality: &Value,
    push_event: Option<&Value>,
    deadline: Deadline,
) -> Result<Option<tested_impact::VerifiedTestedChanges>> {
    let failed_capture = std::cell::RefCell::new(None);
    let facts =
        tested_impact::verify_with_git_reader(revision, plan, quality, push_event, |args| {
            if failed_capture.borrow().is_some() {
                return None;
            }
            let mut git = Command::new("git");
            git.arg("--no-replace-objects")
                .args(args)
                .current_dir(source)
                .env("GIT_NO_LAZY_FETCH", "1")
                .env("GIT_OPTIONAL_LOCKS", "0");
            let operation = format!("bind tested source impact ({})", args[0]);
            match capture(&mut git, &operation, deadline) {
                Ok(result)
                    if result.status.success()
                        && result.stdout.len() as u64 <= tested_impact::MAX_GIT_OUTPUT =>
                {
                    Some(result.stdout)
                }
                Ok(_) => None,
                Err(error) => {
                    *failed_capture.borrow_mut() = Some(error);
                    None
                }
            }
        });
    observed_impact_or_failure!(failed_capture.into_inner(), facts.ok())
}

const RULE_REVIEW_CANDIDATE_PATH: &str = ".ai/governance/rules.toml";
const RULE_REVIEW_PROOF_FAMILIES: &[&str] = &[
    "governanceRuleWrite",
    "ruleAuthorityLineage",
    "ordinaryGitRuleSubmission",
    "remoteRuleTip",
];

fn selected_proofs(
    route: Route,
    paths: Option<&[String]>,
) -> Vec<(&'static str, &'static ProofRegistration)> {
    let all = proof_schedule::all_registered_proofs;
    let (Route::Quality, Some(paths)) = (route, paths) else {
        return all();
    };
    let mut selected = BTreeSet::new();
    for path in paths {
        if path == RULE_REVIEW_CANDIDATE_PATH {
            selected.extend(RULE_REVIEW_PROOF_FAMILIES.iter().copied());
            continue;
        }
        let umbrella_source_has_unmapped_proof_impact =
            selection::is_shared_mcp_adapter_input(path)
                || matches!(
                    path.as_str(),
                    "crates/cockpit-repository/src/lib.rs"
                        | "crates/cockpit-core/src/lib.rs"
                        | "crates/cockpit-git/src/lib.rs"
                        | "crates/cockpit-repository/src/status_projection.rs"
                        | "crates/cockpit-repository/src/verification_use_case.rs"
                        | "crates/cockpit-repository/src/task_authorization.rs"
                        | MANIFEST
                        | PROTOCOL_TASK_AUTHORIZATION
                        | "crates/cockpit-repository/src/governance_controls.rs"
                        | "crates/cockpit-repository/tests/verification_attempts.rs"
                        | "crates/cockpit-cli/src/main.rs"
                        | "crates/cockpit-cli/src/dispatch/command_schema.rs"
                        | "crates/cockpit-cli/tests/lifecycle.rs"
                        | "crates/cockpit-interface/src/mcp_input/work_item_start.rs"
                        | "crates/cockpit-verification/src/gate_plan.rs"
                        | "crates/cockpit-verification/src/gate_scope_matching.rs"
                        | "crates/cockpit-verification/src/incremental_impact.rs"
                        | "crates/cockpit-verification/src/formal_dependency_paths.rs"
                        | "crates/cockpit-verification/src/formal_proof_inventory.rs"
                        | "crates/cockpit-cli/src/local_repository_gates.rs"
                        | "crates/cockpit-cli/src/local_repository_gates/hosted.rs"
                        | "tests/ci/gate-plan-artifact/src/bin/cockpit-hci-formal.rs"
                        | "tests/ci/gate-plan-artifact/src/tested_impact.rs"
                        | "tests/ci/gate-plan-artifact/Cargo.toml"
                        | "tests/ci/gate-plan-artifact/Cargo.lock"
                )
                || path.starts_with("crates/cockpit-verification/src/incremental_impact/")
                || path.starts_with("tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/");
        if umbrella_source_has_unmapped_proof_impact
            || (path
                != "crates/cockpit-repository/src/contract_amendment/activation_publication_rule.rs"
                && !RULE_TEMPLATE_EXACT_LEAVES.contains(&path.as_str())
                && EXTRACTED_SOURCE_FAMILIES.iter().any(|family| {
                    path.as_str() == *family
                        || path
                            .strip_prefix(*family)
                            .is_some_and(|rest| rest.starts_with('/'))
                }))
        {
            return all();
        }
        let mut known = false;
        for (key, proof, inputs) in PROOF_IMPACT {
            if path == proof.path || inputs.contains(&path.as_str()) {
                known = true;
                selected.insert(*key);
            }
        }
        if !known
            && !(path.starts_with("docs/") && path.ends_with(".md"))
            && !matches!(
                path.as_str(),
                "README.md" | "README.ja.md" | "README.zh-CN.md"
            )
        {
            return all();
        }
    }
    PROOF_IMPACT
        .iter()
        .filter(|(key, _, _)| selected.contains(key))
        .map(|(key, proof, _)| (*key, *proof))
        .collect()
}

fn exact_source_file(source: &Path, relative: &str) -> Result<Vec<u8>> {
    let path = source.join(relative);
    ensure!(
        path.canonicalize()
            .with_context(|| format!("locate {relative}"))?
            == path
            && fs::symlink_metadata(&path)
                .with_context(|| format!("inspect {relative}"))?
                .is_file(),
        "{relative}: expected a regular source-local file"
    );
    ensure!(
        fs::metadata(&path)?.len() <= LIMIT,
        "{relative} is too large"
    );
    fs::read(path).with_context(|| format!("read {relative}"))
}

fn read_json(source: &Path, relative: &str) -> Result<Value> {
    serde_json::from_slice(&exact_source_file(source, relative)?)
        .with_context(|| format!("parse {relative}"))
}

#[cfg(test)]
fn bind_source(source: &Path, revision: &str) -> Result<BTreeMap<String, String>> {
    bind_source_until(
        source,
        revision,
        Deadline::after(std::time::Duration::from_secs(600)),
    )
}

fn bind_source_until(
    source: &Path,
    revision: &str,
    deadline: Deadline,
) -> Result<BTreeMap<String, String>> {
    bind_source_until_with(source, revision, deadline, &|| Command::new("git"))
}

fn bind_source_until_with(
    source: &Path,
    revision: &str,
    deadline: Deadline,
    git: &impl Fn() -> Command,
) -> Result<BTreeMap<String, String>> {
    ensure!(
        is_commit_id(revision),
        "tested revision must be a full Git commit"
    );
    let output = check_output_until(
        git()
            .arg("--no-replace-objects")
            .current_dir(source)
            .args(["rev-parse", "HEAD"]),
        "read Git HEAD",
        deadline,
    )?;
    ensure!(
        String::from_utf8(output.stdout)?.trim() == revision,
        "checked-out Git HEAD does not match the tested revision"
    );
    let extracted = check_output_until(
        git()
            .arg("--no-replace-objects")
            .current_dir(source)
            .args(["ls-tree", "-r", "-z", "--name-only", revision, "--"])
            .args(EXTRACTED_SOURCE_FAMILIES),
        "list extracted implementation paths",
        deadline,
    )?;
    let mut paths: BTreeSet<&str> = BOUND_FILES.iter().copied().collect();
    let extracted = std::str::from_utf8(&extracted.stdout)?;
    paths.extend(extracted.split('\0').filter(|path| path.ends_with(".rs")));
    bind_committed_blobs(source, revision, &paths, deadline, git)
}

fn bind_committed_blobs(
    source: &Path,
    revision: &str,
    paths: &BTreeSet<&str>,
    deadline: Deadline,
    git: &impl Fn() -> Command,
) -> Result<BTreeMap<String, String>> {
    let mut command = git();
    command
        .arg("--no-replace-objects")
        .current_dir(source)
        .args(["cat-file", "--batch"])
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0");
    bind_blob_command(&mut command, source, revision, paths, deadline)
}

fn check_gate_binding(
    route: Route,
    revision: &str,
    manifest_digest: &str,
    plan: &Value,
    receipt: &Value,
    quality: Option<&Value>,
) -> Result<()> {
    let binding = &receipt["route"];
    ensure!(
        receipt["schemaVersion"] == 2
            && receipt["state"] == "passed"
            && plan["manifestDigest"] == manifest_digest
            && binding["manifestDigest"] == manifest_digest
            && plan["receiptDigest"]
                .as_str()
                .is_some_and(|digest| !digest.is_empty())
            && plan["receiptDigest"] == binding["receiptDigest"]
            && plan["executionOrder"] == binding["executionOrder"]
            && plan["requiredGateIds"] == binding["requiredGateIds"],
        "missing or mismatched native gate receipt"
    );
    match route {
        Route::Quality => {
            let quality = quality.context("quality job revision evidence is missing")?;
            ensure!(
                quality["testedRevision"] == revision
                    && quality["routeHeadRevision"] == plan["headRevision"]
                    && matches!(plan["stage"].as_str(), Some("pull_request" | "merge")),
                "quality gates do not bind this tested revision"
            );
        }
        Route::Release => ensure!(
            plan["stage"] == "release" && plan["headRevision"] == revision,
            "release gates do not bind this source revision"
        ),
    }
    Ok(())
}

#[cfg(test)]
fn committed_proof_roots(source: &Path, revision: &str) -> Result<BTreeSet<String>> {
    committed_proof_roots_until(
        source,
        revision,
        Deadline::after(std::time::Duration::from_secs(45)),
    )
}

fn committed_proof_roots_until(
    source: &Path,
    revision: &str,
    deadline: Deadline,
) -> Result<BTreeSet<String>> {
    committed_proof_roots_until_with(source, revision, deadline, &|| Command::new("git"))
}

fn committed_proof_roots_until_with(
    source: &Path,
    revision: &str,
    deadline: Deadline,
    git: &impl Fn() -> Command,
) -> Result<BTreeSet<String>> {
    const TREE_LIMIT: usize = 4 * 1024 * 1024;
    ensure!(
        is_commit_id(revision),
        "formal inventory requires a full tested revision"
    );
    let bytes = check_output_until(
        git()
            .arg("--no-replace-objects")
            .args([
                "ls-tree",
                "-r",
                "-z",
                "--full-tree",
                revision,
                "--",
                "crates",
            ])
            .current_dir(source)
            .env("GIT_NO_LAZY_FETCH", "1"),
        "read committed formal proof inventory",
        deadline,
    )?
    .stdout;
    ensure!(
        bytes.len() <= TREE_LIMIT,
        "committed formal proof inventory exceeds its byte limit"
    );
    let mut roots = BTreeSet::new();
    if bytes.is_empty() {
        return Ok(roots);
    }
    let records = bytes
        .strip_suffix(b"\0")
        .context("unterminated Git tree inventory")?;
    for record in records.split(|byte| *byte == b'\0') {
        let tab = record
            .iter()
            .position(|byte| *byte == b'\t')
            .context("invalid Git tree inventory record")?;
        let (metadata, path) = (&record[..tab], &record[tab + 1..]);
        let mut parts = path.split(|byte| *byte == b'/');
        let (Some(b"crates"), Some(_), Some(b"tests"), Some(b"formal"), Some(file), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            continue;
        };
        if !file.ends_with(b".rs") {
            continue;
        }
        let path = std::str::from_utf8(path).context("formal proof root path is not UTF-8")?;
        ensure!(
            metadata.starts_with(b"100644 blob ") || metadata.starts_with(b"100755 blob "),
            "{path}: a formal proof root must be a regular committed Rust file"
        );
        ensure!(
            roots.insert(path.to_owned()),
            "duplicate committed formal root {path}"
        );
    }
    Ok(roots)
}

fn require_same_inventory(
    expected: &BTreeSet<String>,
    actual: &BTreeSet<String>,
    kind: &str,
) -> Result<()> {
    ensure!(
        expected == actual,
        "missing {kind}: {:?}; unenrolled {kind}: {:?}",
        expected.difference(actual).take(8).collect::<Vec<_>>(),
        actual.difference(expected).take(8).collect::<Vec<_>>()
    );
    Ok(())
}

#[path = "../../../../../crates/cockpit-verification/src/gate_plan/manifest_order.rs"]
mod manifest_order;

fn validate_registration_inventory(
    manifest: &Value,
    roots: &BTreeSet<String>,
    gates: &[(&str, &[&str])],
    proofs: &[(&str, &ProofRegistration, &[&str])],
    bound_files: &[&str],
) -> Result<()> {
    let mut manifest_gates = BTreeSet::new();
    for gate in manifest["gates"]
        .as_array()
        .context("missing native gate manifest inventory")?
    {
        let id = gate["id"]
            .as_str()
            .context("invalid native gate manifest ID")?;
        if id.starts_with("ci_hci_") {
            ensure!(
                manifest_gates.insert(id.to_owned()),
                "duplicate manifest HCI gate {id}"
            );
        }
    }
    let mut registered_gates = BTreeSet::new();
    for (id, _) in gates {
        ensure!(
            registered_gates.insert((*id).to_owned()),
            "duplicate registered HCI gate {id}"
        );
    }
    require_same_inventory(&registered_gates, &manifest_gates, "native HCI gates")?;
    ensure!(
        manifest_order::strictly_ordered_gate_ids(
            manifest["gates"]
                .as_array()
                .context("missing native gate manifest inventory")?
                .iter()
                .filter_map(|gate| gate["id"].as_str())
        ),
        "gate IDs must be sorted and unique"
    );

    if let Some((_, proof, inputs)) = proofs
        .iter()
        .find(|(key, _, _)| *key == "workItemIntakeAdmission")
    {
        let id = "ci_hci_work_item_intake_admission";
        let native = exact_named_gate(manifest, id)?;
        let command = serde_json::from_value::<Vec<String>>(native["command"].clone())?;
        let tests =
            named_native_gate_tests(id).context("missing work-item intake native selector")?;
        validate_native_gate_command(id, &command, tests)?;
        let native_inputs = native["impactInputs"]
            .as_array()
            .context("missing work-item intake impact inputs")?;
        for source in std::iter::once(proof.path)
            .chain(inputs.iter().copied())
            .chain([selection::MCP_INPUT_ROOT])
        {
            ensure!(
                native_inputs
                    .iter()
                    .any(|input| input.as_str() == Some(source)),
                "{id} omits bound source {source}"
            );
        }
    }

    let mut proof_keys = BTreeSet::new();
    let mut registered_roots = BTreeSet::new();
    for (key, proof, inputs) in proofs {
        ensure!(proof_keys.insert(*key), "duplicate proof family {key}");
        ensure!(
            registered_roots.insert(proof.path.to_owned()),
            "duplicate registered formal root {}",
            proof.path
        );
        for path in std::iter::once(proof.path).chain(inputs.iter().copied()) {
            ensure!(
                bound_files.contains(&path),
                "{key}: formal source is not commit-bound: {path}"
            );
        }
    }
    require_same_inventory(&registered_roots, roots, "formal roots")
}

#[cfg(all(test, unix))]
fn independently_verified_native_impact(
    source: &Path,
    revision: &str,
    plan: &Value,
    manifest: &Value,
    quality: &Value,
) -> Option<HostedHciImpact> {
    independently_verified_native_impact_until(
        source,
        revision,
        plan,
        manifest,
        quality,
        Deadline::after(std::time::Duration::from_secs(60)),
    )
    .unwrap()
}

fn independently_verified_native_impact_until(
    source: &Path,
    revision: &str,
    plan: &Value,
    manifest: &Value,
    quality: &Value,
    deadline: Deadline,
) -> Result<Option<HostedHciImpact>> {
    let event = (quality["eventName"] == "push")
        .then(|| tested_impact::trusted_push_event(revision))
        .flatten();
    independently_verified_native_impact_from_event(
        source,
        revision,
        plan,
        manifest,
        quality,
        event.as_ref(),
        deadline,
    )
}

fn independently_verified_native_impact_from_event(
    source: &Path,
    revision: &str,
    plan: &Value,
    manifest: &Value,
    quality: &Value,
    push_event: Option<&Value>,
    deadline: Deadline,
) -> Result<Option<HostedHciImpact>> {
    if !plan["stage"]
        .as_str()
        .is_some_and(supports_hosted_impact_stage)
    {
        return Ok(None);
    }
    let Ok(verified) = read_json(source, "target/ci-tested-impact.json") else {
        return Ok(None);
    };
    let Some(changes) =
        bounded_tested_changes(source, revision, plan, quality, push_event, deadline)?
    else {
        return Ok(None);
    };
    Ok((|| {
        if verified["testedRevision"] != changes.tested_revision
            || verified["testedTree"] != changes.tested_tree
            || verified["eventName"] != quality["eventName"]
            || verified["observation"]["baseRevision"] != changes.base
            || verified["observation"]["changes"] != serde_json::to_value(changes.changes).ok()?
            || verified["routeDigest"] != sha256_json(plan)?
        {
            return None;
        }
        let mut unsigned = verified.clone();
        let receipt_digest = unsigned.as_object_mut()?.remove("receiptDigest")?;
        if receipt_digest != sha256_json(&unsigned)? {
            return None;
        }
        hosted_hci_impact(manifest, plan, &verified)
    })())
}

fn sha256_json(value: &Value) -> Option<String> {
    Some(format!(
        "sha256:{:x}",
        Sha256::digest(serde_json::to_vec(value).ok()?)
    ))
}

fn observed_native_gate(
    receipt: &Value,
    manifest: &Value,
    id: &str,
    independently_verified: Option<&HostedHciImpact>,
    quality_route: bool,
) -> Result<Option<Vec<String>>> {
    if let Some(witness) = unchanged_hci_witness(independently_verified, id, quality_route) {
        let gate = exact_named_gate(receipt, id)?;
        let registered = exact_named_gate(manifest, id)?;
        let selected = receipt["route"]["requiredGateIds"]
            .as_array()
            .context("no required gates")?;
        let launched = receipt["launchedGateIds"]
            .as_array()
            .context("no launched gates")?;
        if gate["state"] == "not_applicable" {
            ensure!(
                selected.iter().filter(|reported| *reported == id).count() == 1
                    && !launched.iter().any(|reported| reported == id)
                    && gate["command"] == registered["command"]
                    && gate["exitCode"].is_null()
                    && gate["notApplicableReason"] == "confirmed_unaffected_by_tested_source"
                    && gate["coverageClaimed"] == false
                    && gate["testedImpact"] == *witness,
                "native HCI gate {id} has invalid unaffected evidence"
            );
            return Ok(None);
        }
    }
    passed_gate(receipt, manifest, id).map(Some)
}

fn exact_named_gate<'a>(document: &'a Value, id: &str) -> Result<&'a Value> {
    let gate = document["gates"]
        .as_array()
        .context("missing gates")?
        .iter()
        .filter(|gate| gate["id"] == id)
        .collect::<Vec<_>>();
    let [gate] = gate.as_slice() else {
        bail!("expected one gate {id}");
    };
    Ok(*gate)
}

fn passed_gate(receipt: &Value, manifest: &Value, id: &str) -> Result<Vec<String>> {
    let gate = exact_named_gate(receipt, id)?;
    let selected = receipt["route"]["requiredGateIds"]
        .as_array()
        .context("no required gates")?;
    let launched = receipt["launchedGateIds"]
        .as_array()
        .context("no launched gates")?;
    ensure!(
        gate["state"] == "passed"
            && gate["exitCode"] == 0
            && gate["command"] == exact_named_gate(manifest, id)?["command"]
            && selected.iter().filter(|reported| *reported == id).count() == 1
            && launched.iter().filter(|reported| *reported == id).count() == 1,
        "required native gate {id} did not execute successfully"
    );
    if id == RULE_PUBLICATION_GATE {
        ensure!(
            gate[RULE_PUBLICATION_RECEIPT_FIELD] == json!(RULE_PUBLICATION_NATIVE),
            "{id}: required native rule publication execution evidence is missing or invalid"
        );
    }
    let command: Vec<String> = serde_json::from_value(gate["command"].clone())?;
    let names = named_native_gate_tests(id).context("unregistered native HCI gate")?;
    validate_native_gate_command(id, &command, names)?;
    Ok(command)
}

const HOSTED_PROOF_PHASE_GATE: &str = "ci_hci_hosted_proof_phase_completion";
const HOSTED_ACTIVE_NOTICE_GATE: &str = "ci_hci_hosted_active_availability_notice";
const FIRST_SOURCE_RELEASE_PUBLIC_RERUN_GATE: &str = "ci_hci_first_source_release_public_rerun";
const STANDALONE_PHASE_MANIFEST: &str = "tests/ci/gate-plan-artifact/Cargo.toml";

fn named_native_gate_tests(id: &str) -> Option<&'static [&'static str]> {
    GATES
        .iter()
        .chain(MANAGED_RULE_REVIEW_GATES)
        .find_map(|(registered, names)| (*registered == id).then_some(*names))
}

fn validate_native_gate_command(id: &str, command: &[String], registered: &[&str]) -> Result<()> {
    if id == RULE_PUBLICATION_GATE {
        ensure!(
            command
                .iter()
                .map(String::as_str)
                .eq(RULE_PUBLICATION_COMMAND.iter().copied())
                && registered == RULE_PUBLICATION_NATIVE,
            "{id}: expected unfiltered rule publication suite exactly once"
        );
        return Ok(());
    }

    if let Some(profile) = mixed_governance_paired_contract::registration(id, command)? {
        ensure!(
            registered == profile.tests(),
            "{id}: required native tests differ from the exact managed profile"
        );
        return Ok(());
    }
    let standalone_targets: Option<&[&str]> = match id {
        HOSTED_PROOF_PHASE_GATE => Some(&["--bin", "cockpit-hci-formal"]),
        HOSTED_ACTIVE_NOTICE_GATE => Some(&["--bin", "cockpit-ci-select-route"]),
        FIRST_SOURCE_RELEASE_PUBLIC_RERUN_GATE => {
            Some(&["--test", "public_rerun", "--test", "public_acceptance_pair"])
        }
        _ => None,
    };
    if let Some(standalone_targets) = standalone_targets {
        let canonical = named_native_gate_tests(id).context("no named standalone native tests")?;
        let expected = [
            "cargo",
            "test",
            "--locked",
            "--offline",
            "--manifest-path",
            STANDALONE_PHASE_MANIFEST,
        ]
        .into_iter()
        .chain(standalone_targets.iter().copied())
        .chain(["--", "--exact"])
        .chain(canonical.iter().copied())
        .collect::<Vec<_>>();
        ensure!(
            !canonical.is_empty() && command == expected && registered == canonical,
            "{id}: expected exact named standalone native fixtures"
        );
        return Ok(());
    }
    let invalid = || anyhow::anyhow!("{id}: not a directly executed Cargo test gate");
    ensure!(
        command.first().is_some_and(|program| program == "cargo")
            && command
                .get(1)
                .is_some_and(|subcommand| subcommand == "test"),
        "{}",
        invalid()
    );
    let mut cargo = command[2..].splitn(2, |argument| argument == "--");
    let cargo_side = cargo.next().unwrap_or_default();
    let libtest_side = cargo.next();
    ensure!(
        !EXPLICIT_EXACT_GATES.contains(&id) || libtest_side.is_some(),
        "{id}: critical behavior requires explicit exact native Cargo filters"
    );
    let name = |value: &str| {
        !value.is_empty()
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b':'))
    };
    let target_name = |value: &str| {
        value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    };
    let mut flags = BTreeSet::new();
    let mut targets = BTreeSet::new();
    let mut filters = BTreeSet::new();
    let mut cargo_side = cargo_side.iter().map(String::as_str);
    while let Some(argument) = cargo_side.next() {
        match argument {
            "--locked" | "--offline" | "--lib" => {
                ensure!(flags.insert(argument), "{}", invalid());
            }
            "-p" | "--test" | "--bin" => {
                let value = cargo_side
                    .next()
                    .filter(|value| target_name(value))
                    .ok_or_else(invalid)?;
                if argument == "-p" {
                    ensure!(flags.insert(argument), "{}", invalid());
                }
                ensure!(targets.insert((argument, value)), "{}", invalid());
            }
            filter if name(filter) && filters.is_empty() => {
                filters.insert(filter);
            }
            _ => return Err(invalid()),
        }
    }

    if let Some(libtest_side) = libtest_side {
        let mut exact = false;
        for argument in libtest_side.iter().map(String::as_str) {
            if argument == "--exact" && !exact {
                exact = true;
            } else {
                ensure!(name(argument) && filters.insert(argument), "{}", invalid());
            }
        }
        let expected = registered.iter().copied().collect::<BTreeSet<_>>();
        ensure!(
            exact && !filters.is_empty() && filters == expected,
            "{id}: exact native Cargo filters must equal the registered nonempty test set"
        );
    }
    Ok(())
}

fn native_gate_inventory_arguments(command: &[String], ignored: bool) -> Vec<&str> {
    let mut arguments = command[1..]
        .iter()
        .map(String::as_str)
        .filter(|argument| *argument != "--ignored")
        .collect::<Vec<_>>();
    if !arguments.contains(&"--") {
        arguments.push("--");
    }
    arguments.extend(["--list", "--format", "terse"]);
    if ignored {
        arguments.push("--ignored");
    }
    arguments
}

fn required_native_gate_inventory_arguments<'a>(
    id: &str,
    command: &'a [String],
    ignored: bool,
) -> Vec<&'a str> {
    let mut arguments = native_gate_inventory_arguments(command, ignored);
    if id == RULE_PUBLICATION_GATE {
        arguments.push("--exact");
        arguments.extend_from_slice(RULE_PUBLICATION_NATIVE);
    }
    arguments
}

fn check_inventory(
    id: &str,
    expected: &[&str],
    output: &str,
    ignored: &str,
) -> Result<Vec<String>> {
    let mut actual = BTreeSet::new();
    for test in output
        .lines()
        .filter_map(|line| line.strip_suffix(": test"))
    {
        ensure!(
            !test.is_empty() && actual.insert(test),
            "{id}: invalid or duplicate native test {test:?}"
        );
    }
    let expected = expected.iter().copied().collect::<BTreeSet<_>>();
    ensure!(
        !actual.is_empty() && actual == expected,
        "{id}: expected {expected:?}; listed {actual:?}"
    );
    let mut managed = BTreeSet::new();
    for test in ignored
        .lines()
        .filter_map(|line| line.strip_suffix(": test"))
    {
        ensure!(
            !test.is_empty() && managed.insert(test),
            "{id}: invalid or duplicate ignored native test {test:?}"
        );
    }
    if let Some(profile) = mixed_governance_paired_contract::Profile::ALL
        .into_iter()
        .find(|profile| profile.id() == id)
    {
        ensure!(
            expected == profile.tests().iter().copied().collect() && managed == expected,
            "{id}: expected the exact named fixtures to require the managed runner"
        );
    } else {
        ensure!(
            managed.is_empty(),
            "{id}: required governance tests must not be ignored"
        );
    }
    Ok(actual.into_iter().map(str::to_owned).collect())
}

fn provision(root: &Path, verifier: &Verifier, deadline: Deadline) -> Result<PathBuf> {
    provision_with_rustup(root, verifier, deadline, Path::new("rustup"))
}

fn provision_with_rustup(
    root: &Path,
    verifier: &Verifier,
    deadline: Deadline,
    rustup_executable: &Path,
) -> Result<PathBuf> {
    let archive = root.join("verus.zip");
    let url = format!(
        "https://github.com/verus-lang/verus/releases/download/release%2F{VERUS_RELEASE}/verus-{VERUS_RELEASE}-{}.zip",
        verifier.archive
    );
    check_output_until(
        Command::new("curl")
            .args([
                "--proto",
                "=https",
                "--proto-redir",
                "=https",
                "--fail",
                "--silent",
                "--show-error",
                "--location",
                "--max-time",
                "120",
                "--max-filesize",
                "134217728",
                "--output",
            ])
            .arg(&archive)
            .arg(url),
        "download pinned Verus",
        deadline.limit(std::time::Duration::from_secs(120)),
    )?;
    ensure!(
        fs::metadata(&archive)?.len() <= LIMIT,
        "Verus archive exceeds download budget"
    );
    let checksum = Sha256::digest(fs::read(&archive)?);
    ensure!(
        format!("{checksum:x}") == verifier.archive_sha,
        "Verus archive checksum mismatch"
    );
    let bundle = root.join("bundle");
    fs::create_dir(&bundle)?;
    let mut zip = zip::ZipArchive::new(fs::File::open(archive)?)?;
    let mut size = 0_u64;
    let mut entries = BTreeSet::new();
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index)?;
        let relative = entry.enclosed_name().context("unsafe Verus archive path")?;
        ensure!(
            entries.insert(relative.clone()),
            "duplicate Verus archive path"
        );
        ensure!(
            relative.starts_with(format!("verus-{}", verifier.archive)),
            "unexpected Verus archive member"
        );
        if entry.is_dir() {
            fs::create_dir_all(bundle.join(relative))?;
            continue;
        }
        ensure!(
            entry.is_file() && !entry.is_symlink(),
            "Verus archive member is not a regular file"
        );
        size = size
            .checked_add(entry.size())
            .context("Verus archive size overflow")?;
        ensure!(
            size <= 512 * 1024 * 1024,
            "expanded Verus archive exceeds budget"
        );
        let destination = bundle.join(relative);
        fs::create_dir_all(
            destination
                .parent()
                .context("Verus archive member parent")?,
        )?;
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&destination)?;
        ensure!(
            io::copy(&mut entry, &mut file)? == entry.size(),
            "Verus archive member size changed"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(
                destination,
                fs::Permissions::from_mode(entry.unix_mode().unwrap_or(0o600) & 0o755),
            )?;
        }
    }
    let mut rustup = Command::new(rustup_executable);
    isolated_rust(&mut rustup, root);
    rustup.env_remove("RUSTUP_TOOLCHAIN").args([
        "toolchain",
        "install",
        &toolchain(verifier),
        "--profile",
        "minimal",
        "--no-self-update",
    ]);
    check_output_until(
        &mut rustup,
        "install isolated verifier Rust toolchain",
        deadline,
    )?;
    Ok(bundle.join(format!("verus-{}/verus", verifier.archive)))
}

fn toolchain(verifier: &Verifier) -> String {
    format!("{VERUS_RUST}-{}", verifier.host)
}

fn isolated_rust(command: &mut Command, root: &Path) {
    command
        .env("RUSTUP_HOME", root.join("rustup"))
        .env("CARGO_HOME", root.join("cargo"))
        .env("RUSTUP_AUTO_INSTALL", "0")
        .env("RUSTUP_DIST_SERVER", "https://static.rust-lang.org")
        .env_remove("RUSTUP_UPDATE_ROOT")
        .env_remove("RUSTUP_DIST_ROOT");
}

#[path = "cockpit_hci_formal/negative_coverage.rs"]
mod negative_coverage;

const STANDARD_PROOF_PHASES: [Option<&str>; 2] = [None, Some("cockpit_verus_negative")];

fn verify_proof(
    source: &Path,
    executable: &Path,
    root: &Path,
    verifier: &Verifier,
    proof: &ProofRegistration,
    deadline: Deadline,
    observe: impl Fn(&'static str, proof_phase_diagnostic::Event<'_>),
) -> Result<Value> {
    let observed = verify_registered_proof_with(
        source,
        root,
        verifier,
        proof,
        deadline,
        || Command::new(executable),
        observe,
    )?;
    let mut result = serde_json::Map::new();
    for (key, phase) in observed.phases {
        result.insert(key.into(), phase.into_formal_report());
    }
    Ok(Value::Object(result))
}

struct VerifiedRegisteredProof {
    phases: Vec<(&'static str, ValidatedProofResult)>,
}

fn verify_registered_proof_with(
    source: &Path,
    root: &Path,
    verifier: &Verifier,
    proof: &ProofRegistration,
    deadline: Deadline,
    build_command: impl Fn() -> Command,
    observe: impl Fn(&'static str, proof_phase_diagnostic::Event<'_>),
) -> Result<VerifiedRegisteredProof> {
    let invoke = |negative_cfg: Option<&str>| {
        let mut command = build_command();
        isolated_rust(&mut command, root);
        command
            .current_dir(source)
            .env("RUSTUP_TOOLCHAIN", toolchain(verifier))
            .args(proof_arguments(proof.path, negative_cfg));
        let phase = negative_cfg.unwrap_or("positive");
        capture(&mut command, phase, deadline)
    };
    let proof_bytes = exact_source_file(source, proof.path)?;
    let proof_source = std::str::from_utf8(&proof_bytes)?;
    let exact_symbols = formal_proof_inventory::exact_positive_symbols(proof.path, proof_source)
        .map_err(anyhow::Error::msg)?;
    let mut phases = Vec::new();
    for phase in proof_schedule::required_phases(proof) {
        let checked = proof_phase_diagnostic::run_phase(
            phase.name,
            || invoke(phase.cfg),
            |output| {
                validated_verifier_result(
                    output,
                    phase.cfg,
                    verifier,
                    phase.proof,
                    proof_source,
                    &exact_symbols,
                )
            },
            &observe,
        )?;
        phases.push((phase.name, checked));
    }
    Ok(VerifiedRegisteredProof { phases })
}

fn proof_arguments<'a>(path: &'a str, negative_cfg: Option<&'a str>) -> Vec<&'a str> {
    let mut args = vec![
        "--edition",
        "2024",
        "--crate-type",
        "lib",
        "--output-json",
        "--no-cheating",
    ];
    if let Some(cfg) = negative_cfg {
        args.extend(["--cfg", cfg]);
    }
    args.push(path);
    args
}

#[test]
fn full_release_phase_iterator_preserves_each_registered_root_and_all_intended_negatives() {
    let facts =
        |proof: &ProofRegistration| (proof.path, proof.positive, proof.negative, proof.assertion);
    let release = selected_proofs(Route::Release, None);
    assert_eq!(release.len(), PROOF_IMPACT.len());
    for ((actual, definition), (registered, expected, _)) in release.into_iter().zip(PROOF_IMPACT) {
        assert_eq!(actual, *registered);
        assert_eq!(facts(definition), facts(expected), "{registered}");
        let mut required = vec![
            ("positive", STANDARD_PROOF_PHASES[0], facts(expected)),
            ("negative", STANDARD_PROOF_PHASES[1], facts(expected)),
        ];
        required.extend(
            ADDITIONAL_NEGATIVES
                .iter()
                .filter(|(_, _, additional)| additional.path == expected.path)
                .map(|(cfg, name, additional)| (*name, Some(*cfg), facts(additional))),
        );
        let observed = proof_schedule::required_phases(definition)
            .map(|phase| (phase.name, phase.cfg, facts(phase.proof)))
            .collect::<Vec<_>>();
        assert_eq!(observed, required, "{registered}");
    }
}

#[test]
fn formal_proof_roots_are_invoked_as_libraries() {
    let path = "crates/cockpit-repository/tests/formal/finish_report_protection.rs";
    let positive = proof_arguments(path, None);
    let negative = proof_arguments(path, Some("cockpit_verus_negative"));
    assert_eq!(&positive[2..4], ["--crate-type", "lib"]);
    assert_eq!(&positive[4..], ["--output-json", "--no-cheating", path]);
    assert_eq!(
        &negative[4..],
        [
            "--output-json",
            "--no-cheating",
            "--cfg",
            "cockpit_verus_negative",
            path,
        ]
    );
}

fn validated_verifier_result(
    output: &Output,
    negative_cfg: Option<&str>,
    verifier: &Verifier,
    proof: &ProofRegistration,
    proof_source: &str,
    exact_symbols: &[String],
) -> Result<ValidatedProofResult> {
    let expectation = if negative_cfg.is_some() {
        ProofExpectation::RegisteredAssertionRejected
    } else {
        ProofExpectation::VerifiedWholeCrate
    };
    let toolchain = toolchain(verifier);
    let additional_positives = ADDITIONAL_NEGATIVES
        .iter()
        .filter(|(_, _, obligation)| proof.path == obligation.path)
        .map(|(_, _, obligation)| obligation.positive)
        .chain(exact_symbols.iter().map(String::as_str));
    proof_result::validate(
        output,
        expectation,
        ExpectedVerifier {
            version: VERUS_RELEASE,
            commit: VERUS_COMMIT,
            os: verifier.os,
            toolchain: &toolchain,
        },
        proof,
        proof_source,
        negative_cfg,
        additional_positives,
    )
}

#[cfg(test)]
fn proof_fixture_source(proof: &ProofRegistration) -> String {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    fs::read_to_string(source.join(proof.path)).unwrap()
}

#[cfg(all(test, unix))]
fn proof_fixture_diagnostic(proof: &ProofRegistration) -> Vec<u8> {
    proof_result::fixture_diagnostic(
        &proof_fixture_source(proof),
        STANDARD_PROOF_PHASES[1].unwrap(),
        proof,
    )
    .into_bytes()
}

#[cfg(test)]
fn verifier_result(
    output: &Output,
    negative: bool,
    verifier: &Verifier,
    proof: &ProofRegistration,
) -> Result<Value> {
    validated_verifier_result(
        output,
        negative.then_some(STANDARD_PROOF_PHASES[1].unwrap()),
        verifier,
        proof,
        &proof_fixture_source(proof),
        &[],
    )
    .map(ValidatedProofResult::into_formal_report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_authority_binds_exact_proof_and_pending_native_producers() {
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let gates = manifest["gates"].as_array().unwrap();
        for id in [
            "ci_hci_parallel_slot_authority",
            "ci_hci_parallel_slot_pending_authority",
        ] {
            let gate = gates.iter().find(|gate| gate["id"] == id).unwrap();
            let (_, expected_tests) = GATES.iter().find(|(name, _)| *name == id).unwrap();
            let command = gate["command"].as_array().unwrap();
            let separator = command.iter().position(|part| part == "--").unwrap();
            assert_eq!(command.last().unwrap(), "--exact");
            assert_eq!(
                command[separator + 1..command.len() - 1]
                    .iter()
                    .map(|name| name.as_str().unwrap())
                    .collect::<Vec<_>>(),
                *expected_tests,
            );
            let inputs = gate["impactInputs"].as_array().unwrap();
            for path in PARALLEL_SLOT_AUTHORITY_INPUTS {
                assert!(inputs.iter().any(|input| input.as_str() == Some(*path)));
                assert!(BOUND_FILES.contains(path));
            }
        }
        let proof = "crates/cockpit-repository/tests/formal/parallel_slot_authority.rs".to_owned();
        assert_eq!(
            selected_proofs(Route::Quality, Some(&[proof]))
                .iter()
                .map(|(name, _)| *name)
                .collect::<Vec<_>>(),
            ["parallelSlotAuthority"],
        );
    }

    #[test]
    fn parallel_admission_binds_release_scope_and_dependency_producers() {
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let gate = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == "ci_hci_parallel_slot_admission")
            .unwrap();
        let inputs = gate["impactInputs"].as_array().unwrap();
        for path in PARALLEL_SLOT_ADMISSION_INPUTS {
            assert!(inputs.iter().any(|input| input.as_str() == Some(*path)));
            assert!(BOUND_FILES.contains(path));
        }
        assert!(EXPLICIT_EXACT_GATES.contains(&"ci_hci_parallel_slot_admission"));
        let core_scope_blocker = "crates/cockpit-core/src/scope_path_classification.rs";
        let selected = selected_proofs(Route::Quality, Some(&[core_scope_blocker.to_owned()]));
        assert_eq!(
            selected.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
            ["currentScopeAdmission"],
        );
        for id in [
            "ci_hci_parallel_slot_admission",
            "ci_hci_parallel_scope_observation",
            "ci_hci_parallel_slot_quarantine_observation",
        ] {
            let inputs = manifest["gates"]
                .as_array()
                .unwrap()
                .iter()
                .find(|gate| gate["id"] == id)
                .unwrap()["impactInputs"]
                .as_array()
                .unwrap();
            assert!(
                !inputs
                    .iter()
                    .any(|input| input.as_str() == Some(core_scope_blocker))
            );
        }
        assert!(
            selected_proofs(Route::Quality, Some(&["crates/cockpit-repository/src/repository_facade/parallel_slot_leases/admission_rule.rs".into()]))
                .iter().any(|(name, _)| *name == "parallelSlotAdmission")
        );
        for (cfg, assertion) in [
            (
                "cockpit_verus_negative_parallel_scope_held",
                "assert(accepted)",
            ),
            (
                "cockpit_verus_negative_parallel_old_lease",
                "assert(allowed.1)",
            ),
        ] {
            assert!(
                ADDITIONAL_NEGATIVES
                    .iter()
                    .any(|(actual, _, proof)| { *actual == cfg && proof.assertion == assertion })
            );
        }
    }

    #[test]
    fn parallel_observation_registers_sorted_exact_native_and_bound_formal_evidence() {
        let actual: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let gates = actual["gates"].as_array().unwrap();
        assert!(
            gates
                .iter()
                .map(|item| item["id"].as_str().unwrap())
                .is_sorted()
        );
        for name in [
            "ci_hci_parallel_scope_observation",
            "ci_hci_parallel_slot_quarantine_observation",
        ] {
            let gate = gates.iter().find(|item| item["id"] == name).unwrap();
            let (_, tests) = GATES.iter().find(|(id, _)| *id == name).unwrap();
            let command = gate["command"].as_array().unwrap();
            assert_eq!(command[7], "collaboration_cli");
            assert_eq!(command.last().unwrap(), "--exact");
            assert_eq!(
                command[9..command.len() - 1]
                    .iter()
                    .map(|item| item.as_str().unwrap())
                    .collect::<Vec<_>>(),
                *tests
            );
            for input in PARALLEL_SCOPE_OBSERVATION_INPUTS {
                assert!(
                    gate["impactInputs"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|path| path.as_str() == Some(*input))
                );
                assert!(BOUND_FILES.contains(input));
            }
        }
        let roots = PROOF_IMPACT
            .iter()
            .map(|(_, proof, _)| proof.path.to_owned())
            .collect::<BTreeSet<_>>();
        validate_registration_inventory(&actual, &roots, GATES, PROOF_IMPACT, BOUND_FILES).unwrap();
        let producer = "crates/cockpit-repository/src/repository_facade/scope_compatibility/observation_rule.rs";
        let without_producer = BOUND_FILES
            .iter()
            .copied()
            .filter(|path| *path != producer)
            .collect::<Vec<_>>();
        assert!(
            validate_registration_inventory(
                &actual,
                &roots,
                GATES,
                PROOF_IMPACT,
                &without_producer
            )
            .is_err()
        );
        assert!(ADDITIONAL_NEGATIVES.iter().any(|(cfg, _, proof)| {
            *cfg == "cockpit_verus_negative_slot_observation"
                && proof.positive == "parallel_slot_quarantine::observe_inventory"
                && proof.assertion == "assert(observed.1)"
        }));
    }

    #[test]
    fn prerequisite_recovery_must_bind_native_evidence_and_its_producers() {
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        for (id, selector, tests, test_source, producer) in [
            (
                "ci_hci_checkpoint_recovery_cli",
                "checkpoint_identity_cli::",
                &[
                    "checkpoint_identity_cli::checkpoint_retries_at_its_own_step_after_topic_identity_is_restored",
                    "checkpoint_identity_cli::contradictory_native_checkpoint_vetoes_exact_legacy_candidate_ownership",
                ][..],
                "crates/cockpit-cli/tests/material_review.rs",
                "crates/cockpit-repository/src/material_candidate_freeze.rs",
            ),
            (
                "ci_hci_scope_recovery_cli_mcp",
                "status_and_preflight_return_to_current_scope_after_an_old_green_result",
                &["status_and_preflight_return_to_current_scope_after_an_old_green_result"][..],
                "crates/cockpit-cli/tests/committed_scope_admission.rs",
                "crates/cockpit-repository/src/status_projection.rs",
            ),
        ] {
            assert!(
                GATES.contains(&(id, tests)),
                "missing native evidence for {id}"
            );
            assert!(BOUND_FILES.contains(&test_source), "missing {test_source}");
            assert!(BOUND_FILES.contains(&producer), "missing {producer}");
            let gate = manifest["gates"]
                .as_array()
                .unwrap()
                .iter()
                .find(|gate| gate["id"] == id)
                .unwrap();
            assert!(gate.get("minimumProfile").is_none());
            assert!(
                gate["impactInputs"]
                    .as_array()
                    .is_some_and(|paths| !paths.is_empty())
            );
            assert_eq!(
                gate["command"].as_array().unwrap().last().unwrap(),
                selector
            );
        }
    }

    #[test]
    fn native_gate_commands_accept_only_the_registered_test_shapes() {
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let mut mismatches = Vec::new();
        for (id, expected) in GATES {
            let gate = manifest["gates"]
                .as_array()
                .unwrap()
                .iter()
                .find(|gate| gate["id"] == *id)
                .expect("registered gate");
            let command: Vec<String> = serde_json::from_value(gate["command"].clone()).unwrap();
            if let Err(error) = validate_native_gate_command(id, &command, expected) {
                mismatches.push(format!("{id}: {command:?}: {error:#}"));
            }
        }
        assert!(mismatches.is_empty(), "{}", mismatches.join("\n"));
    }

    #[test]
    fn first_source_public_rerun_requires_exact_suite_and_executed_receipt() {
        let id = FIRST_SOURCE_RELEASE_PUBLIC_RERUN_GATE;
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let gate = exact_named_gate(&manifest, id).unwrap();
        let command: Vec<String> = serde_json::from_value(gate["command"].clone()).unwrap();
        let expected = named_native_gate_tests(id).unwrap();
        assert!(validate_native_gate_command(id, &command, expected).is_ok());

        let mut bad = command.clone();
        bad[5] = "Cargo.toml".into();
        assert!(validate_native_gate_command(id, &bad, expected).is_err());
        let mut bad = command.clone();
        bad.pop();
        assert!(validate_native_gate_command(id, &bad, expected).is_err());
        let mut bad = command.clone();
        bad[6] = "--bin".into();
        assert!(validate_native_gate_command(id, &bad, expected).is_err());
        let mut bad = command.clone();
        bad.drain(8..10);
        assert!(validate_native_gate_command(id, &bad, expected).is_err());
        let mut bad = command.clone();
        bad[9] = "stage_release_source".into();
        assert!(validate_native_gate_command(id, &bad, expected).is_err());

        let receipt = json!({
            "gates": [{"id":id,"command":command,"state":"passed","exitCode":0}],
            "route":{"requiredGateIds":[id]},
            "launchedGateIds":[]
        });
        assert!(passed_gate(&receipt, &manifest, id).is_err());
    }

    #[test]
    fn native_gate_receipts_keep_exact_execution_and_reject_nonexecution() {
        let id = "ci_hci_prepared_start_mcp";
        let names = GATES.iter().find(|(key, _)| *key == id).unwrap().1;
        let [first, second] = names else {
            panic!("expected two names")
        };
        let make_report = |tail: &[&str]| {
            let mut command = vec![
                "cargo",
                "test",
                "--locked",
                "--offline",
                "-p",
                "cockpit-mcp",
                "--test",
                "rpc",
            ];
            command.extend_from_slice(tail);
            let result = json!({"id":id,"command":command,"state":"passed","exitCode":0});
            json!({"gates":[result],"route":{"requiredGateIds":[id]},"launchedGateIds":[id]})
        };

        let legacy = make_report(&["governance_reachability_mcp_prepared_start"]);
        let command = passed_gate(&legacy, &legacy, id).unwrap();
        let listing = native_gate_inventory_arguments(&command, false);
        assert_eq!(
            &listing[listing.len() - 4..],
            ["--", "--list", "--format", "terse"]
        );

        let exact = make_report(&["--", first, "--exact", second]);
        let command = passed_gate(&exact, &exact, id).unwrap();
        let listing = native_gate_inventory_arguments(&command, true);
        assert_eq!(
            &listing[listing.len() - 7..],
            [
                *first,
                "--exact",
                *second,
                "--list",
                "--format",
                "terse",
                "--ignored"
            ]
        );
        assert_eq!(
            listing.iter().filter(|argument| **argument == "--").count(),
            1
        );
        assert!(
            passed_gate(&exact, &legacy, id).is_err(),
            "must not accept changed receipt command"
        );
        for bad in [
            vec!["--no-run"],
            vec!["--", first, second, "--exact", "--no-run"],
            vec!["--", first, second, "--exact", "--list"],
            vec!["--", first, second, "--exact", "--ignored"],
            vec!["--", first, second, "--exact", "--skip", first],
            vec!["--", first, second, "--exact", "--"],
            vec!["--", first, second, "--exact", "--exact"],
            vec!["--", first, second, "--exact", first],
            vec!["--", first, "unknown_name", "--exact"],
            vec!["--", first, "", "--exact"],
            vec!["--", "--exact"],
            vec!["--"],
        ] {
            let report = make_report(&bad);
            assert!(passed_gate(&report, &report, id).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn prepared_start_receipt_keeps_every_executed_verus_result() {
        let result = json!({
            "positive":{"result":"ok"},
            "negative":{"expectedAssertionRejected":true,"case":"blocked"},
            "negativeAutomaticProgress":{"expectedAssertionRejected":true,"case":"cycle"},
            "negativeReachableRetry":{"expectedAssertionRejected":true,"case":"stale"},
            "negativeFutureCheckedCase":{"expectedAssertionRejected":true,"case":"future"}
        });
        let mut report = json!({"unrelated":{"kept":true}});
        store_prepared_start_proof(&mut report, &result).unwrap();
        for (key, value) in result.as_object().unwrap() {
            assert_eq!(&report[key], value, "{key}");
        }
        assert_eq!(report["unrelated"]["kept"], true);
        let before = report.clone();
        let mut conflicting = result;
        conflicting["unrelated"] = json!({"overwritten":true});
        assert!(store_prepared_start_proof(&mut report, &conflicting).is_err());
        assert_eq!(report, before);
    }

    #[test]
    fn hci_native_proof_consumer_distinguishes_verified_unchanged_from_missing_execution() {
        let id = "ci_hci_prepared_start_mcp";
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let command = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == id)
            .unwrap()["command"]
            .clone();
        let mocked_impact = json!({
            "state":"confirmed_unaffected","receiptDigest":"sha256:test-bound-impact",
            "testedRevision":"synthetic-tested-revision","testedTree":"synthetic-tested-tree"
        });
        let receipt = json!({
            "gates":[{"id":id,"command":command,"state":"not_applicable","exitCode":null,
                "notApplicableReason":"confirmed_unaffected_by_tested_source",
                "coverageClaimed":false,"testedImpact":mocked_impact}],
            "route":{"requiredGateIds":[id]},"launchedGateIds":[]
        });
        let verified = HostedHciImpact {
            unchanged_gate_ids: BTreeSet::from([id.into()]),
            witness: mocked_impact,
        };
        assert!(
            observed_native_gate(&receipt, &manifest, id, Some(&verified), true)
                .unwrap()
                .is_none()
        );
        assert!(observed_native_gate(&receipt, &manifest, id, None, true).is_err());
        assert!(observed_native_gate(&receipt, &manifest, id, Some(&verified), false).is_err());
        let mut forged = receipt.clone();
        forged["gates"][0]["testedImpact"]["testedTree"] = json!("other tree");
        assert!(observed_native_gate(&forged, &manifest, id, Some(&verified), true).is_err());
        let mut ghost = receipt.clone();
        ghost["launchedGateIds"] = json!([id]);
        assert!(observed_native_gate(&ghost, &manifest, id, Some(&verified), true).is_err());
    }

    #[test]
    fn hci_native_impact_reuses_scope_matcher_and_never_exempts_release() {
        let manifest = json!({"gates":[
            {"id":"precheck","impactInputs":["**"]},
            {"id":"ci_hci_a","impactInputs":["docs/a.md"],"dependsOn":["precheck"]},
            {"id":"ci_hci_b","impactInputs":["docs/b.md"],"dependsOn":["precheck"]},
            {"id":"ci_hci_needed","impactInputs":["docs/needed.md"]},
            {"id":"ordinary","impactInputs":["docs/ordinary.md"], "dependsOn":["ci_hci_needed"]}
        ]});
        let mut route = json!({
            "stage":"pull_request","selectedProfile":"standard","risk":"normal","headRevision":"head",
            "manifestDigest":"sha256:bound-manifest",
            "requiredGateIds":["precheck","ci_hci_a","ci_hci_b","ci_hci_needed","ordinary"]
        });
        let mut verified = json!({
            "schemaVersion":1,"kind":"ci_tested_impact","eventName":"pull_request",
            "sourceHeadRevision":"head","testedManifestDigest":"sha256:bound-manifest",
            "receiptDigest":"sha256:bound-receipt","testedRevision":"test-merge","testedTree":"test-tree",
            "observation":{"state":"confirmed","changes":[{"path":"docs/a.md","kind":"modified"}]}
        });
        let unchanged = |route: &Value, verified: &Value| {
            hosted_hci_impact(&manifest, route, verified)
                .map(|impact| impact.unchanged_gate_ids)
                .unwrap_or_default()
        };
        assert_eq!(
            unchanged(&route, &verified),
            BTreeSet::from(["ci_hci_b".into()])
        );
        verified["observation"]["changes"] = json!([]);
        assert_eq!(
            unchanged(&route, &verified),
            BTreeSet::from(["ci_hci_a".into(), "ci_hci_b".into()])
        );
        for kind in ["deleted", "type_changed", "unknown"] {
            verified["observation"]["changes"] = json!([{"path":"docs/a.md","kind":kind}]);
            assert!(unchanged(&route, &verified).is_empty(), "{kind}");
        }
        verified["observation"]["changes"] = json!([{"path":"Cargo.toml","kind":"modified"}]);
        assert!(unchanged(&route, &verified).is_empty());
        verified["observation"]["changes"] = json!([]);
        route["stage"] = json!("release");
        assert!(unchanged(&route, &verified).is_empty());
        route["stage"] = json!("pull_request");
        route["risk"] = json!("high");
        assert!(unchanged(&route, &verified).is_empty());
        route["risk"] = json!("normal");
        verified["observation"]["state"] = json!("unknown");
        assert!(unchanged(&route, &verified).is_empty());
        verified["observation"]["state"] = json!("confirmed");
        verified["sourceHeadRevision"] = json!("foreign");
        assert!(unchanged(&route, &verified).is_empty());
    }

    #[test]
    fn paired_gates_check_exact_manifest_and_real_inventory() {
        use crate::mixed_governance_paired_contract::Profile;
        for profile in Profile::ALL {
            let id = profile.id();
            let names = profile.tests();
            let command = profile.command().map(str::to_owned).collect::<Vec<_>>();
            assert!(validate_native_gate_command(id, &command, names).is_ok());
            assert!(validate_native_gate_command("ci_hci_unrelated", &command, names).is_err());
            assert!(
                validate_native_gate_command(id, &command[..command.len() - 1], names).is_err()
            );
            assert!(validate_native_gate_command(id, &command, &names[..names.len() - 1]).is_err());
            assert!(!native_gate_inventory_arguments(&command, false).contains(&"--ignored"));
            assert_eq!(
                native_gate_inventory_arguments(&command, true)
                    .iter()
                    .filter(|arg| **arg == "--ignored")
                    .count(),
                1
            );
            let listing = names
                .iter()
                .map(|name| format!("{name}: test"))
                .collect::<Vec<_>>();
            let inventory = listing.join("\n");
            let incomplete = listing[..listing.len() - 1].join("\n");
            assert!(check_inventory(id, names, &inventory, &inventory).is_ok());
            assert!(check_inventory(id, names, &inventory, &incomplete).is_err());
            assert!(check_inventory(id, names, &incomplete, &inventory).is_err());
            assert!(check_inventory("ci_hci_unrelated", names, &inventory, &inventory).is_err());
        }
    }

    #[test]
    fn native_gate_inventory_lists_real_tests_and_rejects_ignored_or_zero() {
        let fixture = tempfile::tempdir().unwrap();
        fs::create_dir(fixture.path().join("src")).unwrap();
        fs::write(fixture.path().join("Cargo.toml"),
            "[package]\nname = \"synthetic-native-intake\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
        fs::write(
            fixture.path().join("src/lib.rs"),
            "#[test] fn first() {} #[test] fn second() {} #[test] #[ignore] fn skipped() {}",
        )
        .unwrap();
        let collect = |command: &[String], ignored| {
            let mut cargo = Command::new(&command[0]);
            cargo
                .current_dir(fixture.path())
                .env_remove("CARGO_TARGET_DIR")
                .args(native_gate_inventory_arguments(command, ignored));
            String::from_utf8(
                check_output(&mut cargo, "synthetic Cargo inventory")
                    .unwrap()
                    .stdout,
            )
            .unwrap()
        };
        let check = |names: &[&str]| {
            let command = ["cargo", "test", "--offline", "--lib", "--", "--exact"]
                .into_iter()
                .chain(names.iter().copied())
                .map(str::to_owned)
                .collect::<Vec<_>>();
            validate_native_gate_command("fixture", &command, names).unwrap();
            check_inventory(
                "fixture",
                names,
                &collect(&command, false),
                &collect(&command, true),
            )
        };
        assert_eq!(check(&["first", "second"]).unwrap(), ["first", "second"]);
        assert!(check(&["skipped"]).is_err());
        assert!(check(&["absent"]).is_err());
        assert!(check_inventory("fixture", &["first"], "first: test\nfirst: test\n", "").is_err());
    }

    #[test]
    fn native_gate_and_test_names_must_all_be_present() {
        let &(gate_id, expected) = GATES
            .iter()
            .find(|(id, _)| *id == "ci_hci_prepared_start_mcp")
            .expect("registered MCP gate");
        assert!(check_inventory(gate_id, expected, "0 tests, 0 benchmarks", "").is_err());
        assert!(check_inventory(gate_id, expected, &format!("{}: test", expected[0]), "").is_err());
        let inventory = expected
            .iter()
            .map(|name| format!("{name}: test\n"))
            .collect::<String>();
        assert_eq!(
            check_inventory(gate_id, expected, &inventory, "")
                .unwrap()
                .len(),
            expected.len()
        );
        assert!(check_inventory(gate_id, expected, &inventory, &inventory).is_err());
        let mut report = json!({
            "route":{"requiredGateIds":[gate_id]},
            "launchedGateIds":[],
            "gates":[{"id":gate_id, "command":["cargo","test","--test","rpc"], "state":"passed", "exitCode":0}]
        });
        let manifest = report.clone();
        assert!(passed_gate(&report, &manifest, gate_id).is_err());
        report["launchedGateIds"] = json!([gate_id]);
        assert!(passed_gate(&report, &manifest, gate_id).is_ok());
        report["gates"][0]["command"] = json!(["cargo", "test", "--no-run"]);
        assert!(passed_gate(&report, &manifest, gate_id).is_err());
        report["gates"][0]["state"] = json!("failed");
        assert!(passed_gate(&report, &manifest, gate_id).is_err());
    }

    #[test]
    fn quality_binds_tested_merge_and_release_binds_package_source() {
        let mut route = json!({"headRevision":"pr-head", "receiptDigest":"plan", "manifestDigest":"manifest", "stage":"pull_request", "executionOrder":[], "requiredGateIds":[]});
        let quality_report = json!({"schemaVersion":2,"state":"passed","route":route});
        let quality = json!({"testedRevision":"tested-merge","routeHeadRevision":"pr-head"});
        assert!(
            check_gate_binding(
                Route::Quality,
                "tested-merge",
                "manifest",
                &route,
                &quality_report,
                Some(&quality)
            )
            .is_ok()
        );
        assert!(
            check_gate_binding(
                Route::Quality,
                "pr-head",
                "manifest",
                &route,
                &quality_report,
                Some(&quality)
            )
            .is_err()
        );
        route["stage"] = json!("release");
        route["headRevision"] = json!("package-source");
        let release_report = json!({"schemaVersion":2,"state":"passed","route":route});
        assert!(
            check_gate_binding(
                Route::Release,
                "package-source",
                "manifest",
                &route,
                &release_report,
                None
            )
            .is_ok()
        );
        assert!(
            check_gate_binding(
                Route::Release,
                "workflow-source",
                "manifest",
                &route,
                &release_report,
                None
            )
            .is_err()
        );
        assert!(
            check_gate_binding(
                Route::Release,
                "package-source",
                "modified",
                &route,
                &release_report,
                None
            )
            .is_err()
        );
    }

    #[test]
    fn whole_proof_positive_requires_each_registered_symbol() {
        let (_, root, _) = PROOF_IMPACT
            .iter()
            .find(|(id, _, _)| *id == "parallelCandidateImpactReport")
            .unwrap();
        let (_, _, short) = ADDITIONAL_NEGATIVES
            .iter()
            .find(|(_, name, _)| *name == "negativeDescriptiveCandidatePreflightHandoff")
            .unwrap();
        assert_eq!(root.path, short.path);
        let mut details = serde_json::Map::from_iter([(root.positive.into(), json!({}))]);
        for (_, _, additional) in ADDITIONAL_NEGATIVES {
            if additional.path == root.path {
                details.insert(additional.positive.into(), json!({}));
            }
        }
        let complete = json!({
            "verus": {
                "version": VERUS_RELEASE, "commit": VERUS_COMMIT,
                "platform":{"os":"linux","arch":"x86_64"}, "toolchain":toolchain(&LINUX)
            },
            "verification-results": {
                "is-verifying-entire-crate":true,"encountered-vir-error":false,
                "encountered-error":false,"success":true,"verified":details.len(),"errors":0
            },
            "func-details": details,
        });
        let output = |report: &Value| Output {
            status: std::process::ExitStatus::default(),
            stdout: serde_json::to_vec(report).unwrap(),
            stderr: Vec::new(),
        };
        assert!(verifier_result(&output(&complete), false, &LINUX, root).is_ok());
        let mut missing = complete.clone();
        let details = missing["func-details"].as_object_mut().unwrap();
        details
            .remove(short.positive)
            .expect("registered positive symbol");
        details.insert(
            "parallel_candidate_impact_report::unrelated_success".into(),
            json!({}),
        );
        let error = verifier_result(&output(&missing), false, &LINUX, root).unwrap_err();
        assert_eq!(
            error.to_string(),
            format!(
                "missing exact positive governance theorem {} in {}",
                short.positive, short.path
            )
        );
    }

    #[test]
    #[cfg(unix)]
    fn verifier_distinguishes_the_counterexample_from_a_tool_failure() {
        use std::os::unix::process::ExitStatusExt;
        let mut proof = json!({
            "verus": {
                "version": VERUS_RELEASE, "commit": VERUS_COMMIT,
                "platform":{"os":"linux","arch":"x86_64"}, "toolchain":toolchain(&LINUX)
            },
            "verification-results": {
                "is-verifying-entire-crate":true,"encountered-vir-error":false,
                "encountered-error":true,"success":false,"verified":1,"errors":1
            },
            "func-details": {
                "governance_reachability::select_prepared_start_route":{},
                "governance_reachability::a_blocked_preflight_can_start_implementation":{}
            }
        });
        let mut output = Output {
            status: std::process::ExitStatus::from_raw(256),
            stdout: serde_json::to_vec(&proof).unwrap(),
            stderr: proof_fixture_diagnostic(&PREPARED_START),
        };
        assert!(verifier_result(&output, true, &LINUX, &PREPARED_START).is_ok());
        assert!(verifier_result(&output, true, &LINUX, &WORKSPACE_TIMEOUT).is_err());
        let mut timeout_output = Output {
            status: output.status,
            stdout: Vec::new(),
            stderr: output.stderr.clone(),
        };
        let mut timeout = proof.clone();
        timeout["func-details"] = json!({
            (WORKSPACE_TIMEOUT.positive): {},
            (WORKSPACE_TIMEOUT.negative): {},
        });
        timeout_output.stdout = serde_json::to_vec(&timeout).unwrap();
        assert!(verifier_result(&timeout_output, true, &LINUX, &WORKSPACE_TIMEOUT).is_err());
        timeout_output.stderr = proof_fixture_diagnostic(&WORKSPACE_TIMEOUT);
        assert!(verifier_result(&timeout_output, true, &LINUX, &WORKSPACE_TIMEOUT).is_ok());
        assert!(verifier_result(&timeout_output, false, &LINUX, &WORKSPACE_TIMEOUT).is_err());
        assert!(verifier_result(&timeout_output, true, &LINUX, &DEPENDENCY_AUDIT).is_err());
        let mut audit = proof.clone();
        audit["func-details"] = json!({
            (DEPENDENCY_AUDIT.positive): {},
            (DEPENDENCY_AUDIT.negative): {},
        });
        let mut audit_output = Output {
            status: output.status,
            stdout: serde_json::to_vec(&audit).unwrap(),
            stderr: timeout_output.stderr,
        };
        assert!(verifier_result(&audit_output, true, &LINUX, &DEPENDENCY_AUDIT).is_err());
        audit_output.stderr = proof_fixture_diagnostic(&DEPENDENCY_AUDIT);
        assert!(verifier_result(&audit_output, true, &LINUX, &DEPENDENCY_AUDIT).is_ok());
        assert!(verifier_result(&audit_output, false, &LINUX, &DEPENDENCY_AUDIT).is_err());
        assert!(verifier_result(&audit_output, true, &LINUX, &RECEIPT_REPLACEMENT).is_err());
        let mut receipt = proof.clone();
        receipt["func-details"] = json!({
            (RECEIPT_REPLACEMENT.positive): {},
            (RECEIPT_REPLACEMENT.negative): {},
        });
        let mut receipt_output = Output {
            status: output.status,
            stdout: serde_json::to_vec(&receipt).unwrap(),
            stderr: audit_output.stderr,
        };
        assert!(verifier_result(&receipt_output, true, &LINUX, &RECEIPT_REPLACEMENT).is_err());
        receipt_output.stderr = proof_fixture_diagnostic(&RECEIPT_REPLACEMENT);
        assert!(verifier_result(&receipt_output, true, &LINUX, &RECEIPT_REPLACEMENT).is_ok());
        assert!(verifier_result(&receipt_output, false, &LINUX, &RECEIPT_REPLACEMENT).is_err());
        assert!(verifier_result(&receipt_output, true, &LINUX, &COMPOSITION_OUTCOME).is_err());
        let mut composition = proof.clone();
        composition["func-details"] = json!({
            (COMPOSITION_OUTCOME.positive): {},
            (COMPOSITION_OUTCOME.negative): {},
        });
        let mut composition_output = Output {
            status: output.status,
            stdout: serde_json::to_vec(&composition).unwrap(),
            stderr: receipt_output.stderr,
        };
        assert!(verifier_result(&composition_output, true, &LINUX, &COMPOSITION_OUTCOME).is_err());
        composition_output.stderr = proof_fixture_diagnostic(&COMPOSITION_OUTCOME);
        assert!(verifier_result(&composition_output, true, &LINUX, &COMPOSITION_OUTCOME).is_ok());
        assert!(verifier_result(&composition_output, false, &LINUX, &COMPOSITION_OUTCOME).is_err());
        assert!(verifier_result(&output, false, &LINUX, &PREPARED_START).is_err());
        output.stderr = b"download failed".to_vec();
        assert!(verifier_result(&output, true, &LINUX, &PREPARED_START).is_err());
        output.stderr.clear();
        output.status = std::process::ExitStatus::from_raw(0);
        proof["verification-results"]["success"] = json!(true);
        proof["verification-results"]["encountered-error"] = json!(false);
        proof["verification-results"]["errors"] = json!(0);
        proof["verification-results"]["verified"] = json!(0);
        output.stdout = serde_json::to_vec(&proof).unwrap();
        assert!(verifier_result(&output, false, &LINUX, &PREPARED_START).is_err());
    }
}

#[cfg(test)]
mod required_workspace_timeout_regression {
    use super::*;

    #[test]
    fn workspace_timeout_test_must_be_a_required_native_gate() {
        let test = "workspace_runner_rejects_timeouts_outside_the_budget";
        let (id, expected) = GATES
            .iter()
            .find(|(_, tests)| tests.contains(&test))
            .expect("formal verification must require the production workspace-timeout test");
        assert_eq!(*expected, &[test]);
        for file in [
            WORKSPACE_TIMEOUT.path,
            "crates/cockpit-cli/src/workspace_package_runner.rs",
            "crates/cockpit-cli/src/workspace_package_runner/timeout_policy.rs",
            "crates/cockpit-cli/tests/workspace_package_runner.rs",
        ] {
            assert!(BOUND_FILES.contains(&file), "missing {file}");
        }
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let gate = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == *id)
            .expect("registered native timeout gate");
        assert!(gate.get("minimumProfile").is_none());
        assert!(
            gate["impactInputs"]
                .as_array()
                .is_some_and(|paths| !paths.is_empty())
        );
        assert_eq!(gate["command"].as_array().unwrap().last().unwrap(), test);
        let mut result = gate.clone();
        result["state"] = json!("passed");
        result["exitCode"] = json!(0);
        let mut receipt = json!({
            "gates": [result],
            "route": {"requiredGateIds": [id]},
            "launchedGateIds": []
        });
        assert!(passed_gate(&receipt, &manifest, id).is_err());
        receipt["launchedGateIds"] = json!([id]);
        assert!(passed_gate(&receipt, &manifest, id).is_ok());
        assert!(check_inventory(id, expected, "", "").is_err());
        assert!(check_inventory(id, expected, &format!("{test}: test\n"), "").is_ok());
    }
}

#[cfg(test)]
mod required_dependency_audit_regression {
    use super::*;

    #[test]
    fn dependency_audit_verdict_requires_native_gate_evidence() {
        let test = "dependency_audit_reports_clean_hit_and_unavailable";
        let (id, expected) = GATES
            .iter()
            .find(|(_, tests)| tests.contains(&test))
            .expect("formal verification must require the native dependency-audit verdict test");
        assert_eq!(*expected, &[test]);
        for file in [
            DEPENDENCY_AUDIT.path,
            "crates/cockpit-cli/src/dependency_audit.rs",
            "crates/cockpit-cli/src/dependency_audit_verdict.rs",
            "crates/cockpit-cli/tests/dependency_audit.rs",
            "crates/cockpit-cli/tests/fixtures/dependency_audit_probe.rs",
        ] {
            assert!(BOUND_FILES.contains(&file), "missing {file}");
        }
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let gate = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == *id)
            .expect("registered dependency audit gate");
        assert!(gate.get("minimumProfile").is_none());
        assert!(
            gate["impactInputs"]
                .as_array()
                .is_some_and(|paths| !paths.is_empty())
        );
        assert_eq!(gate["command"].as_array().unwrap().last().unwrap(), test);
        let mut result = gate.clone();
        result["state"] = json!("passed");
        result["exitCode"] = json!(0);
        let mut receipt = json!({
            "gates": [result],
            "route": {"requiredGateIds": [id]},
            "launchedGateIds": []
        });
        assert!(passed_gate(&receipt, &manifest, id).is_err());
        receipt["launchedGateIds"] = json!([id]);
        assert!(passed_gate(&receipt, &manifest, id).is_ok());
        assert!(check_inventory(id, expected, "", "").is_err());
        assert!(check_inventory(id, expected, &format!("{test}: test\n"), "").is_ok());
    }
}

#[cfg(test)]
mod required_receipt_replacement_regression {
    use super::*;

    #[test]
    fn receipt_replacement_requires_both_native_transitions() {
        for file in [
            RECEIPT_REPLACEMENT.path,
            "crates/cockpit-release/src/resume.rs",
            "crates/cockpit-release/src/resume/receipt_replacement.rs",
            "crates/cockpit-cli/tests/acceptance_recovery.rs",
        ] {
            assert!(BOUND_FILES.contains(&file), "missing {file}");
        }
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        for test in [
            "completed_receipt_is_unchanged_by_replay_or_conflicting_results",
            "failed_phase_is_recorded_and_success_replaces_only_the_latest_result",
        ] {
            let (id, expected) = GATES
                .iter()
                .find(|(_, tests)| tests.contains(&test))
                .unwrap_or_else(|| {
                    panic!("missing required native receipt replacement coverage: {test}")
                });
            assert_eq!(*expected, &[test]);
            let gate = manifest["gates"]
                .as_array()
                .unwrap()
                .iter()
                .find(|gate| gate["id"] == *id)
                .expect("registered receipt gate");
            assert!(gate.get("minimumProfile").is_none());
            assert!(
                gate["impactInputs"]
                    .as_array()
                    .is_some_and(|paths| !paths.is_empty())
            );
            assert_eq!(gate["command"].as_array().unwrap().last().unwrap(), test);
            let mut result = gate.clone();
            result["state"] = json!("passed");
            result["exitCode"] = json!(0);
            let mut receipt = json!({
                "gates": [result],
                "route": {"requiredGateIds": [id]},
                "launchedGateIds": []
            });
            assert!(passed_gate(&receipt, &manifest, id).is_err());
            receipt["launchedGateIds"] = json!([id]);
            assert!(passed_gate(&receipt, &manifest, id).is_ok());
            assert!(check_inventory(id, expected, "", "").is_err());
            assert!(check_inventory(id, expected, &format!("{test}: test\n"), "").is_ok());
        }
    }
}

#[cfg(test)]
mod required_composition_outcome_regression {
    use super::*;

    #[test]
    fn composition_outcome_requires_native_adapter_evidence() {
        for file in [
            COMPOSITION_OUTCOME.path,
            "crates/cockpit-verification/src/composition.rs",
            "crates/cockpit-verification/src/composition_outcome_rule.rs",
        ] {
            assert!(BOUND_FILES.contains(&file), "missing {file}");
        }
        let test = "composition::composition_outcome_adapter_tests::unresolved_success_never_completes_execution_evidence";
        let (id, expected) = GATES
            .iter()
            .find(|(_, tests)| tests.contains(&test))
            .expect("formal verification must require composition outcome adapter coverage");
        assert_eq!(expected.len(), 6);
        assert!(expected.contains(
            &"composition::composition_outcome_adapter_tests::only_unmixed_descendant_fallback_can_enter_managed_reconciliation"
        ));
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let gate = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == *id)
            .expect("registered composition gate");
        assert!(gate.get("minimumProfile").is_none());
        assert!(
            gate["impactInputs"]
                .as_array()
                .is_some_and(|paths| !paths.is_empty())
        );
        assert_eq!(
            gate["command"].as_array().unwrap().last().unwrap(),
            "composition::composition_outcome_adapter_tests::"
        );
        let mut result = gate.clone();
        result["state"] = json!("passed");
        result["exitCode"] = json!(0);
        let mut receipt = json!({
            "gates": [result],
            "route": {"requiredGateIds": [id]},
            "launchedGateIds": []
        });
        assert!(passed_gate(&receipt, &manifest, id).is_err());
        receipt["launchedGateIds"] = json!([id]);
        assert!(passed_gate(&receipt, &manifest, id).is_ok());
        assert!(check_inventory(id, expected, "", "").is_err());
        assert!(check_inventory(id, expected, &format!("{test}: test\n"), "").is_err());
        let complete = expected
            .iter()
            .map(|name| format!("{name}: test\n"))
            .collect::<String>();
        assert!(check_inventory(id, expected, &complete, "").is_ok());
        assert!(check_inventory(id, expected, &complete, &format!("{test}: test\n")).is_err());
    }
}

#[cfg(test)]
#[path = "cockpit_hci_formal/proof_impact_regressions.rs"]
mod proof_impact_regressions;

#[cfg(test)]
mod required_verification_restart_regression {
    use super::*;

    #[test]
    fn verification_restart_requires_exact_native_admission_and_repeat() {
        let proof_key = "verificationRestart";
        let gate_id = "ci_hci_verification_restart";
        let native_tests = [
            "verification_restart_admission_tests::dispatch_without_post_spawn_observation_holds_only_the_exact_node",
            "verification_restart_admission_tests::exact_unresolved_started_node_is_held_after_reentry_but_observation_remains_available",
            "verification_restart_admission_known_exit_with_owned_cleanup_allows_one_new_dispatch",
            "verification_restart_admission_tests::verification_restart_admission_timeout_wait_rejects_unconfirmed_or_conflicting_custody",
        ];
        let proof = PROOF_IMPACT
            .iter()
            .find(|(key, _, _)| *key == proof_key)
            .expect("affected/release routes must require the production restart rule");
        assert!(BOUND_FILES.contains(&proof.1.path));
        assert!(proof.2.iter().all(|path| BOUND_FILES.contains(path)));
        assert!(GATES.contains(&(gate_id, &native_tests)));
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let gate = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == gate_id)
            .expect("native #34 gate registration");
        assert!(gate.get("minimumProfile").is_none());
        assert!(
            gate["impactInputs"]
                .as_array()
                .is_some_and(|paths| !paths.is_empty())
        );
        let expected_impact = proof
            .2
            .iter()
            .copied()
            .chain([proof.1.path, MANIFEST])
            .chain([
                "crates/cockpit-cli/src/dispatch/**",
                "crates/cockpit-cli/tests/support/isolated_executable_copy.rs",
                "crates/cockpit-cli/tests/support/stable_fixture_cli.rs",
                "crates/cockpit-repository/src/lifecycle/**",
                "crates/cockpit-repository/src/repository_facade/**",
                "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
            ])
            .collect::<BTreeSet<_>>();
        let reported_impact = gate["impactInputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_str().unwrap())
            .collect::<BTreeSet<_>>();
        assert_eq!(reported_impact, expected_impact);
        assert_eq!(
            gate["command"],
            json!([
                "cargo",
                "test",
                "--locked",
                "--offline",
                "-p",
                "cockpit-repository",
                "--lib",
                "--test",
                "verification_attempts",
                "verification_restart_admission"
            ])
        );
        let mut result = gate.clone();
        result["state"] = json!("passed");
        result["exitCode"] = json!(0);
        let mut receipt = json!({
            "gates":[result],
            "route":{"requiredGateIds":[gate_id]},
            "launchedGateIds":[]
        });
        assert!(passed_gate(&receipt, &manifest, gate_id).is_err());
        receipt["launchedGateIds"] = json!([gate_id]);
        assert!(passed_gate(&receipt, &manifest, gate_id).is_ok());
        let complete = native_tests
            .iter()
            .map(|name| format!("{name}: test\n"))
            .collect::<String>();
        assert!(check_inventory(gate_id, &native_tests, &complete, "").is_ok());
        assert!(check_inventory(gate_id, &native_tests, "", "").is_err());
        assert!(check_inventory(gate_id, &native_tests, &complete, &complete).is_err());
        assert!(
            check_inventory(
                gate_id,
                &native_tests,
                &format!("{}: test\n", native_tests[2]),
                ""
            )
            .is_err()
        );
    }
}

#[cfg(test)]
#[path = "cockpit_hci_formal/required_activation_publication_prefix_regression.rs"]
mod required_activation_publication_prefix_regression;

#[cfg(test)]
mod required_ordinary_finish_regression {
    use super::*;

    #[test]
    fn ordinary_finish_requires_both_same_run_native_receipts_and_commit_bound_proof_inputs() {
        let actual: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let roots = PROOF_IMPACT
            .iter()
            .map(|(_, proof, _)| proof.path.to_owned())
            .collect::<BTreeSet<_>>();
        assert!(
            validate_registration_inventory(&actual, &roots, GATES, PROOF_IMPACT, BOUND_FILES,)
                .is_ok()
        );
        let expected_inputs = ORDINARY_FINISH_PRODUCERS
            .iter()
            .copied()
            .chain([ORDINARY_FINISH_TERMINAL.path, MANIFEST])
            .chain([
                "crates/cockpit-repository/src/lifecycle/**",
                "crates/cockpit-repository/src/repository_facade/**",
                "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
                "crates/cockpit-repository/src/outcome_render/**",
            ])
            .collect::<BTreeSet<_>>();
        for (id, command) in [
            (
                ORDINARY_FINISH_GATE,
                vec![
                    "cargo",
                    "test",
                    "--locked",
                    "--offline",
                    "-p",
                    "cockpit-repository",
                    "--lib",
                    ORDINARY_FINISH_SELECTOR,
                ],
            ),
            (
                ORDINARY_FINISH_WITHDRAWAL_GATE,
                vec![
                    "cargo",
                    "test",
                    "--locked",
                    "--offline",
                    "-p",
                    "cockpit-repository",
                    "--test",
                    "task_authorization",
                    ORDINARY_FINISH_WITHDRAWAL_NATIVE,
                ],
            ),
        ] {
            let gate = actual["gates"]
                .as_array()
                .unwrap()
                .iter()
                .find(|gate| gate["id"] == id)
                .unwrap();
            assert!(gate.get("minimumProfile").is_none());
            assert!(
                gate["impactInputs"]
                    .as_array()
                    .is_some_and(|paths| !paths.is_empty())
            );
            assert_eq!(gate["command"], json!(command));
            assert_eq!(
                gate["impactInputs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|input| input.as_str().unwrap())
                    .collect::<BTreeSet<_>>(),
                expected_inputs
            );
            let (_, expected) = GATES
                .iter()
                .find(|(registered, _)| *registered == id)
                .unwrap();
            let listed = expected
                .iter()
                .map(|name| format!("{name}: test\n"))
                .collect::<String>();
            assert!(check_inventory(id, expected, &listed, "").is_ok());
            assert!(check_inventory(id, expected, "", "").is_err());
            assert!(check_inventory(id, expected, &listed, &listed).is_err());
            let mut result = gate.clone();
            result["state"] = json!("passed");
            result["exitCode"] = json!(0);
            let mut receipt = json!({
                "route": {"requiredGateIds": [id]},
                "launchedGateIds": [id],
                "gates": [result],
            });
            assert!(passed_gate(&receipt, &actual, id).is_ok());
            receipt["launchedGateIds"] = json!([]);
            assert!(passed_gate(&receipt, &actual, id).is_err());
            receipt["launchedGateIds"] = json!([id]);
            receipt["gates"][0]["command"][1] = json!("check");
            assert!(passed_gate(&receipt, &actual, id).is_err());
        }
        for input in expected_inputs
            .into_iter()
            .filter(|input| *input != MANIFEST)
        {
            let concrete = match input.strip_suffix("/**") {
                Some(family) => {
                    assert!(EXTRACTED_SOURCE_FAMILIES.contains(&family), "{family}");
                    format!("{family}/extracted.rs")
                }
                None => {
                    assert!(
                        BOUND_FILES.contains(&input) || EXTRACTED_SOURCE_FAMILIES.contains(&input),
                        "{input}"
                    );
                    input.to_owned()
                }
            };
            let paths = [concrete];
            assert!(
                selected_proofs(Route::Quality, Some(&paths))
                    .iter()
                    .any(|(key, _)| *key == "ordinaryFinishTerminal")
            );
        }
        assert!(
            selected_proofs(Route::Release, Some(&[]))
                .iter()
                .any(|(key, _)| *key == "ordinaryFinishTerminal")
        );
    }
}

#[cfg(test)]
mod required_archived_verification_derivative_regression {
    use super::*;

    #[test]
    fn current_scope_proof_keeps_exact_native_guard_and_recovery() {
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        for (id, name) in [
            (SCOPE_OLD_GREEN_GATE, SCOPE_OLD_GREEN_NATIVE),
            (SCOPE_RECOVERY_GATE, SCOPE_RECOVERY_NATIVE),
        ] {
            assert!(GATES.contains(&(id, &[name])));
            let gate = manifest["gates"]
                .as_array()
                .unwrap()
                .iter()
                .find(|gate| gate["id"] == id)
                .unwrap();
            assert!(gate.get("minimumProfile").is_none());
            assert!(
                gate["impactInputs"]
                    .as_array()
                    .is_some_and(|paths| !paths.is_empty())
            );
            let mut command = vec![
                "cargo",
                "test",
                "--locked",
                "--offline",
                "-p",
                "cockpit-cli",
                "--test",
                "committed_scope_admission",
            ];
            let mut impact = vec!["**"];
            if id == SCOPE_OLD_GREEN_GATE {
                impact.push(CURRENT_SCOPE_ADMISSION.path);
                command.extend(["--", "--exact"]);
            }
            command.push(name);
            assert_eq!(gate["impactInputs"], json!(impact));
            assert_eq!(gate["command"], json!(command));
            let listed = format!("{name}: test");
            assert!(check_inventory(id, &[name], &listed, "").is_ok());
            assert!(check_inventory(id, &[name], "", "").is_err());
            assert!(check_inventory(id, &[name], &listed, &listed).is_err());
        }
        assert!(BOUND_FILES.contains(&CURRENT_SCOPE_ADMISSION.path));
        assert!(
            CURRENT_SCOPE_PRODUCERS
                .iter()
                .all(|path| BOUND_FILES.contains(path))
        );
        for path in [
            CURRENT_SCOPE_ADMISSION.path,
            "crates/cockpit-core/src/scope_path_classification.rs",
            "crates/cockpit-repository/src/scope_observation.rs",
            "crates/cockpit-cli/tests/committed_scope_admission.rs",
        ] {
            let selected = selected_proofs(Route::Quality, Some(&[path.into()]));
            assert_eq!(
                selected.iter().map(|item| item.0).collect::<Vec<_>>(),
                if path == "crates/cockpit-cli/tests/committed_scope_admission.rs" {
                    vec![
                        "executionChecklistEffectiveScope",
                        "fileSizeExit",
                        "currentScopeAdmission",
                    ]
                } else {
                    vec!["currentScopeAdmission"]
                }
            );
        }
        assert_eq!(
            selected_proofs(Route::Quality, None).len(),
            PROOF_IMPACT.len()
        );
        assert_eq!(
            selected_proofs(Route::Release, Some(&[])).len(),
            PROOF_IMPACT.len()
        );
    }

    #[test]
    fn protected_derivative_binds_the_exact_native_gate_and_keeps_broad_routes() {
        let key = "archivedVerificationDerivative";
        let (_, proof, inputs) = PROOF_IMPACT
            .iter()
            .find(|(candidate, _, _)| *candidate == key)
            .expect("registered protected archive derivative");
        assert!(BOUND_FILES.contains(&proof.path));
        assert!(inputs.iter().all(|path| BOUND_FILES.contains(path)));

        let (gate_id, native_tests) = GATES
            .iter()
            .find(|(id, _)| *id == ARCHIVED_DERIVATIVE_GATE)
            .expect("required native gate");
        assert_eq!(*native_tests, &[ARCHIVED_DERIVATIVE_NATIVE_TEST]);
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let gate = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == *gate_id)
            .expect("exact native gate");
        assert!(gate.get("minimumProfile").is_none());
        assert!(
            gate["impactInputs"]
                .as_array()
                .is_some_and(|paths| !paths.is_empty())
        );
        assert_eq!(
            gate["command"],
            json!([
                "cargo",
                "test",
                "--locked",
                "--offline",
                "-p",
                "cockpit-cli",
                "--test",
                "lifecycle",
                ARCHIVED_DERIVATIVE_NATIVE_TEST
            ])
        );
        let expected = inputs
            .iter()
            .copied()
            .chain([proof.path, MANIFEST, "crates/cockpit-cli/src/main.rs"])
            .chain([
                "crates/cockpit-cli/src/dispatch/**",
                "crates/cockpit-cli/tests/support/pinned_fixture_cli.rs",
                "crates/cockpit-cli/tests/support/isolated_executable_copy.rs",
                "crates/cockpit-cli/tests/support/stable_fixture_cli.rs",
                "crates/cockpit-repository/src/lifecycle/**",
            ])
            .collect::<BTreeSet<_>>();
        let actual = gate["impactInputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item.as_str().unwrap())
            .collect::<BTreeSet<_>>();
        assert_eq!(actual, expected);
        let exact = format!(
            "{ARCHIVED_DERIVATIVE_NATIVE_TEST}: test
"
        );
        assert!(check_inventory(gate_id, native_tests, &exact, "").is_ok());
        assert!(check_inventory(gate_id, native_tests, "", "").is_err());
        assert!(check_inventory(gate_id, native_tests, &exact, &exact).is_err());

        let keys = |route, path: &str| {
            selected_proofs(route, Some(&[path.to_owned()]))
                .into_iter()
                .map(|(name, _)| name)
                .collect::<BTreeSet<_>>()
        };
        for path in [
            proof.path,
            "crates/cockpit-repository/src/archived_derivative_rule.rs",
        ] {
            assert_eq!(keys(Route::Quality, path), BTreeSet::from([key]));
        }
        let lifecycle = keys(Route::Quality, "crates/cockpit-repository/src/lifecycle.rs");
        for required in [
            key,
            "activationPublicationPrefix",
            "preparedStart",
            "verificationRestart",
        ] {
            assert!(lifecycle.contains(required));
        }
        let all = PROOF_IMPACT
            .iter()
            .map(|(name, _, _)| *name)
            .collect::<BTreeSet<_>>();
        assert_eq!(
            keys(Route::Quality, "crates/cockpit-cli/tests/lifecycle.rs"),
            all
        );
        assert_eq!(keys(Route::Quality, "crates/cockpit-cli/src/main.rs"), all);
        assert_eq!(keys(Route::Quality, MANIFEST), all);
        assert_eq!(keys(Route::Release, proof.path), all);
        assert!(all.contains("batchAuthorityInheritance"));
    }
}

#[cfg(test)]
mod critical_behavior_regression {
    use super::*;

    #[test]
    fn prepared_checkpoint_behavior_gate_requires_its_explicit_registered_cases() {
        let id = "ci_hci_prepared_start_cli";
        let required = named_native_gate_tests(id).unwrap();
        let broad = [
            "cargo",
            "test",
            "--locked",
            "--offline",
            "-p",
            "cockpit-cli",
            "--test",
            "governance_reachability",
        ]
        .map(str::to_owned)
        .to_vec();
        assert!(
            validate_native_gate_command(id, &broad, required).is_err(),
            "an unfiltered run must not certify the critical cases"
        );
        let mut exact = broad;
        exact.extend(["--", "--exact"].into_iter().map(str::to_owned));
        exact.extend(required.iter().map(|name| (*name).to_owned()));
        assert!(validate_native_gate_command(id, &exact, required).is_ok());
        exact.retain(|name| !name.starts_with("idle_checkpoint::"));
        assert!(validate_native_gate_command(id, &exact, required).is_err());
        let inventory = required
            .iter()
            .map(|name| format!("{name}: test\n"))
            .collect::<String>();
        assert!(check_inventory(id, required, &inventory, "").is_ok());
        let incomplete = inventory
            .lines()
            .filter(|line| !line.starts_with("idle_checkpoint::"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(check_inventory(id, required, &incomplete, "").is_err());
    }
}

#[cfg(test)]
mod required_attempt_advisory_regression {
    use super::*;

    #[test]
    fn advisory_projection_proof_requires_exact_native_checks_and_producers() {
        let key = "verificationAttemptAdvisory";
        let entry = PROOF_IMPACT.iter().find(|entry| entry.0 == key).unwrap();
        assert!(BOUND_FILES.contains(&entry.1.path));
        assert!(entry.2.iter().all(|path| BOUND_FILES.contains(path)));
        let manifest: Value =
            serde_json::from_str(include_str!("../../../repository_gate_manifest.json")).unwrap();
        let gate = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == ATTEMPT_ADVISORY_GATE)
            .unwrap();
        let native = GATES
            .iter()
            .find(|(id, _)| *id == ATTEMPT_ADVISORY_GATE)
            .unwrap()
            .1;
        assert_eq!(native, &[ATTEMPT_ADVISORY_NATIVE]);
        assert_eq!(
            gate["command"],
            json!([
                "cargo",
                "test",
                "--locked",
                "--offline",
                "-p",
                "cockpit-repository",
                "--lib",
                ATTEMPT_ADVISORY_NATIVE
            ])
        );
        let expected = entry
            .2
            .iter()
            .copied()
            .chain([entry.1.path, MANIFEST])
            .chain([
                "crates/cockpit-repository/src/lifecycle/**",
                "crates/cockpit-repository/src/repository_facade/**",
                "crates/cockpit-repository/src/lifecycle_lock_guard.rs",
                "crates/cockpit-repository/src/outcome_render/**",
            ])
            .collect::<BTreeSet<_>>();
        let actual = gate["impactInputs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|path| path.as_str().unwrap())
            .collect::<BTreeSet<_>>();
        assert_eq!(actual, expected);
        let selected = selected_proofs(Route::Quality, Some(&[entry.1.path.into()]));
        assert_eq!(
            selected.iter().map(|(key, _)| *key).collect::<Vec<_>>(),
            [key]
        );
        assert!(
            selected_proofs(Route::Release, None)
                .iter()
                .any(|(candidate, _)| *candidate == key)
        );
        let exact = format!("{ATTEMPT_ADVISORY_NATIVE}: test\n");
        assert!(check_inventory(ATTEMPT_ADVISORY_GATE, native, &exact, "").is_ok());
        assert!(check_inventory(ATTEMPT_ADVISORY_GATE, native, "", "").is_err());
        assert!(check_inventory(ATTEMPT_ADVISORY_GATE, native, &exact, &exact).is_err());
    }
}

#[path = "cockpit_hci_formal/tests_only_owner.rs"]
mod tests_only_owner;
