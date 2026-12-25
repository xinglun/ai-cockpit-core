use cockpit_git::GitRepository;
use cockpit_protocol::superseded_review::HostedHandoffState;
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", rename_all_fields = "camelCase")]
enum LandingOutcome {
    #[serde(skip_deserializing)]
    RegisteredAwaitingObservation,
    AwaitingMerge,
    ClosedWithoutMerge,
    ObservationUnconfirmed,
    TargetUnconfirmed,
    VerifiedLanding {
        landing_revision: String,
    },
}

fn reconcile_landing(
    git: &GitRepository,
    target_ref: &str,
    reviewed_head: &str,
    observation: Option<HostedHandoffState>,
) -> LandingOutcome {
    let landing_revision = match observation {
        None | Some(HostedHandoffState::ResponseRejected) => {
            return LandingOutcome::ObservationUnconfirmed;
        }
        Some(HostedHandoffState::AwaitingMerge) => return LandingOutcome::AwaitingMerge,
        Some(HostedHandoffState::ClosedWithoutMerge) => return LandingOutcome::ClosedWithoutMerge,
        Some(HostedHandoffState::MergedLandingUnconfirmed) => reviewed_head.to_owned(),
        Some(HostedHandoffState::Merged { landing_revision }) => landing_revision,
    };
    const MAX_GIT_OUTPUT: usize = 4096;
    let verified = cockpit_git::with_read_only_observation(|| {
        if !target_ref.starts_with("refs/remotes/") {
            return Ok(false);
        }
        let advertised_target = git.exact_commit_ref_bounded(target_ref, MAX_GIT_OUTPUT)?;
        git.require_commit_oid_bounded(&landing_revision, MAX_GIT_OUTPUT)?;
        git.is_ancestor_bounded(&landing_revision, &advertised_target, MAX_GIT_OUTPUT)
    });
    if matches!(verified, Ok(true)) {
        LandingOutcome::VerifiedLanding { landing_revision }
    } else {
        LandingOutcome::TargetUnconfirmed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{path::Path, process::Command};

    fn git(root: &Path, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .args(arguments)
            .current_dir(root)
            .output()
            .expect("git");
        assert!(
            output.status.success(),
            "{arguments:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn hosted_handoff_resume_landing_uses_target_ref_not_review_head_ancestry() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        git(root, &["init", "-q"]);
        git(root, &["config", "user.name", "Fixture"]);
        git(root, &["config", "user.email", "fixture@example.invalid"]);
        git(root, &["commit", "--allow-empty", "-qm", "base"]);
        let base = git(root, &["rev-parse", "HEAD"]);
        let tree = git(root, &["rev-parse", "HEAD^{tree}"]);
        let reviewed = git(root, &["commit-tree", &tree, "-p", &base, "-m", "reviewed"]);
        let landing = git(root, &["commit-tree", &tree, "-p", &base, "-m", "squashed"]);
        let target = "refs/remotes/upstream/develop";
        let other = "refs/remotes/upstream/main";
        git(root, &["update-ref", target, &landing]);
        git(root, &["update-ref", other, &reviewed]);
        assert!(!root.join(".ai/work-items/archive").exists());
        let fresh = GitRepository::discover(root).unwrap();
        assert!(
            !fresh
                .is_ancestor_bounded(&reviewed, &landing, 1024)
                .unwrap()
        );
        let observed = HostedHandoffState::Merged {
            landing_revision: landing.clone(),
        };
        assert_eq!(
            reconcile_landing(&fresh, target, &reviewed, Some(observed.clone())),
            LandingOutcome::VerifiedLanding {
                landing_revision: landing
            }
        );
        assert_eq!(
            reconcile_landing(&fresh, other, &reviewed, Some(observed)),
            LandingOutcome::TargetUnconfirmed
        );
        assert_eq!(
            reconcile_landing(
                &fresh,
                target,
                &reviewed,
                Some(HostedHandoffState::AwaitingMerge)
            ),
            LandingOutcome::AwaitingMerge
        );
        assert_eq!(
            reconcile_landing(
                &fresh,
                target,
                &reviewed,
                Some(HostedHandoffState::MergedLandingUnconfirmed)
            ),
            LandingOutcome::TargetUnconfirmed
        );
        assert_eq!(
            reconcile_landing(
                &fresh,
                other,
                &reviewed,
                Some(HostedHandoffState::MergedLandingUnconfirmed)
            ),
            LandingOutcome::VerifiedLanding {
                landing_revision: reviewed
            }
        );
    }
}

use super::discovery::{DiscoveryStore, StoreError};
use cockpit_core::Digest;
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HostedBinding {
    repository_id: String,
    work_item_id: String,
    contract_digest: Digest,
    verification_snapshot: Digest,
    original_root: PathBuf,
    original_git_dir: PathBuf,
    provider: String,
    review_url: String,
    reviewed_head: String,
    base_remote: String,
    base_branch: String,
    fetch_url_digest: Digest,
}

impl HostedBinding {
    fn same_review_target(&self, other: &Self) -> bool {
        self.repository_id == other.repository_id
            && self.work_item_id == other.work_item_id
            && self.original_root == other.original_root
            && self.original_git_dir == other.original_git_dir
            && self.provider == other.provider
            && self.review_url == other.review_url
            && self.base_remote == other.base_remote
            && self.base_branch == other.base_branch
            && self.fetch_url_digest == other.fetch_url_digest
    }

    fn target_ref(&self) -> String {
        format!("refs/remotes/{}/{}", self.base_remote, self.base_branch)
    }
}

fn find_resume_candidate(
    store: &DiscoveryStore,
    current_work_item: &str,
    deadline: std::time::Instant,
    mut validate: impl FnMut(&HostedBinding) -> bool,
) -> Result<Option<HostedBinding>, StoreError> {
    let mut scanned = std::collections::BTreeSet::new();
    for _ in 0..super::discovery::CANDIDATES_PER_PAGE {
        if std::time::Instant::now() >= deadline {
            break;
        }
        let Some(hint) = store.next_page()?.into_iter().next() else {
            break;
        };
        if !scanned.insert(hint.id.clone()) {
            break;
        }
        store.mark_visited(&hint)?;
        if hint.id == current_work_item {
            continue;
        }
        let stored = match store.read_hosted_handoff::<HostedBinding>(&hint.id) {
            Ok(Some(binding)) => binding,
            Ok(None) | Err(StoreError::Invalid) => continue,
            Err(error) => return Err(error),
        };
        if stored.work_item_id == hint.id && validate(&stored) {
            return Ok(Some(stored));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod discovery_tests {
    use super::*;
    use crate::cleanup_recheck::discovery::Lane;

    #[test]
    fn hosted_handoff_resume_reopens_only_the_current_authorized_binding_without_archive() {
        let fixture = tempfile::tempdir().unwrap();
        let id = "WI-003-predecessor";
        let binding = HostedBinding {
            repository_id: "fixture-repository".into(),
            work_item_id: id.into(),
            contract_digest: Digest::sha256_bytes(b"owned contract"),
            verification_snapshot: Digest::sha256_bytes(b"verified source"),
            original_root: fixture.path().join("original"),
            original_git_dir: fixture.path().join("original-git-dir"),
            provider: "gitlab".into(),
            review_url: "https://forge.example.invalid/team/core/-/merge_requests/3".into(),
            reviewed_head: "a".repeat(40),
            base_remote: "upstream".into(),
            base_branch: "develop".into(),
            fetch_url_digest: Digest::sha256_bytes(b"exact fetch url"),
        };
        let current_id = "WI-001-new";
        {
            let store = DiscoveryStore::open(fixture.path(), Lane::Hosted).unwrap();
            let mut irrelevant = binding.clone();
            irrelevant.work_item_id = current_id.into();
            store
                .register_hosted_handoff(current_id, &irrelevant)
                .unwrap();
            irrelevant.work_item_id = "WI-002-revoked".into();
            store
                .register_hosted_handoff(&irrelevant.work_item_id, &irrelevant)
                .unwrap();
            store.register_hosted_handoff(id, &binding).unwrap();
        }
        let reopened = DiscoveryStore::open(fixture.path(), Lane::Hosted).unwrap();
        assert!(!fixture.path().join(".ai/work-items/archive").exists());
        let mut validated = Vec::new();
        let previous = find_resume_candidate(
            &reopened,
            current_id,
            std::time::Instant::now() + std::time::Duration::from_secs(2),
            |stored| {
                validated.push(stored.work_item_id.clone());
                stored == &binding
            },
        )
        .unwrap();
        assert_eq!(previous, Some(binding));
        assert_eq!(validated, ["WI-002-revoked", id]);
    }
}

use super::discovery::Lane;
use cockpit_protocol::{
    RuntimeContext, TaskAuthorizationCaller, TaskAuthorizationRequest, TaskAuthorizationTarget,
    superseded_review::HostedReview,
};
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub type HostedHandoffObserver<'a> =
    dyn Fn(&Path, &HostedReview, &str, &str, Duration) -> Option<HostedHandoffState> + 'a;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostedHandoffRegistration {
    work_item_id: String,
    review_url: String,
    reviewed_head: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostedHandoffRecheck {
    work_item_id: String,
    original_worktree: PathBuf,
    observation: LandingOutcome,
    recorded: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    observed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    latest_probe: Option<LatestProbe>,
    #[serde(skip_serializing_if = "Option::is_none")]
    landing_evidence: Option<LandingEvidence>,
    safe_actions: Vec<&'static str>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum LatestProbe {
    Observed,
    Unconfirmed,
    Rejected,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct LandingEvidence {
    landing_revision: String,
    observed_at: String,
}

impl LandingEvidence {
    fn as_hosted_state(&self) -> HostedHandoffState {
        HostedHandoffState::Merged {
            landing_revision: self.landing_revision.clone(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredObservation {
    binding_digest: Digest,
    observation: LandingOutcome,
    observed_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    latest_probe: Option<LatestProbe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    landing_evidence: Option<LandingEvidence>,
}

impl StoredObservation {
    fn confirmed_landing(&self) -> Option<LandingEvidence> {
        self.landing_evidence.clone().or_else(|| {
            let LandingOutcome::VerifiedLanding { landing_revision } = &self.observation else {
                return None;
            };
            Some(LandingEvidence {
                landing_revision: landing_revision.clone(),
                observed_at: self.observed_at.clone(),
            })
        })
    }

    fn refresh(
        binding: &HostedBinding,
        git: &GitRepository,
        digest: Digest,
        previous: Option<Self>,
        observed: Option<HostedHandoffState>,
        observed_at: String,
    ) -> Self {
        let prior = previous
            .filter(|observation| observation.binding_digest == digest)
            .and_then(|observation| observation.confirmed_landing());
        let latest_probe = match observed {
            None => LatestProbe::Unconfirmed,
            Some(HostedHandoffState::ResponseRejected) => LatestProbe::Rejected,
            Some(_) => LatestProbe::Observed,
        };
        let now_confirmed = |landing_revision: &str| LandingEvidence {
            landing_revision: landing_revision.into(),
            observed_at: observed_at.clone(),
        };
        let landing_evidence = match &observed {
            None => prior,
            Some(HostedHandoffState::Merged { landing_revision }) => {
                Some(now_confirmed(landing_revision))
            }
            Some(HostedHandoffState::MergedLandingUnconfirmed) => prior,
            _ => None,
        };
        let effective = landing_evidence
            .as_ref()
            .map(LandingEvidence::as_hosted_state)
            .or(observed);
        Self {
            binding_digest: digest,
            observation: reconcile_landing(
                git,
                &binding.target_ref(),
                &binding.reviewed_head,
                effective,
            ),
            observed_at,
            latest_probe: Some(latest_probe),
            landing_evidence,
        }
    }
}

fn report(
    binding: HostedBinding,
    observation: StoredObservation,
    recorded: bool,
) -> HostedHandoffRecheck {
    let safe_actions = match observation.observation {
        LandingOutcome::VerifiedLanding { .. } => vec!["read_status", "archive_when_reviewed"],
        LandingOutcome::TargetUnconfirmed => vec!["read_status", "synchronize_development_base"],
        _ => vec!["read_status"],
    };
    HostedHandoffRecheck {
        work_item_id: binding.work_item_id,
        original_worktree: binding.original_root,
        observation: observation.observation,
        recorded,
        observed_at: Some(observation.observed_at),
        latest_probe: observation.latest_probe,
        landing_evidence: observation.landing_evidence,
        safe_actions,
    }
}

pub fn hosted_handoff_status(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
) -> Option<HostedHandoffRecheck> {
    let common = GitRepository::observe_worktree_common_dir(root).ok()?;
    let store = DiscoveryStore::open_existing(&common, Lane::Hosted).ok()??;
    let expected = store
        .read_hosted_handoff::<HostedBinding>(work_item_id)
        .ok()??;
    let (current, _, git, current_common) = cockpit_git::with_read_only_observation(|| {
        current_binding(root, work_item_id, runtime, caller)
    })
    .ok()?;
    if expected != current || current_common != common {
        return None;
    }
    let Some(mut observation) = store
        .read_hosted_observation::<StoredObservation>(work_item_id)
        .ok()?
    else {
        return Some(HostedHandoffRecheck {
            work_item_id: current.work_item_id,
            original_worktree: current.original_root,
            observation: LandingOutcome::RegisteredAwaitingObservation,
            recorded: false,
            observed_at: None,
            latest_probe: None,
            landing_evidence: None,
            safe_actions: vec!["read_status"],
        });
    };
    if observation.binding_digest != cockpit_protocol::digest_json(&current).ok()? {
        return None;
    }
    if let Some(landing) = observation.confirmed_landing() {
        observation.observation = reconcile_landing(
            &git,
            &current.target_ref(),
            &current.reviewed_head,
            Some(landing.as_hosted_state()),
        );
        observation.landing_evidence = Some(landing);
    }
    Some(report(current, observation, true))
}

fn state(root: &Path, reason: impl Into<String>) -> crate::ObserverError {
    crate::ObserverError::State {
        path: root.into(),
        message: reason.into(),
    }
}

fn current_binding(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
) -> Result<(HostedBinding, HostedReview, GitRepository, PathBuf), crate::ObserverError> {
    crate::validate_work_item_id(work_item_id)?;
    let git = GitRepository::discover(root).map_err(|error| state(root, error.to_string()))?;
    let topology = git
        .topology()
        .map_err(|error| state(root, error.to_string()))?;
    let root = topology.worktree_path;
    let path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let contract = crate::read_contract(&path)?;
    let context = contract
        .resource_context
        .as_ref()
        .filter(|context| !context.is_provisional())
        .ok_or_else(|| {
            state(
                &path,
                "hosted handoff requires an active non-provisional resource context",
            )
        })?;
    let review = HostedReview::parse(&context.provider, &context.pull_request)
        .ok_or_else(|| state(&path, "hosted handoff target is not supported"))?;
    let branch = context
        .branch
        .strip_prefix("refs/heads/")
        .unwrap_or(&context.branch);
    let worktree = root.join(&context.worktree);
    if topology.branch.as_deref() != Some(branch)
        || std::fs::canonicalize(worktree).ok().as_ref() != Some(&root)
    {
        return Err(state(
            &path,
            "hosted handoff does not match the original worktree and branch",
        ));
    }
    let reviewed_head = topology
        .head
        .ok_or_else(|| state(&path, "hosted handoff requires the current verified HEAD"))?;
    let configured_url = git
        .unique_fetch_remote_url(&context.base_remote)
        .filter(|url| review.matches_configured_fetch_url(url))
        .ok_or_else(|| {
            state(
                &path,
                "hosted handoff does not match the configured fetch target",
            )
        })?;
    if crate::task_authorization::task_policy_configured(&root, work_item_id)? {
        let action = "merge_pull_request";
        crate::task_authorization::require_task_caller(
            &root,
            work_item_id,
            action,
            runtime,
            caller,
        )?;
        let (provider, repository) = review.authorization_destination();
        let request = TaskAuthorizationRequest {
            schema_version: 1,
            caller: caller
                .cloned()
                .ok_or_else(|| state(&path, "hosted handoff requires the original caller"))?,
            action: action.into(),
            paths: Vec::new(),
            public_target: Some(TaskAuthorizationTarget {
                provider: provider.into(),
                repository,
                base_branch: context.base_branch.clone(),
            }),
        };
        crate::task_authorization::check_request_intent(&root, work_item_id, &request)?;
    }
    let status = crate::work_item_status_snapshot_with_runtime(&root, work_item_id, runtime)?;
    if status.lifecycle_phase != "finish_ready"
        || status.verification != "verified"
        || status.blocking
        || status.human_decision_required
        || !status
            .safe_actions
            .iter()
            .any(|action| action == "archive_when_reviewed")
        || status.repository_id != contract.repository_id
    {
        return Err(state(
            &path,
            "hosted handoff requires finished, currently verified and admitted work",
        ));
    }
    let contract_digest = crate::contract_digest(&path)?;
    if status.source_digests.get("contract") != Some(&contract_digest) {
        return Err(state(
            &path,
            "hosted handoff Contract changed while checking admission",
        ));
    }
    let verification_snapshot = status
        .source_digests
        .get("repositorySnapshot")
        .cloned()
        .ok_or_else(|| state(&path, "hosted handoff lacks a verified snapshot binding"))?;
    if git
        .committed_head_bounded()
        .map_err(|error| state(&path, error.to_string()))?
        != reviewed_head
    {
        return Err(state(
            &path,
            "hosted handoff HEAD changed while checking admission",
        ));
    }
    let binding = HostedBinding {
        repository_id: status.repository_id,
        work_item_id: work_item_id.into(),
        contract_digest,
        verification_snapshot,
        original_root: root,
        original_git_dir: topology.git_dir,
        provider: context.provider.clone(),
        review_url: context.pull_request.clone(),
        reviewed_head,
        base_remote: context.base_remote.clone(),
        base_branch: context.base_branch.clone(),
        fetch_url_digest: Digest::sha256_bytes(configured_url.as_bytes()),
    };
    Ok((binding, review, git, topology.common_dir))
}

#[path = "hosted_handoff_publication_rule.rs"]
mod hosted_handoff_publication_rule;
#[path = "hosted_scan_lock.rs"]
mod hosted_scan_lock;

use hosted_handoff_publication_rule::{
    hosted_handoff_review_matches, may_publish_hosted_handoff,
    may_record_bound_background_observation,
};

pub fn register_hosted_handoff(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    observe: &HostedHandoffObserver<'_>,
) -> Result<HostedHandoffRegistration, crate::ObserverError> {
    let (binding, review, _, common) = cockpit_git::with_read_only_observation(|| {
        current_binding(root, work_item_id, runtime, caller)
    })?;
    let exact_open_review = hosted_handoff_review_matches!(
        observe(
            &binding.original_root,
            &review,
            &binding.reviewed_head,
            &binding.base_branch,
            super::SCAN_BUDGET,
        ),
        HostedHandoffState::AwaitingMerge
    );
    if !exact_open_review {
        return Err(state(
            root,
            "hosted handoff registration requires an open review bound to the verified source and target",
        ));
    }
    let _lock = crate::acquire_lifecycle_lock(&binding.original_root, work_item_id)?;
    let (fresh, _, _, fresh_common) = cockpit_git::with_read_only_observation(|| {
        current_binding(root, work_item_id, runtime, caller)
    })?;
    if !may_publish_hosted_handoff!(exact_open_review, fresh, binding, fresh_common, common) {
        return Err(state(
            root,
            "hosted handoff binding changed during review observation",
        ));
    }
    let store = DiscoveryStore::open(&common, Lane::Hosted)
        .map_err(|error| state(root, format!("cannot open hosted handoff index: {error:?}")))?;
    let previous = store
        .read_hosted_handoff::<HostedBinding>(work_item_id)
        .map_err(|error| state(root, format!("cannot read hosted handoff index: {error:?}")))?;
    match previous {
        Some(prior) if prior != binding => {
            if !prior.same_review_target(&binding) {
                return Err(state(
                    root,
                    "the existing hosted handoff has a different review target",
                ));
            }
            store.replace_hosted_handoff(work_item_id, &prior, &binding)
        }
        _ => store.register_hosted_handoff(work_item_id, &binding),
    }
    .map_err(|error| state(root, format!("cannot register hosted handoff: {error:?}")))?;
    Ok(HostedHandoffRegistration {
        work_item_id: work_item_id.into(),
        review_url: binding.review_url,
        reviewed_head: binding.reviewed_head,
    })
}

pub(crate) fn recheck_after_start(
    root: &Path,
    current_work_item: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    observe: &HostedHandoffObserver<'_>,
) -> Option<HostedHandoffRecheck> {
    const HOSTED_WORKER_BUDGET: Duration = Duration::from_secs(5);
    let deadline = Instant::now() + HOSTED_WORKER_BUDGET;
    cockpit_git::with_observation_deadline(deadline, || {
        recheck_hosted_work_within(root, current_work_item, runtime, caller, observe, deadline)
    })
}

fn recheck_hosted_work_within(
    root: &Path,
    current_work_item: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    observe: &HostedHandoffObserver<'_>,
    deadline: Instant,
) -> Option<HostedHandoffRecheck> {
    let common_dir = GitRepository::observe_worktree_common_dir(root).ok()?;
    let store = DiscoveryStore::open_existing(&common_dir, Lane::Hosted).ok()??;
    let layout = crate::status_projection::discover_worktree_layout(root).ok()?;
    if GitRepository::observe_worktree_common_dir(&layout.primary).ok()? != common_dir {
        return None;
    }
    let _lock =
        hosted_scan_lock::acquire_until(deadline, || super::try_common_scan_lock(&common_dir))?;
    if GitRepository::observe_worktree_common_dir(&layout.primary).ok()? != common_dir {
        return None;
    }
    let refresh = |hint: &HostedBinding| {
        if !layout.paths.contains(&hint.original_root) {
            return None;
        }
        let (binding, review, git, common) = cockpit_git::with_read_only_observation(|| {
            crate::lifecycle_lock_guard::with_nonblocking_committed_reads(|| {
                current_binding(&hint.original_root, &hint.work_item_id, runtime, caller)
            })
        })
        .ok()?;
        (binding == *hint && common == common_dir).then_some((review, git))
    };
    let mut current = None;
    let hint = find_resume_candidate(&store, current_work_item, deadline, |hint| {
        current = refresh(hint);
        current.is_some()
    })
    .ok()??;
    let (review, git) = current?;
    let remaining = deadline.saturating_duration_since(Instant::now());
    let observed = (!remaining.is_zero())
        .then(|| {
            observe(
                &hint.original_root,
                &review,
                &hint.reviewed_head,
                &hint.base_branch,
                remaining,
            )
        })
        .flatten();
    let stored = StoredObservation::refresh(
        &hint,
        &git,
        cockpit_protocol::digest_json(&hint).ok()?,
        store
            .read_hosted_observation::<StoredObservation>(&hint.work_item_id)
            .ok()
            .flatten(),
        observed,
        crate::usage::lifecycle_now(),
    );
    if !may_record_bound_background_observation!(Instant::now(), deadline, refresh(&hint))
        || Instant::now() >= deadline
    {
        return None;
    }
    let recorded = store
        .write_hosted_observation(&hint.work_item_id, &stored)
        .is_ok();
    Some(report(hint, stored, recorded))
}
