use crate::{
    AttachedCheckoutIdentity, LinkedAttachmentDirectory, ObserverError,
    governance::project_rule_draft::MAX_DRAFT_BYTES,
    governance::runtime::effective_project_rule::{
        ConfiguredRuleReviewBase, ConfiguredRuleReviewError,
        observe_configured_object_rule_endpoint, observe_configured_object_rules,
    },
    observe_attached_checkout_identity,
};
use cockpit_core::Digest;
use std::{
    io::ErrorKind,
    path::Path,
    sync::{Mutex, RwLock, RwLockReadGuard},
};

mod selection_rule;
use selection_rule::select_synced_object_policy;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfiguredObjectPolicySyncError {
    AttachmentUnverified,
    ConfiguredRuleUnavailable(ConfiguredRuleReviewError),
    EndpointChanged,
    StateUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalObjectRuleConsistency {
    MatchesSynced,
    DivergedFromSync,
    Unavailable,
}

pub struct ConfiguredObjectPolicySession {
    mount: AttachedCheckoutIdentity,
    refresh: Mutex<()>,
    synced: RwLock<Synced>,
}

struct Synced {
    base: ConfiguredRuleReviewBase,
    endpoint: Digest,
    identity: Digest,
    reference: String,
}

pub(super) struct LocalPolicyObservation<'a> {
    state: RwLockReadGuard<'a, Synced>,
    local_rule_consistency: LocalObjectRuleConsistency,
}

impl LocalPolicyObservation<'_> {
    pub(super) fn base(&self) -> &ConfiguredRuleReviewBase {
        &self.state.base
    }

    pub(super) fn identity(&self) -> &Digest {
        &self.state.identity
    }

    pub(super) fn matches_configured_publication(
        &self,
        target: &cockpit_protocol::TaskAuthorizationTarget,
    ) -> bool {
        target.provider == "git"
            && target.repository == self.state.endpoint.as_str()
            && target.base_branch == self.state.reference
    }

    pub(super) fn local_rule_consistency(&self) -> LocalObjectRuleConsistency {
        self.local_rule_consistency
    }
}

impl ConfiguredObjectPolicySession {
    pub fn synchronize(
        checkout: &Path,
        repository: &Digest,
    ) -> Result<Self, ConfiguredObjectPolicySyncError> {
        let mount = observe_attached_checkout_identity(checkout, repository)
            .map_err(|_| ConfiguredObjectPolicySyncError::AttachmentUnverified)?;
        let state = Self::synchronize_current(&mount)?;
        Ok(Self {
            mount,
            refresh: Mutex::new(()),
            synced: RwLock::new(state),
        })
    }

    pub(super) fn is_bound_to(&self, repository: &AttachedCheckoutIdentity) -> bool {
        &self.mount == repository
    }

    pub fn refresh(&self) -> Result<(), ConfiguredObjectPolicySyncError> {
        let _turn = self
            .refresh
            .try_lock()
            .map_err(|_| ConfiguredObjectPolicySyncError::StateUnavailable)?;
        let current = Self::synchronize_current(&self.mount)?;
        let mut synced = self
            .synced
            .try_write()
            .map_err(|_| ConfiguredObjectPolicySyncError::StateUnavailable)?;
        if synced.endpoint != current.endpoint {
            return Err(ConfiguredObjectPolicySyncError::EndpointChanged);
        }
        *synced = current;
        Ok(())
    }

    fn synchronize_current(
        mount: &AttachedCheckoutIdentity,
    ) -> Result<Synced, ConfiguredObjectPolicySyncError> {
        let (base, target) = observe_configured_object_rules(mount.checkout(), mount.repository())
            .map_err(ConfiguredObjectPolicySyncError::ConfiguredRuleUnavailable)?;
        if observe_attached_checkout_identity(mount.checkout(), mount.repository())
            .as_ref()
            .ok()
            != Some(mount)
        {
            return Err(ConfiguredObjectPolicySyncError::AttachmentUnverified);
        }
        let endpoint = target.endpoint;
        let (tip, rule) = match &base {
            ConfiguredRuleReviewBase::Current {
                oid, rules_digest, ..
            } => (oid, Some(rules_digest)),
            ConfiguredRuleReviewBase::NoProjectRules { oid } => (oid, None),
        };
        let input = serde_json::to_vec(&(
            "cockpit-synced-object-policy-v1",
            mount.repository(),
            &endpoint,
            tip,
            rule,
        ))
        .map_err(|_| ConfiguredObjectPolicySyncError::StateUnavailable)?;
        Ok(Synced {
            base,
            endpoint,
            identity: Digest::sha256_bytes(&input),
            reference: target.full_ref,
        })
    }

    pub fn configured_publication_target(
        &self,
    ) -> Option<cockpit_protocol::TaskAuthorizationTarget> {
        let current = self.synced.try_read().ok()?;
        Some(cockpit_protocol::TaskAuthorizationTarget {
            provider: "git".into(),
            repository: current.endpoint.to_string(),
            base_branch: current.reference.clone(),
        })
    }

    pub fn synchronized_identity(&self) -> Option<Digest> {
        Some(self.synced.try_read().ok()?.identity.clone())
    }

    pub fn synchronized_tip(&self) -> Option<String> {
        let current = self.synced.try_read().ok()?;
        Some(match &current.base {
            ConfiguredRuleReviewBase::Current { oid, .. }
            | ConfiguredRuleReviewBase::NoProjectRules { oid } => oid.clone(),
        })
    }

    pub fn synchronized_rule_absent(&self) -> Option<bool> {
        let current = self.synced.try_read().ok()?;
        Some(matches!(
            current.base,
            ConfiguredRuleReviewBase::NoProjectRules { .. }
        ))
    }

    pub(super) fn observe_local(
        &self,
        checkout: &Path,
        repo: &Digest,
    ) -> Option<LocalPolicyObservation<'_>> {
        self.observe_in_checkout(checkout, repo, false)
    }

    pub(super) fn observe_scope_rule(
        &self,
        checkout: &Path,
        repo: &Digest,
    ) -> Option<LocalPolicyObservation<'_>> {
        self.observe_in_checkout(checkout, repo, true)
    }

    fn observe_in_checkout(
        &self,
        checkout: &Path,
        repo: &Digest,
        shared_scope: bool,
    ) -> Option<LocalPolicyObservation<'_>> {
        let mounted = observe_attached_checkout_identity(checkout, repo).ok()?;
        if !(if shared_scope {
            self.mount.same_registered_project(&mounted)
        } else {
            self.mount == mounted
        }) {
            return None;
        }
        let endpoint = observe_configured_object_rule_endpoint(checkout, repo).ok()?;
        let (state, local_rule_consistency) = select_synced_object_policy!(
            self.synced.try_read().ok(),
            held,
            endpoint == held.endpoint,
            observe_local_rule_bytes(checkout).ok(),
            local,
            match &held.base {
                ConfiguredRuleReviewBase::Current { rules_digest, .. } =>
                    local.as_ref() == Some(rules_digest),
                ConfiguredRuleReviewBase::NoProjectRules { .. } => local.is_none(),
            }
        )?;
        Some(LocalPolicyObservation {
            state,
            local_rule_consistency,
        })
    }
}

fn observe_local_rule_bytes(checkout: &Path) -> Result<Option<Digest>, ObserverError> {
    use crate::evidence_store::open_optional_cap_directory_nofollow;
    use crate::legacy_closeout_source::read_regular_cap_bounded;
    let directory = LinkedAttachmentDirectory::open(checkout)?;
    let bytes = (|| {
        let Some(ai) = directory.ai()? else {
            return Ok(None);
        };
        let path = checkout.join(".ai/governance");
        let Some(governance) = open_optional_cap_directory_nofollow(&ai, "governance", &path)?
        else {
            return Ok(None);
        };
        match read_regular_cap_bounded(
            &governance,
            "rules.toml",
            &path.join("rules.toml"),
            MAX_DRAFT_BYTES as u64,
        ) {
            Ok(raw) => Ok(Some(Digest::sha256_bytes(&raw))),
            Err(ObserverError::Read { source, .. }) if source.kind() == ErrorKind::NotFound => {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    })()?;
    directory.pinned.require_current()?;
    Ok(bytes)
}
