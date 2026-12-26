use super::{
    local_git_file_identity, refusal, validate_before_edit_checkpoint,
    validate_staged_candidate_holding,
};
use crate::governance::declared_rule_review::QualifiedConfiguredRuleCandidate;
use crate::governance::rule_approval::RuleChangePermit;
use crate::{ObserverError, contract_digest, read_contract, read_json};
use cockpit_core::Digest;
use cockpit_git::{
    GitError, GitRepository, LocalCandidateCommit, LocalCandidateReservation,
    LocalConfiguredRuleFreeze,
};
use cockpit_protocol::RuntimeContext;
use std::path::Path;

pub(crate) fn freeze_qualified_project_rule(
    root: &Path,
    work_item: &str,
    runtime: &RuntimeContext,
    qualified: &QualifiedConfiguredRuleCandidate<'_>,
    permit: &RuleChangePermit,
    exact_scope_current: impl Fn() -> bool,
) -> Result<LocalCandidateCommit, ObserverError> {
    crate::validate_work_item_id(work_item)?;
    let root = std::fs::canonicalize(root).map_err(|error| refusal(root, error.to_string()))?;
    let _lock = crate::lifecycle_lock_guard::acquire(&root, work_item)?;
    if !permit.covers(
        qualified.endpoint_digest(),
        qualified.reference_digest(),
        qualified.prior_tip(),
        qualified.candidate_bytes(),
    ) {
        return Err(refusal(&root, "rule change approval covers another change"));
    }
    if !exact_scope_current() {
        return Err(refusal(
            &root,
            "configured rule submission scope is no longer active",
        ));
    }
    let active = root.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item}.contract.json"));
    let summary_path = active.join(format!("{work_item}.summary.json"));
    let contract = read_contract(&contract_path)?;
    let contract_digest = contract_digest(&contract_path)?;
    let summary = read_json(&summary_path)?;
    validate_before_edit_checkpoint(&root, &contract, &contract_digest, &summary)?;
    let git = GitRepository::discover(&root).map_err(|error| refusal(&root, error.to_string()))?;
    let staged = git
        .local_configured_rule_candidate()
        .map_err(|error| refusal(&root, error.to_string()))?;
    let observed = staged.observed();
    if !qualified.matches_local_checkout(&contract_digest, observed, runtime) {
        return Err(refusal(
            &root,
            "linked staged rules do not match the checked v2 candidate",
        ));
    }
    validate_staged_candidate_holding(
        &root,
        &contract,
        &contract_digest,
        &summary,
        runtime,
        &git,
        observed,
    )?;
    let primary = crate::tracked_development_base::project_checkout(&root)?;
    let identity = git
        .local_candidate_identity(&observed.topology)
        .map_err(|error| refusal(&root, error.to_string()))?;
    let directory = cap_std::fs::Dir::open_ambient_dir(
        &observed.topology.git_dir,
        cap_std::ambient_authority(),
    )
    .map_err(|error| refusal(&root, error.to_string()))?;
    let gate = qualified.gate_digest();
    let key: &str = gate
        .as_str()
        .strip_prefix("sha256:")
        .ok_or_else(|| refusal(&root, "invalid configured rule gate binding"))?;
    let marker = format!("cockpit-configured-rule-candidate-{key}.json");
    let message = format!("AI Cockpit reviewed project rule\n\nGate: {gate}");
    let path = observed.topology.git_dir.join(&marker);
    git.freeze_local_configured_rule(
        LocalConfiguredRuleFreeze {
            candidate: &staged,
            identity: &identity,
            primary: &primary,
            commit_message: &message,
        },
        LocalCandidateReservation {
            plan_digest: gate.as_str(),
            file_identity: local_git_file_identity,
        },
        |revision, tree| {
            if !exact_scope_current() || tree != qualified.private_revision().tree_oid() {
                return Err(GitError::Command(
                    "configured rule scope or checked tree changed".into(),
                ));
            }
            let receipt = serde_json::to_vec(&(
                "configured-project-rule-prepared-v2",
                gate,
                qualified.candidate_bytes(),
                Digest::sha256_bytes(revision.as_bytes()),
                revision,
                tree,
            ))
            .map_err(|error| GitError::Command(error.to_string()))?;
            crate::evidence_store::write_cap_immutable(&directory, &marker, &path, &receipt)
                .map_err(|error| GitError::Command(error.to_string()))?;
            Ok(())
        },
    )
    .map_err(|error| refusal(&root, error.to_string()))
}
