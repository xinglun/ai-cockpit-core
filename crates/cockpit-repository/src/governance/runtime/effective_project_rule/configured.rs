use super::{
    EffectiveProjectRule, EffectiveRuleLocator, EffectiveRuleMalformed, MAX_DRAFT_BYTES,
    PROJECT_RULE_DRAFT_PATH, decode_effective_remote_file, read_effective_project_rule,
};
use crate::governance::project_rule_draft::review_cases::ConfiguredPublicationBudget;
use crate::{LinkedAttachmentDirectory, tracked_development_base::project_checkout};
use cockpit_core::{Digest, governance::project_rule_draft::ProjectRuleDraft};
use cockpit_git::{CanonicalSshTarget, GitRepository, RemoteBranchFileUnavailable};
use cockpit_protocol::DevelopmentBaseSelection;
use std::path::Path;

mod target_rule;
use target_rule::same_configured_target;
mod push_target_rule;
use push_target_rule::{local_rule_push_target_matches, same_push_target};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfiguredRuleReviewBase {
    Current {
        oid: String,
        rules: ProjectRuleDraft,
        rules_digest: Digest,
        publication_budget: Option<ConfiguredPublicationBudget>,
    },
    NoProjectRules {
        oid: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfiguredRuleReviewError {
    Unconfigured,
    AttachmentUnverified,
    RepositoryUnavailable,
    RemoteBindingUnavailable,
    PushDestinationUnverified,
    SelectionChanged,
    BranchMissing,
    Malformed(EffectiveRuleMalformed),
    RemoteUnavailable(RemoteBranchFileUnavailable),
}

pub(crate) struct ConfiguredRuleTransport {
    pub repository_id: String,
    pub endpoint: Digest,
    pub remote: String,
    pub full_ref: String,
    pub url: String,
}

pub fn read_configured_rule_review_base(
    checkout: &Path,
) -> Result<ConfiguredRuleReviewBase, ConfiguredRuleReviewError> {
    observe_configured_rule_review_base(checkout).map(|(base, _)| base)
}

pub(crate) fn observe_configured_rule_review_base(
    checkout: &Path,
) -> Result<(ConfiguredRuleReviewBase, Digest), ConfiguredRuleReviewError> {
    observe_configured_rule_base_for(checkout, false, SupportedTransport::ExistingReads)
        .map(|(base, target)| (base, target.endpoint))
}

pub(crate) fn observe_configured_object_rules(
    checkout: &Path,
    repository: &Digest,
) -> Result<(ConfiguredRuleReviewBase, ConfiguredRuleTransport), ConfiguredRuleReviewError> {
    let (base, target) =
        observe_configured_rule_base_for(checkout, false, SupportedTransport::ExistingReads)?;
    if target.repository_id != repository.as_str() {
        return Err(ConfiguredRuleReviewError::SelectionChanged);
    }
    Ok((base, target))
}

pub(crate) fn observe_configured_object_rule_endpoint(
    checkout: &Path,
    repository: &Digest,
) -> Result<Digest, ConfiguredRuleReviewError> {
    use ConfiguredRuleReviewError as Error;
    let primary = project_checkout(checkout).map_err(|_| Error::RepositoryUnavailable)?;
    let attachment =
        LinkedAttachmentDirectory::open(&primary).map_err(|_| Error::AttachmentUnverified)?;
    let selected = read_selection(&attachment)?;
    if selected.repository_id != repository.as_str() {
        return Err(Error::SelectionChanged);
    }
    let git = GitRepository::discover(&primary).map_err(|_| Error::RepositoryUnavailable)?;
    let url = git
        .unique_fetch_remote_url(&selected.branch_selection.remote)
        .ok_or(Error::RemoteBindingUnavailable)?;
    let branch = format!("refs/heads/{}", selected.branch_selection.branch);
    configured_endpoint_digest(&selected, &branch, &url)
}

pub(crate) fn observe_configured_rule_transport(
    checkout: &Path,
) -> Result<(ConfiguredRuleReviewBase, ConfiguredRuleTransport), ConfiguredRuleReviewError> {
    observe_configured_rule_base_for(checkout, true, SupportedTransport::ExistingReads)
}

pub(crate) fn observe_configured_local_rule_transport(
    checkout: &Path,
) -> Result<(ConfiguredRuleReviewBase, ConfiguredRuleTransport), ConfiguredRuleReviewError> {
    observe_configured_rule_base_for(checkout, true, SupportedTransport::LocalOnly)
}

pub(crate) fn observe_configured_ordinary_rule_transport(
    checkout: &Path,
) -> Result<(ConfiguredRuleReviewBase, ConfiguredRuleTransport), ConfiguredRuleReviewError> {
    observe_configured_rule_base_for(checkout, true, SupportedTransport::LocalOrSsh)
}

enum SupportedTransport {
    ExistingReads,
    LocalOnly,
    LocalOrSsh,
}

fn observe_configured_rule_base_for(
    checkout: &Path,
    verify_push_target: bool,
    support: SupportedTransport,
) -> Result<(ConfiguredRuleReviewBase, ConfiguredRuleTransport), ConfiguredRuleReviewError> {
    use ConfiguredRuleReviewError as Error;
    let primary = project_checkout(checkout).map_err(|_| Error::RepositoryUnavailable)?;
    let attachment =
        LinkedAttachmentDirectory::open(&primary).map_err(|_| Error::AttachmentUnverified)?;
    let selected = read_selection(&attachment)?;
    let git = GitRepository::discover(&primary).map_err(|_| Error::RepositoryUnavailable)?;
    let url = git
        .unique_fetch_remote_url(&selected.branch_selection.remote)
        .ok_or(Error::RemoteBindingUnavailable)?;
    let ssh_target = CanonicalSshTarget::parse(&url);
    if !matches!(support, SupportedTransport::ExistingReads)
        && (ssh_target.is_none() || matches!(support, SupportedTransport::LocalOnly))
    {
        let path = Path::new(&url);
        if !path.is_absolute() || path.canonicalize().ok().as_deref() != Some(path) {
            return Err(Error::RemoteBindingUnavailable);
        }
    }
    let push_matches = || match &ssh_target {
        Some(target) => {
            git.configured_ssh_target_matches(&selected.branch_selection.remote, target)
        }
        None => {
            local_rule_push_target_matches!(
                git.unique_push_remote_url(&selected.branch_selection.remote)
                    .as_deref(),
                url.as_str()
            )
        }
    };
    let initial_push_matches = !verify_push_target || push_matches();
    if !initial_push_matches {
        return Err(Error::PushDestinationUnverified);
    }
    let branch = format!("refs/heads/{}", selected.branch_selection.branch);
    let read = if let Some(target) = &ssh_target {
        decode_effective_remote_file(git.read_bound_configured_ssh_branch_file(
            &selected.branch_selection.remote,
            target,
            &branch,
            PROJECT_RULE_DRAFT_PATH,
            MAX_DRAFT_BYTES,
        ))
    } else {
        read_effective_project_rule(
            &git,
            &EffectiveRuleLocator {
                remote: &selected.branch_selection.remote,
                bound_fetch_url: &url,
                full_ref: &branch,
            },
        )
    };
    if !same_configured_target!(
        read_selection(&attachment).as_ref() => Ok(&selected),
        project_checkout(checkout).ok().as_deref() => Some(primary.as_path()),
        git.unique_fetch_remote_url(&selected.branch_selection.remote)
            .as_deref()
            => Some(url.as_str())
    ) {
        return Err(Error::SelectionChanged);
    }
    if verify_push_target && !same_push_target!(initial_push_matches, push_matches()) {
        return Err(Error::PushDestinationUnverified);
    }
    let endpoint = configured_endpoint_digest(&selected, &branch, &url)?;
    let base = match read {
        EffectiveProjectRule::Current {
            commit_oid,
            rule_digest,
            rules,
            publication_budget,
        } => Ok(ConfiguredRuleReviewBase::Current {
            oid: commit_oid,
            rules,
            rules_digest: rule_digest,
            publication_budget,
        }),
        EffectiveProjectRule::MissingFile { commit_oid } => {
            Ok(ConfiguredRuleReviewBase::NoProjectRules { oid: commit_oid })
        }
        EffectiveProjectRule::MissingBranch => Err(Error::BranchMissing),
        EffectiveProjectRule::Malformed { reason, .. } => Err(Error::Malformed(reason)),
        EffectiveProjectRule::Unavailable(reason) => Err(Error::RemoteUnavailable(reason)),
    }?;
    Ok((
        base,
        ConfiguredRuleTransport {
            repository_id: selected.repository_id,
            endpoint,
            remote: selected.branch_selection.remote,
            full_ref: branch,
            url,
        },
    ))
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ConfiguredProjectSelection {
    repository_id: String,
    branch_selection: DevelopmentBaseSelection,
}

fn configured_endpoint_digest(
    selected: &ConfiguredProjectSelection,
    branch: &str,
    url: &str,
) -> Result<Digest, ConfiguredRuleReviewError> {
    serde_json::to_vec(&(
        "cockpit-configured-rule-endpoint-v1",
        &selected.repository_id,
        &selected.branch_selection.remote,
        branch,
        url,
    ))
    .map(|bytes| Digest::sha256_bytes(&bytes))
    .map_err(|_| ConfiguredRuleReviewError::RemoteBindingUnavailable)
}

fn read_selection(
    attachment: &LinkedAttachmentDirectory,
) -> Result<ConfiguredProjectSelection, ConfiguredRuleReviewError> {
    use ConfiguredRuleReviewError as Error;
    attachment
        .binding(false)
        .map_err(|_| Error::AttachmentUnverified)?
        .and_then(|(config, _)| {
            Some(ConfiguredProjectSelection {
                repository_id: config.repository_id,
                branch_selection: config.development_base?,
            })
        })
        .ok_or(Error::Unconfigured)
}
