use super::rule::exact_rule_runtime_record;
use super::{RulePrecommitObservation, RulePublicationRequest, parse_project_rule_draft};
use cockpit_core::Digest;
use cockpit_core::governance::governance_rule_change::{
    RuleAuthorityVersion, RuleChangeBinding, RuleChangeBlock,
};
use serde::{Deserialize, Serialize};

const RECORD_VERSION: u32 = 1;
const MAX_RECORD_BYTES: usize = 4 * 1024;

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RuntimeRuleRecord {
    version: u32,
    operation: Digest,
    endpoint: Digest,
    previous_rule_revision: Option<Digest>,
    product_policy: Digest,
    authority_epoch: u64,
    authority_snapshot: Digest,
    candidate: Digest,
    review: Digest,
}

impl RuntimeRuleRecord {
    pub fn prepare(
        operation: &Digest,
        request: &RulePublicationRequest<'_>,
        observed: &RulePrecommitObservation,
        current: &RulePrecommitObservation,
    ) -> Result<Self, RuleChangeBlock> {
        if request.check_bytes()? != *operation || parse_project_rule_draft(request.rules).is_err()
        {
            return Err(RuleChangeBlock::CandidateChanged);
        }
        if request.review_digest != &observed.review_digest
            || request.review_digest != &current.review_digest
        {
            return Err(RuleChangeBlock::ReviewChanged);
        }
        request
            .reviewed
            .check_current_write_facts(&observed.facts)?;
        request.reviewed.check_current_write_facts(&current.facts)?;
        let reviewed = request.reviewed;
        let record = Self {
            version: RECORD_VERSION,
            operation: operation.clone(),
            endpoint: reviewed.endpoint.clone(),
            previous_rule_revision: reviewed.parent.clone(),
            product_policy: reviewed.product_policy.clone(),
            authority_epoch: reviewed.authority.epoch,
            authority_snapshot: reviewed.authority.snapshot.clone(),
            candidate: reviewed.candidate.clone(),
            review: request.review_digest.clone(),
        };
        if record.reviewed_binding().is_none() {
            return Err(RuleChangeBlock::EvidenceUnverified);
        }
        Ok(record)
    }

    pub fn encode(&self) -> Result<Vec<u8>, serde_json::Error> {
        serde_json::to_vec(self)
    }

    pub fn decode_bound(record: &[u8], rules: &[u8], operation: &Digest) -> Option<Self> {
        if record.len() > MAX_RECORD_BYTES {
            return None;
        }
        let value: Self = serde_json::from_slice(record).ok()?;
        if value.authority_epoch == 0 || parse_project_rule_draft(rules).is_err() {
            return None;
        }
        let reviewed = value.reviewed_binding()?;
        let request = RulePublicationRequest {
            reviewed: &reviewed,
            review_digest: &value.review,
            rules,
        };
        if !exact_rule_runtime_record!(
            value.version,
            RECORD_VERSION,
            &value.operation,
            operation,
            &request.check_bytes().ok()?
        ) {
            return None;
        }
        Some(value)
    }

    fn reviewed_binding(&self) -> Option<RuleChangeBinding> {
        let checked = |digest: &Digest| digest.as_str().parse::<Digest>().ok();
        for digest in [&self.operation, &self.review] {
            checked(digest)?;
        }
        let parent = match &self.previous_rule_revision {
            Some(previous) => Some(checked(previous)?),
            None => None,
        };
        Some(RuleChangeBinding {
            endpoint: checked(&self.endpoint)?,
            parent,
            product_policy: checked(&self.product_policy)?,
            candidate: checked(&self.candidate)?,
            authority: RuleAuthorityVersion {
                epoch: self.authority_epoch,
                snapshot: checked(&self.authority_snapshot)?,
            },
        })
    }
}
