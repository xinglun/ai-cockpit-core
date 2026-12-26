use crate::governance::project_rule_draft::{
    MAX_DRAFT_BYTES, PROJECT_RULE_DRAFT_PATH, ProjectRuleDraftError, parse_project_rule_draft,
    review_cases::{ConfiguredPublicationBudget, ProjectRuleReviewCases},
};
use cockpit_core::{Digest, governance::project_rule_draft::ProjectRuleDraft};
use cockpit_git::{
    GitRepository, RemoteBranchFile, RemoteBranchFileInvalid, RemoteBranchFileUnavailable,
};

pub struct EffectiveRuleLocator<'a> {
    pub remote: &'a str,
    pub bound_fetch_url: &'a str,
    pub full_ref: &'a str,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EffectiveProjectRule {
    Current {
        commit_oid: String,
        rule_digest: Digest,
        rules: ProjectRuleDraft,
        publication_budget: Option<ConfiguredPublicationBudget>,
    },
    MissingBranch,
    MissingFile {
        commit_oid: String,
    },
    Malformed {
        commit_oid: String,
        reason: EffectiveRuleMalformed,
    },
    Unavailable(RemoteBranchFileUnavailable),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum EffectiveRuleMalformed {
    NotRegular,
    Draft(ProjectRuleDraftError),
}

pub fn read_effective_project_rule(
    git: &GitRepository,
    locator: &EffectiveRuleLocator<'_>,
) -> EffectiveProjectRule {
    decode_effective_remote_file(git.read_bound_remote_branch_file(
        locator.remote,
        locator.bound_fetch_url,
        locator.full_ref,
        PROJECT_RULE_DRAFT_PATH,
        MAX_DRAFT_BYTES,
    ))
}

fn decode_effective_remote_file(file: RemoteBranchFile) -> EffectiveProjectRule {
    match file {
        RemoteBranchFile::Present { tip, bytes } => match parse_project_rule_draft(&bytes) {
            Ok(rules) => observed_rules(tip, &bytes, rules, None),
            Err(legacy_error) => match ProjectRuleReviewCases::parse_exact_candidate(&bytes) {
                Ok(review) => observed_rules(
                    tip,
                    &bytes,
                    review.rules().clone(),
                    review.publication_budget().cloned(),
                ),
                Err(_) => EffectiveProjectRule::Malformed {
                    commit_oid: tip,
                    reason: EffectiveRuleMalformed::Draft(legacy_error),
                },
            },
        },
        RemoteBranchFile::MissingBranch => EffectiveProjectRule::MissingBranch,
        RemoteBranchFile::MissingFile { tip } => {
            EffectiveProjectRule::MissingFile { commit_oid: tip }
        }
        RemoteBranchFile::InvalidFile { tip, reason } => EffectiveProjectRule::Malformed {
            commit_oid: tip,
            reason: match reason {
                RemoteBranchFileInvalid::NotRegular => EffectiveRuleMalformed::NotRegular,
                RemoteBranchFileInvalid::TooLarge => {
                    EffectiveRuleMalformed::Draft(ProjectRuleDraftError::TooLarge {
                        limit: MAX_DRAFT_BYTES,
                    })
                }
            },
        },
        RemoteBranchFile::Unavailable(reason) => EffectiveProjectRule::Unavailable(reason),
    }
}

fn observed_rules(
    tip: String,
    bytes: &[u8],
    rules: ProjectRuleDraft,
    publication_budget: Option<ConfiguredPublicationBudget>,
) -> EffectiveProjectRule {
    EffectiveProjectRule::Current {
        commit_oid: tip,
        rule_digest: Digest::sha256_bytes(bytes),
        rules,
        publication_budget,
    }
}

mod configured;
pub use configured::{
    ConfiguredRuleReviewBase, ConfiguredRuleReviewError, read_configured_rule_review_base,
};

pub(crate) use configured::{
    ConfiguredRuleTransport, observe_configured_local_rule_transport,
    observe_configured_object_rule_endpoint, observe_configured_object_rules,
    observe_configured_ordinary_rule_transport, observe_configured_rule_review_base,
    observe_configured_rule_transport,
};
