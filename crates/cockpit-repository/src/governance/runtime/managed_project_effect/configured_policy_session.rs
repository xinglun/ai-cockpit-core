use super::ObjectRuleEnrollment;
use crate::{
    AttachedCheckoutIdentity, LinkedAttachmentDirectory, ObserverError,
    governance::project_rule_draft::MAX_DRAFT_BYTES,
    governance::runtime::effective_project_rule::{
        ConfiguredRuleReviewBase, ConfiguredRuleReviewError,
        observe_configured_object_rule_endpoint, observe_configured_object_rules,
    },
    observe_attached_checkout_identity,
};
use cockpit_core::{
    Digest,
    governance::{
        governance_assurance::HostEvidence, object_execution::ObjectExecutionRuleBinding,
    },
};
use std::{
    io::ErrorKind,
    path::Path,
    sync::{
        Arc, Mutex, RwLock, RwLockReadGuard,
        atomic::{AtomicBool, Ordering},
    },
};

mod selection_rule;
use selection_rule::{
    available_synced_policy, same_session_rule_refresh_may_adopt, select_synced_object_policy,
    synchronized_refresh_admission,
};
pub(super) use selection_rule::{
    exact_project_rule_enrollment, route_synced_policy_version_diagnostic,
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConfiguredObjectPolicySyncError {
    AttachmentUnverified,
    ConfiguredRuleUnavailable(ConfiguredRuleReviewError),
    EndpointChanged,
    PreviouslyEnrolledRuleMissing,
    StateUnavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LocalObjectRuleConsistency {
    MatchesSynced,
    DivergedFromSync,
    Unavailable,
}

#[derive(Clone)]
pub struct ConfiguredScopeRuleAuthority {
    pub enrollment: ObjectRuleEnrollment,
    pub live_rules: ObjectExecutionRuleBinding,
    pub host: HostEvidence,
}

pub trait ConfiguredScopeEnrollmentAuthority: Send + Sync {
    fn current_scope_authority(&self) -> Option<ConfiguredScopeRuleAuthority>;
}

enum RefreshAdmission {
    EndpointChanged,
    EnrollmentLost,
    Adopt,
}

pub struct ConfiguredObjectPolicySession {
    scope_authority: Option<Arc<dyn ConfiguredScopeEnrollmentAuthority>>,
    mount: AttachedCheckoutIdentity,
    refresh: Mutex<()>,
    synced: RwLock<Synced>,
    enrollment_lost: AtomicBool,
}

struct Synced {
    base: ConfiguredRuleReviewBase,
    endpoint: Digest,
    identity: Digest,
    reference: String,
}

impl Synced {
    fn rule_digest(&self) -> Option<&Digest> {
        match &self.base {
            ConfiguredRuleReviewBase::Current { rules_digest, .. } => Some(rules_digest),
            ConfiguredRuleReviewBase::NoProjectRules { .. } => None,
        }
    }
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

    pub(super) fn endpoint(&self) -> &Digest {
        &self.state.endpoint
    }

    pub(super) fn reference(&self) -> &str {
        &self.state.reference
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
            scope_authority: None,
            mount,
            refresh: Mutex::new(()),
            synced: RwLock::new(state),
            enrollment_lost: AtomicBool::new(false),
        })
    }

    pub fn with_scope_authority(
        mut self,
        authority: Arc<dyn ConfiguredScopeEnrollmentAuthority>,
    ) -> Self {
        self.scope_authority = Some(authority);
        self
    }

    pub(super) fn current_scope_authority(&self) -> Option<ConfiguredScopeRuleAuthority> {
        self.scope_authority.as_ref()?.current_scope_authority()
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
        {
            let synced = self
                .synced
                .try_read()
                .map_err(|_| ConfiguredObjectPolicySyncError::StateUnavailable)?;
            match synchronized_refresh_admission!(
                current.endpoint => synced.endpoint, synced.rule_digest(), current.rule_digest(),
                |left: &Digest, right: &Digest| left == right
            ) {
                RefreshAdmission::EndpointChanged => {
                    return Err(ConfiguredObjectPolicySyncError::EndpointChanged);
                }
                RefreshAdmission::EnrollmentLost => {
                    self.enrollment_lost.store(true, Ordering::Release);
                    return Err(ConfiguredObjectPolicySyncError::PreviouslyEnrolledRuleMissing);
                }
                RefreshAdmission::Adopt => {}
            }
        }
        let mut synced = self
            .synced
            .try_write()
            .map_err(|_| ConfiguredObjectPolicySyncError::StateUnavailable)?;
        *synced = current;
        self.enrollment_lost.store(false, Ordering::Release);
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

    fn available_policy(&self) -> Option<RwLockReadGuard<'_, Synced>> {
        let snapshot = self.synced.try_read().ok();
        available_synced_policy!(snapshot, self.enrollment_lost.load(Ordering::Acquire))
    }

    pub fn configured_publication_target(
        &self,
    ) -> Option<cockpit_protocol::TaskAuthorizationTarget> {
        let current = self.available_policy()?;
        Some(cockpit_protocol::TaskAuthorizationTarget {
            provider: "git".into(),
            repository: current.endpoint.to_string(),
            base_branch: current.reference.clone(),
        })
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
            self.available_policy(),
            held,
            endpoint => held.endpoint,
            observe_local_rule_bytes(checkout).ok(),
            local,
            local.as_ref() => held.rule_digest(),
            |left: &Digest, right: &Digest| left == right,
            |left, right| left == right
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
