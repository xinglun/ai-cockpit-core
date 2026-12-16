use super::{
    ConfiguredRuleReviewError, DeclaredRuleReviewError, PROJECT_RULE_DRAFT_PATH,
    prepare_rule_review,
};
use crate::governance::effective_project_rule::observe_configured_rule_transport;
use crate::{ObserverError, read_contract_document, repository_id, validate_work_item_id};
use cockpit_core::Digest;
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManagedRuleDestinationObservation {
    repository_id: Digest,
    work_item: String,
    contract: Digest,
    endpoint: Digest,
    reference: Digest,
    observed_parent: String,
    staged_rule: Digest,
}

impl ManagedRuleDestinationObservation {
    pub fn repository_id(&self) -> &Digest {
        &self.repository_id
    }
    pub fn work_item(&self) -> &str {
        &self.work_item
    }
    pub fn contract(&self) -> &Digest {
        &self.contract
    }
    pub fn reference_digest(&self) -> &Digest {
        &self.reference
    }
    pub fn endpoint(&self) -> &Digest {
        &self.endpoint
    }
    pub fn observed_parent(&self) -> &str {
        &self.observed_parent
    }
    pub fn staged_rule(&self) -> &Digest {
        &self.staged_rule
    }
}

pub fn observe_managed_rule_pre_push_destination(
    root: &Path,
    work_item: &str,
) -> Result<Option<ManagedRuleDestinationObservation>, ObserverError> {
    validate_work_item_id(work_item)?;
    let path = root.join(format!(".ai/work-items/active/{work_item}.contract.json"));
    let document = read_contract_document(&path)?;
    let scope = &document.contract.scope;
    if !scope.iter().any(|item| item == PROJECT_RULE_DRAFT_PATH) {
        return Ok(None);
    }
    let repo = repository_id(root);
    let state = |code: &str| ObserverError::State {
        path: root.join(PROJECT_RULE_DRAFT_PATH),
        message: code.to_owned(),
    };
    if document.contract.work_item_id != work_item
        || document.contract.repository_id != repo.as_str()
    {
        return Err(state(
            "managed_rule_destination_subject_changed: Work Item binding differs",
        ));
    }
    let mut reference = None;
    let reviewed = prepare_rule_review(
        root,
        scope,
        &document.contract.out_of_scope,
        |checkout| {
            let (base, target) = observe_configured_rule_transport(checkout)?;
            reference = Some(Digest::sha256_bytes(target.full_ref.as_bytes()));
            Ok((base, target.endpoint))
        },
    )
    .map_err(|error| match error {
        DeclaredRuleReviewError::EffectiveBaseUnavailable(ConfiguredRuleReviewError::PushDestinationUnverified) =>
            state("managed_rule_destination_unverified: configured remote does not have one matching fetch and push destination"),
        DeclaredRuleReviewError::EffectiveParentChanged =>
            state("managed_rule_destination_base_changed: live configured branch advanced; refresh the Work Item"),
        _ => state("managed_rule_destination_unverified: exact staged rules or configured branch could not be observed"),
    })?;
    let Some(reviewed) = reviewed else {
        return Ok(None);
    };
    let current = read_contract_document(&path)?;
    if current.file_digest != document.file_digest
        || current.digest != document.digest
        || current.contract.base_revision != reviewed.effective_tip()
        || repository_id(root) != repo
    {
        return Err(state(
            "managed_rule_destination_subject_changed: current Work Item no longer matches the observation",
        ));
    }
    Ok(Some(ManagedRuleDestinationObservation {
        repository_id: repo,
        work_item: work_item.to_owned(),
        contract: document.file_digest,
        observed_parent: reviewed.effective_tip().to_owned(),
        staged_rule: reviewed.rule_digest().clone(),
        endpoint: reviewed.endpoint,
        reference: reference.ok_or_else(|| {
            state("managed_rule_destination_unverified: configured branch identity unavailable")
        })?,
    }))
}
