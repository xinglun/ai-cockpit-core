use crate::governance::project_rule_draft::PROJECT_RULE_DRAFT_PATH;
use cockpit_core::{Digest, governance::governance_rule_change::RuleChangeBinding};
use cockpit_verification::gate_plan::GatePlan;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManagedRuleReviewBinding {
    pub repository_id: Digest,
    pub contract_digest: Digest,
    pub staged_tree: Digest,
    pub tested_revision: String,
    pub review_base_revision: String,
    pub effective_remote_tip: String,
    pub effective_rule_digest: Option<Digest>,
    pub rule: RuleChangeBinding,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ManagedRuleReviewMismatch {
    Repository,
    Contract,
    StagedTree,
    CandidateRevision,
    ReviewBase,
    EffectiveRemote,
    Rule,
    GatePlan,
}

impl ManagedRuleReviewBinding {
    pub fn check_inputs(
        &self,
        current: &Self,
        source_rule: &[u8],
        reviewed_plan: &Digest,
        gate_plan: &GatePlan,
    ) -> Result<(), ManagedRuleReviewMismatch> {
        use ManagedRuleReviewMismatch::*;
        if self.repository_id != current.repository_id {
            return Err(Repository);
        }
        if self.contract_digest != current.contract_digest {
            return Err(Contract);
        }
        if self.staged_tree != current.staged_tree {
            return Err(StagedTree);
        }
        if self.tested_revision != current.tested_revision || !is_git_oid(&current.tested_revision)
        {
            return Err(CandidateRevision);
        }
        if self.review_base_revision != current.review_base_revision
            || !is_git_oid(&current.review_base_revision)
        {
            return Err(ReviewBase);
        }
        if self.effective_remote_tip != current.effective_remote_tip
            || self.effective_rule_digest != current.effective_rule_digest
            || !is_git_oid(&current.effective_remote_tip)
        {
            return Err(EffectiveRemote);
        }
        if self.rule != current.rule || current.rule.candidate != Digest::sha256_bytes(source_rule)
        {
            return Err(Rule);
        }
        if gate_plan.receipt_digest != reviewed_plan.as_str()
            || gate_plan.validate_receipt_digest().is_err()
            || gate_plan.head_revision != current.tested_revision
            || gate_plan.base_revision != current.review_base_revision
            || gate_plan.contract_digest.as_deref() != Some(current.contract_digest.as_str())
            || gate_plan.contract_path.is_none()
            || !gate_plan
                .changed_paths
                .iter()
                .any(|path| path == PROJECT_RULE_DRAFT_PATH)
            || MANAGED_RULE_REVIEW_NATIVE_IDS.iter().any(|required| {
                gate_plan
                    .required_gate_ids
                    .iter()
                    .filter(|id| id.as_str() == *required)
                    .count()
                    != 1
                    || gate_plan
                        .execution_order
                        .iter()
                        .filter(|id| id.as_str() == *required)
                        .count()
                        != 1
            })
        {
            return Err(GatePlan);
        }
        Ok(())
    }
}

fn is_git_oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub const MANAGED_RULE_REVIEW_NATIVE_IDS: &[&str] = &[
    "ci_governance_effective_project_rule",
    "ci_governance_ordinary_git_rule_publication",
    "ci_governance_rule_write_binding",
];

pub const MANAGED_RULE_REVIEW_PROOF_IDS: &[&str] = &[
    "governanceRuleWrite",
    "ruleAuthorityLineage",
    "ordinaryGitRuleSubmission",
    "remoteRuleTip",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeReviewResult {
    ExecutedSuccessfully,
    Failed,
    NotExecuted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormalReviewResult {
    VerifiedWithExpectedNegative,
    Failed,
    Incomplete,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IncompleteManagedReviewEvidence {
    Native(&'static str),
    Formal(&'static str),
}

pub fn check_review_evidence_coverage(
    native: &[(&str, NativeReviewResult)],
    formal: &[(&str, FormalReviewResult)],
) -> Result<(), IncompleteManagedReviewEvidence> {
    for id in MANAGED_RULE_REVIEW_NATIVE_IDS {
        if !sole_matching(native, id, NativeReviewResult::ExecutedSuccessfully) {
            return Err(IncompleteManagedReviewEvidence::Native(id));
        }
    }
    for id in MANAGED_RULE_REVIEW_PROOF_IDS {
        if !sole_matching(formal, id, FormalReviewResult::VerifiedWithExpectedNegative) {
            return Err(IncompleteManagedReviewEvidence::Formal(id));
        }
    }
    Ok(())
}

fn sole_matching<T: Copy + Eq>(items: &[(&str, T)], id: &str, required: T) -> bool {
    let mut found = items.iter().filter(|(actual, _)| *actual == id);
    found.next().is_some_and(|(_, result)| *result == required) && found.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_core::governance::governance_rule_change::RuleAuthorityVersion;
    use cockpit_verification::gate_plan::{
        GatePlanInput, REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest, plan_gate_route,
    };

    const RULES: &[u8] = b"schema_version = 1\nrules = []\n";

    fn digest(label: &str) -> Digest {
        Digest::sha256_bytes(label.as_bytes())
    }

    fn binding() -> ManagedRuleReviewBinding {
        ManagedRuleReviewBinding {
            repository_id: digest("repo"),
            contract_digest: digest("contract"),
            staged_tree: digest("exact staged tree"),
            tested_revision: "1".repeat(40),
            review_base_revision: "2".repeat(40),
            effective_remote_tip: "3".repeat(40),
            effective_rule_digest: None,
            rule: RuleChangeBinding {
                endpoint: digest("configured endpoint"),
                parent: Some(digest("effective parent")),
                product_policy: digest("product policy"),
                candidate: Digest::sha256_bytes(RULES),
                authority: RuleAuthorityVersion {
                    epoch: 1,
                    snapshot: digest("authority"),
                },
            },
        }
    }

    fn actual_plan(binding: &ManagedRuleReviewBinding, paths: &[&str]) -> GatePlan {
        let bytes = REGISTERED_REPOSITORY_GATE_MANIFEST;
        plan_gate_route(
            &load_manifest(bytes).unwrap(),
            &GatePlanInput {
                base_revision: binding.review_base_revision.clone(),
                head_revision: binding.tested_revision.clone(),
                stage: "pre_ci".into(),
                risk: "normal".into(),
                changed_paths: paths.iter().map(|path| (*path).into()).collect(),
                manifest_digest: Digest::sha256_bytes(bytes).to_string(),
                contract_path: Some(".ai/work-items/active/WI-V5.contract.json".into()),
                contract_digest: Some(binding.contract_digest.to_string()),
                ..Default::default()
            },
        )
        .unwrap()
    }

    #[test]
    fn ordinary_impact_keeps_rules_review_required_and_unrelated_docs_narrow() {
        use cockpit_verification::incremental_impact::{
            ChangeKind, ChangedPath, select_manifest_development_gates,
        };
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let required = actual_plan(&binding(), &[PROJECT_RULE_DRAFT_PATH]).required_gate_ids;
        let selects = |path: &str, release| {
            let source = [ChangedPath {
                path: path.into(),
                kind: ChangeKind::Modified,
            }];
            let result = select_manifest_development_gates(&manifest, &required, &source, release);
            MANAGED_RULE_REVIEW_NATIVE_IDS
                .iter()
                .map(|id| result.gate_ids.iter().any(|selected| selected == id))
                .collect::<Vec<_>>()
        };
        assert_eq!(selects(PROJECT_RULE_DRAFT_PATH, false), vec![true; 3]);
        assert_eq!(
            selects("docs/reference/parallel-work-items.md", false),
            vec![false; 3]
        );
        assert_eq!(
            selects("docs/reference/parallel-work-items.md", true),
            vec![true; 3]
        );
    }

    #[test]
    fn exact_review_inputs_use_the_current_contract_and_canonical_gate_plan() {
        use ManagedRuleReviewMismatch::*;
        let binding = binding();
        let plan = actual_plan(&binding, &[".ai/governance/rules.toml"]);
        let unrelated_path = "docs/reference/parallel-work-items.md";
        let unrelated = actual_plan(&binding, &[unrelated_path]);
        let unrelated_digest = unrelated.receipt_digest.parse().unwrap();
        assert_eq!(
            binding.check_inputs(&binding, RULES, &unrelated_digest, &unrelated),
            Err(GatePlan)
        );
        let plan_digest = plan.receipt_digest.parse().unwrap();
        assert!(
            binding
                .check_inputs(&binding, RULES, &plan_digest, &plan)
                .is_ok()
        );
        let mut altered = binding.clone();
        altered.contract_digest = digest("other contract");
        assert_eq!(
            binding.check_inputs(&altered, RULES, &plan_digest, &plan),
            Err(Contract)
        );
        let mut altered = binding.clone();
        altered.staged_tree = digest("second staged tree");
        assert_eq!(
            binding.check_inputs(&altered, RULES, &plan_digest, &plan),
            Err(StagedTree)
        );
        let mut altered = binding.clone();
        altered.effective_remote_tip = "4".repeat(40);
        assert_eq!(
            binding.check_inputs(&altered, RULES, &plan_digest, &plan),
            Err(EffectiveRemote)
        );
        assert_eq!(
            binding.check_inputs(&binding, b"other rules", &plan_digest, &plan),
            Err(Rule)
        );
        let mut forged = plan;
        forged.required_gate_ids.clear();
        assert_eq!(
            binding.check_inputs(&binding, RULES, &plan_digest, &forged),
            Err(GatePlan)
        );
    }

    #[test]
    fn omitted_skipped_failed_or_duplicate_results_cannot_supply_coverage() {
        use FormalReviewResult as F;
        use NativeReviewResult as N;
        let native = MANAGED_RULE_REVIEW_NATIVE_IDS
            .iter()
            .map(|&id| (id, N::ExecutedSuccessfully))
            .collect::<Vec<_>>();
        let formal = MANAGED_RULE_REVIEW_PROOF_IDS
            .iter()
            .map(|&id| (id, F::VerifiedWithExpectedNegative))
            .collect::<Vec<_>>();
        assert!(check_review_evidence_coverage(&native, &formal).is_ok());
        for (index, &id) in MANAGED_RULE_REVIEW_NATIVE_IDS.iter().enumerate() {
            let mut missing = native.clone();
            missing.remove(index);
            assert_eq!(
                check_review_evidence_coverage(&missing, &formal),
                Err(IncompleteManagedReviewEvidence::Native(id))
            );
            for invalid in [N::Failed, N::NotExecuted] {
                let mut changed = native.clone();
                changed[index].1 = invalid;
                assert_eq!(
                    check_review_evidence_coverage(&changed, &formal),
                    Err(IncompleteManagedReviewEvidence::Native(id))
                );
            }
        }
        for (index, &id) in MANAGED_RULE_REVIEW_PROOF_IDS.iter().enumerate() {
            let mut partial = formal.clone();
            partial[index].1 = F::Incomplete;
            assert_eq!(
                check_review_evidence_coverage(&native, &partial),
                Err(IncompleteManagedReviewEvidence::Formal(id))
            );
            let mut duplicate = formal.clone();
            duplicate.push(formal[index]);
            assert_eq!(
                check_review_evidence_coverage(&native, &duplicate),
                Err(IncompleteManagedReviewEvidence::Formal(id))
            );
        }
    }
}
