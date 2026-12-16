use crate::{
    ObserverError, assess_task_authorization,
    evidence_store::{
        create_and_open_cap_directory, open_optional_cap_directory_nofollow, write_cap_immutable,
    },
    governance::{
        effective_project_rule::observe_configured_local_rule_transport,
        managed_project_effect::{
            BoundObjectEffect, ConfiguredObjectPolicySession, ManagedObjectEffectResult,
            ObjectEffectAuthority, ObjectEffectAuthorization, ObjectEffectCommit,
            ObjectEffectReceipt, ObjectEffectSink, RegisteredObjectEffect,
        },
    },
    legacy_closeout_source::{PinnedRoot, read_regular_cap_bounded},
    lifecycle_lock_guard,
    managed_git_effect_audit::ManagedGitEffectAudit,
    read_contract_document, read_json, validate_work_item_id,
    work_item_status_snapshot_with_runtime,
};
use cap_std::{ambient_authority, fs::Dir};
use chrono::DateTime;
use cockpit_core::{
    Digest,
    governance::{
        governance_assurance::{Effect, ExecutionPath, HostEvidence, RuleAuthority},
        governance_rule_change::RuleAuthorityVersion,
        object_execution::{
            ObjectExecutionBinding, ObjectExecutionOrigin, ObjectExecutionRefusal,
            ObjectExecutionRuleBinding,
        },
    },
};
use cockpit_protocol::{
    Contract, RuntimeContext, TaskAuthorizationCaller, TaskAuthorizationRequest,
    WorldlineEffectProjection,
};
pub use cockpit_worldline::DockerIsolation;
use cockpit_worldline::{EffectBinding, OfflinePlan, OfflineWorldline, Phase, WorldlineError};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    num::NonZeroU128,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

/// Validate a configuration binding only after the caller has obtained the
/// Contract and its digest from the native authorization observation.
fn validated_local_config_digest(
    contract: &serde_json::Value,
    authorized_contract_digest: &Digest,
    config_bytes: &[u8],
) -> Option<Digest> {
    if cockpit_protocol::digest_json(contract).ok().as_ref() != Some(authorized_contract_digest) {
        return None;
    }
    let sources = contract.get("sources")?.as_array()?;
    let prefix = ".ai/worldline-docker-local.json sha256:";
    let candidates: Vec<_> = sources
        .iter()
        .filter_map(|v| v.as_str())
        .filter(|s| s.starts_with(".ai/worldline-docker-local.json"))
        .collect();
    if candidates.len() != 1 {
        return None;
    }
    let hex = candidates[0].strip_prefix(prefix)?;
    if hex.len() != 64
        || !hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return None;
    }
    let actual = Digest::sha256_bytes(config_bytes);
    (actual.to_string() == format!("sha256:{hex}")).then_some(actual)
}

#[cfg(test)]
mod local_config_binding_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn exact_authorized_contract_and_unique_config_are_required() {
        let bytes = b"synthetic configuration";
        let entry = format!(
            ".ai/worldline-docker-local.json {}",
            Digest::sha256_bytes(bytes)
        );
        let contract = json!({"sources":[entry]});
        let digest = cockpit_protocol::digest_json(&contract).unwrap();
        assert!(validated_local_config_digest(&contract, &digest, bytes).is_some());
        assert!(validated_local_config_digest(&contract, &digest, b"changed").is_none());
        assert!(
            validated_local_config_digest(&contract, &Digest::sha256_bytes(b"old"), bytes)
                .is_none()
        );
        let missing = json!({"sources":[]});
        assert!(
            validated_local_config_digest(
                &missing,
                &cockpit_protocol::digest_json(&missing).unwrap(),
                bytes
            )
            .is_none()
        );
        let duplicate = json!({"sources":[entry, entry]});
        assert!(
            validated_local_config_digest(
                &duplicate,
                &cockpit_protocol::digest_json(&duplicate).unwrap(),
                bytes
            )
            .is_none()
        );
    }
}

const OFFLINE_DOCUMENT_MAX_BYTES: u64 = 128;
const CANDIDATE_RECEIPT_MAX_BYTES: u64 = 4096;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct IsolatedCandidateReceipt {
    schema_version: u32,
    image_id: String,
    binding: EffectBinding,
}

fn candidate_receipt_name(branch: &str) -> &'static str {
    match branch {
        "a" => "isolated-a.json",
        "b" => "isolated-b.json",
        _ => unreachable!("candidate branch is checked by the isolated runner"),
    }
}

/// Fixed sibling sidecar for the public offline effect entry. Callers may
/// select a Work Item, but cannot point the effect at another state directory.
pub fn managed_offline_state_dir(
    root: &Path,
    work_item_id: &str,
) -> Result<PathBuf, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let parent: &::std::path::Path = root
        .parent()
        .ok_or_else(|| denied(&root, "worldline_state_parent_unavailable"))?;
    let name = root
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| denied(&root, "worldline_state_name_unavailable"))?;
    Ok(parent
        .join(format!(".{name}.worldline-offline"))
        .join(work_item_id))
}

/// The native WI and the current rule source supply the plan. This type does
/// not grant an effect; candidate execution and Core admission are separate.
pub struct NativeOfflineWorldline {
    root: PathBuf,
    state_dir: PathBuf,
    work_item_id: String,
    runtime: RuntimeContext,
    observation: OfflineWorldlineAuthorityObservation,
    plan: OfflinePlan,
    world: OfflineWorldline,
    isolated: BTreeMap<String, EffectBinding>,
}

impl NativeOfflineWorldline {
    pub fn prepare(
        root: &Path,
        state_dir: &Path,
        work_item_id: &str,
        runtime: &RuntimeContext,
    ) -> Result<Self, ObserverError> {
        let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
        let observation = observe_offline_worldline_authority(&root, work_item_id, runtime)?;
        let plan = trusted_plan(&root, &observation)?;
        let world = OfflineWorldline::prepare(&root, state_dir, plan.clone())
            .map_err(|error| denied(state_dir, &format!("worldline_prepare_failed: {error}")))?;
        Ok(Self {
            root,
            state_dir: fs::canonicalize(state_dir).map_err(|source| ObserverError::Read {
                path: state_dir.into(),
                source,
            })?,
            work_item_id: work_item_id.into(),
            runtime: runtime.clone(),
            observation,
            plan,
            world,
            isolated: BTreeMap::new(),
        })
    }

    /// Resume only an operation whose durable plan still equals the current
    /// native WI and whose effect binding was already recorded by apply.
    /// A merely prepared operation must run its candidates in Docker again.
    pub fn resume(
        root: &Path,
        state_dir: &Path,
        work_item_id: &str,
        runtime: &RuntimeContext,
    ) -> Result<Self, ObserverError> {
        let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
        let observation = observe_offline_worldline_authority(&root, work_item_id, runtime)?;
        let plan = trusted_plan(&root, &observation)?;
        let world = OfflineWorldline::open(&root, state_dir)
            .map_err(|error| denied(state_dir, &format!("worldline_resume_failed: {error}")))?;
        let (recorded_plan, phase, recorded_binding) = world.recorded_state().map_err(|error| {
            denied(
                state_dir,
                &format!("worldline_recorded_state_failed: {error}"),
            )
        })?;
        if recorded_plan != plan {
            return Err(denied(state_dir, "worldline_resume_plan_mismatch"));
        }
        let mut isolated = BTreeMap::new();
        if phase == Phase::Prepared {
            let state_dir: &::std::path::Path = state_dir;
            let directory =
                Dir::open_ambient_dir(state_dir, ambient_authority()).map_err(|source| {
                    ObserverError::Read {
                        path: state_dir.into(),
                        source,
                    }
                })?;
            for branch in ["a", "b"] {
                let name = candidate_receipt_name(branch);
                let path = state_dir.join(name);
                if !path.exists() {
                    continue;
                }
                let bytes =
                    read_regular_cap_bounded(&directory, name, &path, CANDIDATE_RECEIPT_MAX_BYTES)?;
                let receipt: IsolatedCandidateReceipt = serde_json::from_slice(&bytes)
                    .map_err(|_| denied(&path, "worldline_candidate_receipt_invalid"))?;
                if receipt.schema_version != 1
                    || !receipt.image_id.starts_with("sha256:")
                    || receipt.binding.branch != branch
                    || !binding_matches_plan(&receipt.binding, &plan)
                    || world.candidate_binding(branch).ok().as_ref() != Some(&receipt.binding)
                {
                    return Err(denied(&path, "worldline_candidate_receipt_mismatch"));
                }
                isolated.insert(branch.into(), receipt.binding);
            }
        } else {
            let binding = recorded_binding
                .ok_or_else(|| denied(state_dir, "worldline_resume_binding_missing"))?;
            if !binding_matches_plan(&binding, &plan) {
                return Err(denied(state_dir, "worldline_resume_binding_mismatch"));
            }
            isolated.insert(binding.branch.clone(), binding);
        }
        Ok(Self {
            root,
            state_dir: fs::canonicalize(state_dir).map_err(|source| ObserverError::Read {
                path: state_dir.into(),
                source,
            })?,
            work_item_id: work_item_id.into(),
            runtime: runtime.clone(),
            observation,
            plan,
            world,
            isolated,
        })
    }

    /// Prepare one fixed synthetic document action using host configuration
    /// bound to the current authorized Contract. The caller supplies no host
    /// parameters or executable command.
    #[cfg(unix)]
    pub fn prepare_managed_document_action(
        root: &Path,
        work_item_id: &str,
        runtime: &RuntimeContext,
        branch: &str,
    ) -> Result<EffectBinding, ObserverError> {
        let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
        let current = observe_offline_worldline_authority(&root, work_item_id, runtime)?;
        let original_plan = trusted_plan(&root, &current)?;
        let root_path: &::std::path::Path = &root;
        let contract_path = root_path
            .join(".ai/work-items/active")
            .join(format!("{}.contract.json", work_item_id));
        let contract = read_json(&contract_path)?;
        let ai_path = root_path.join(".ai");
        let ai_path_ref: &::std::path::Path = &ai_path;
        let dir = Dir::open_ambient_dir(&ai_path, ambient_authority()).map_err(|source| {
            ObserverError::Read {
                path: ai_path.clone(),
                source,
            }
        })?;
        let config_path = ai_path_ref.join("worldline-docker-local.json");
        let bytes =
            read_regular_cap_bounded(&dir, "worldline-docker-local.json", &config_path, 4096)?;
        validated_local_config_digest(&contract, &current.contract_digest, &bytes)
            .ok_or_else(|| denied(&config_path, "worldline_config_binding_mismatch"))?;
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct Config {
            schema_version: u32,
            image_id: String,
            socket: PathBuf,
        }
        let config: Config = serde_json::from_slice(&bytes)
            .map_err(|_| denied(&config_path, "worldline_config_invalid"))?;
        if config.schema_version != 1 {
            return Err(denied(&config_path, "worldline_config_invalid"));
        }
        let isolation = DockerIsolation {
            image_id: config.image_id,
            socket: config.socket,
        };
        let state_dir = managed_offline_state_dir(&root, work_item_id)?;
        fs::create_dir_all(&state_dir).map_err(|source| ObserverError::Read {
            path: state_dir.clone(),
            source,
        })?;
        let mut world = Self::prepare(&root, &state_dir, work_item_id, runtime)?;
        if world.plan != original_plan {
            return Err(denied(&root, "worldline_authority_changed"));
        }
        world.run_candidate(branch, &isolation, &["sh", "-eu", "-c", "cat /candidate/document.md > /dev/null; printf 'Worldline reviewed synthetic document\\n' > /candidate/document.md"])
    }

    pub fn plan(&self) -> &OfflinePlan {
        &self.plan
    }

    #[cfg(unix)]
    pub fn run_candidate(
        &mut self,
        branch: &str,
        isolation: &cockpit_worldline::DockerIsolation,
        command: &[&str],
    ) -> Result<EffectBinding, ObserverError> {
        let binding = self
            .world
            .run_candidate_in_docker(branch, isolation, command)
            .map_err(|error| denied(&self.root, &format!("worldline_isolation_failed: {error}")))?;
        let name = candidate_receipt_name(branch);
        let state_dir: &::std::path::Path = &self.state_dir;
        let path = state_dir.join(name);
        let bytes = serde_json::to_vec(&IsolatedCandidateReceipt {
            schema_version: 1,
            image_id: isolation.image_id.clone(),
            binding: binding.clone(),
        })
        .map_err(|_| denied(&path, "worldline_candidate_receipt_encode_failed"))?;
        let directory =
            Dir::open_ambient_dir(&self.state_dir, ambient_authority()).map_err(|source| {
                ObserverError::Read {
                    path: self.state_dir.clone(),
                    source,
                }
            })?;
        write_cap_immutable(&directory, name, &path, &bytes)?;
        self.isolated.insert(branch.into(), binding.clone());
        Ok(binding)
    }

    /// Uses a candidate produced by this session's isolated runner or a
    /// binding already recorded in this operation's durable effect journal.
    /// The Core decision precedes the sole Git ref effect and its receipt.
    pub fn apply_selected(&self, branch: &str) -> Result<ManagedObjectEffectResult, ObserverError> {
        let selected = self
            .isolated
            .get(branch)
            .ok_or_else(|| denied(&self.state_dir, "worldline_isolated_candidate_missing"))?;
        let candidate_current =
            self.world.candidate_binding(branch).ok().as_ref() == Some(selected);
        let already_applied = self.world.reconcile().ok().is_some_and(|decision| {
            decision.phase == Phase::Applied && decision.operation == selected.operation
        });
        if (!candidate_current && !already_applied) || !binding_matches_plan(selected, &self.plan) {
            return Ok(ManagedObjectEffectResult::Blocked(
                ObjectExecutionRefusal::BindingMismatch,
            ));
        }
        let repository = self
            .observation
            .repository_id
            .parse::<Digest>()
            .map_err(|_| denied(&self.root, "worldline_repository_unavailable"))?;
        let policy = ConfiguredObjectPolicySession::synchronize(&self.root, &repository)
            .map_err(|_| denied(&self.root, "worldline_rule_unavailable"))?;
        if policy.synchronized_rule_absent() != Some(true)
            || policy.synchronized_identity().as_ref() != Some(&self.observation.rule_identity)
        {
            return Ok(ManagedObjectEffectResult::Blocked(
                ObjectExecutionRefusal::PolicyUnverified,
            ));
        }
        let actual = core_binding(&self.observation, selected)
            .ok_or_else(|| denied(&self.root, "worldline_effect_binding_invalid"))?;
        let authority = NativeWorldlineAuthority {
            root: &self.root,
            work_item_id: &self.work_item_id,
            runtime: &self.runtime,
            prepared: &self.observation,
            admitted: actual.clone(),
        };
        let mut sink = NativeWorldlineSink {
            root: &self.root,
            work_item_id: &self.work_item_id,
            runtime: &self.runtime,
            prepared: &self.observation,
            world: &self.world,
            selected,
        };
        let directory =
            Dir::open_ambient_dir(&self.state_dir, ambient_authority()).map_err(|source| {
                ObserverError::Read {
                    path: self.state_dir.clone(),
                    source,
                }
            })?;
        let journal = ManagedGitEffectAudit::new(&directory, &self.state_dir);
        let mut effect = RegisteredObjectEffect::new(
            actual.operation.clone(),
            Effect::Write,
            &authority,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&policy);
        let result = effect.execute(
            &self.root,
            ObjectExecutionOrigin::AuthenticatedTask,
            &actual,
        );
        if let ManagedObjectEffectResult::Recorded { evidence } = &result
            && persist_effect_receipt(self, selected, evidence).is_err()
        {
            return Ok(ManagedObjectEffectResult::AwaitingIndependentReceipt);
        }
        Ok(result)
    }
}

fn trusted_plan(
    root: &Path,
    observation: &OfflineWorldlineAuthorityObservation,
) -> Result<OfflinePlan, ObserverError> {
    let operation_input = serde_json::to_vec(&(
        "worldline.offline.operation.v1",
        &observation.repository_id,
        &observation.work_item_id,
        &observation.contract_digest,
        &observation.grant_id,
        &observation.scope_digest,
        &observation.rule_identity,
        &observation.base_commit,
        &observation.target_ref,
    ))
    .map_err(|_| denied(root, "worldline_operation_identity_unavailable"))?;
    Ok(OfflinePlan {
        work_item: observation.work_item_id.clone(),
        approval: observation.grant_id.to_string(),
        contract_digest: observation.contract_digest.to_string(),
        rule_digest: observation.rule_identity.to_string(),
        agent: observation.agent_actor.clone(),
        operation: Digest::sha256_bytes(&operation_input).to_string(),
        base: observation.base_commit.clone(),
        target_ref: observation.target_ref.clone(),
        document: observation.document.clone(),
        local_rule_remote: Some(observation.local_rule_remote.clone()),
        local_rule_ref: Some(observation.local_rule_ref.clone()),
        local_rule_tip: Some(observation.local_rule_tip.clone()),
        max_bytes: OFFLINE_DOCUMENT_MAX_BYTES,
        expires_at_unix: observation.expires_at_unix,
    })
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NativeEffectReceipt {
    schema_version: u32,
    repository_id: String,
    work_item_id: String,
    contract_digest: Digest,
    operation_id: Digest,
    target_ref: String,
    old_oid: String,
    new_oid: String,
    core_evidence: Digest,
}

fn effect_receipt_name(work_item_id: &str) -> String {
    format!("{work_item_id}.worldline-effect.json")
}

fn persist_effect_receipt(
    native: &NativeOfflineWorldline,
    selected: &EffectBinding,
    evidence: &Digest,
) -> Result<(), ObserverError> {
    let decision = native
        .world
        .reconcile()
        .map_err(|_| denied(&native.root, "worldline_receipt_unavailable"))?;
    let new_oid = decision
        .new_oid
        .ok_or_else(|| denied(&native.root, "worldline_receipt_unavailable"))?;
    if decision.phase != Phase::Applied
        || decision.operation != selected.operation
        || decision.old_oid != native.plan.base
        || cockpit_worldline::observe_dedicated_ref(&native.root, &native.plan.target_ref)
            .ok()
            .as_deref()
            != Some(new_oid.as_str())
    {
        return Err(denied(&native.root, "worldline_receipt_mismatch"));
    }
    let receipt = NativeEffectReceipt {
        schema_version: 1,
        repository_id: native.observation.repository_id.clone(),
        work_item_id: native.work_item_id.clone(),
        contract_digest: native.observation.contract_digest.clone(),
        operation_id: selected
            .operation
            .parse()
            .map_err(|_| denied(&native.root, "worldline_operation_invalid"))?,
        target_ref: native.plan.target_ref.clone(),
        old_oid: native.plan.base.clone(),
        new_oid,
        core_evidence: evidence.clone(),
    };
    let bytes = serde_json::to_vec(&receipt)
        .map_err(|_| denied(&native.root, "worldline_receipt_encode_failed"))?;
    let root = Dir::open_ambient_dir(&native.root, ambient_authority()).map_err(|source| {
        ObserverError::Read {
            path: native.root.clone(),
            source,
        }
    })?;
    let ai = create_and_open_cap_directory(&root, ".ai", &native.root.join(".ai"))?;
    let evidence_dir =
        create_and_open_cap_directory(&ai, "evidence", &native.root.join(".ai/evidence"))?;
    let name = effect_receipt_name(&native.work_item_id);
    let path = native.root.join(".ai/evidence").join(&name);
    write_cap_immutable(&evidence_dir, &name, &path, &bytes)?;
    let readback = read_regular_cap_bounded(&evidence_dir, &name, &path, 4096)?;
    if readback != bytes {
        return Err(denied(&path, "worldline_receipt_readback_mismatch"));
    }
    Ok(())
}

/// Canonical WI projection uses a separate immutable receipt and the live ref.
/// A missing or inconsistent receipt never turns a changed ref into success.
pub(crate) fn observe_effect_projection(
    root: &Path,
    contract: &Contract,
    contract_digest: &Digest,
    old_oid: &str,
) -> Option<WorldlineEffectProjection> {
    if contract.requested_operation.as_deref() != Some(OPERATION) {
        return None;
    }
    let target_ref = format!("refs/worldline/offline/{}", contract.work_item_id);
    let old_oid = old_oid.to_owned();
    let live = cockpit_worldline::observe_dedicated_ref(root, &target_ref).ok();
    let receipt = (|| {
        let pin = PinnedRoot::open(root).ok()?;
        let ai =
            open_optional_cap_directory_nofollow(&pin.directory().ok()?, ".ai", &root.join(".ai"))
                .ok()??;
        let evidence =
            open_optional_cap_directory_nofollow(&ai, "evidence", &root.join(".ai/evidence"))
                .ok()??;
        let name = effect_receipt_name(&contract.work_item_id);
        let bytes = read_regular_cap_bounded(
            &evidence,
            &name,
            &root.join(".ai/evidence").join(&name),
            4096,
        )
        .ok()?;
        pin.require_current().ok()?;
        let receipt: NativeEffectReceipt = serde_json::from_slice(&bytes).ok()?;
        Some((receipt, Digest::sha256_bytes(&bytes)))
    })();
    let (state, operation_id, new_oid, receipt_digest, human_action_required) = match receipt {
        Some((receipt, digest))
            if receipt.schema_version == 1
                && receipt.repository_id == contract.repository_id
                && receipt.work_item_id == contract.work_item_id
                && receipt.contract_digest == *contract_digest
                && receipt.target_ref == target_ref
                && receipt.old_oid == old_oid
                && live.as_deref() == Some(receipt.new_oid.as_str()) =>
        {
            (
                "applied",
                Some(receipt.operation_id),
                Some(receipt.new_oid),
                Some(digest),
                false,
            )
        }
        Some(_) => ("uncertain", None, None, None, true),
        None if live.as_deref() == Some(old_oid.as_str()) => {
            ("not_applied", None, None, None, false)
        }
        None => ("uncertain", None, None, None, true),
    };
    Some(WorldlineEffectProjection {
        state: state.into(),
        operation_id,
        target_ref,
        old_oid,
        new_oid,
        receipt_digest,
        human_action_required,
    })
}

fn binding_matches_plan(binding: &EffectBinding, plan: &OfflinePlan) -> bool {
    binding.work_item == plan.work_item
        && binding.approval == plan.approval
        && binding.contract_digest == plan.contract_digest
        && binding.rule_digest == plan.rule_digest
        && binding.agent == plan.agent
        && binding.operation == plan.operation
        && (binding.branch == "a" || binding.branch == "b")
        && binding.base == plan.base
        && binding.target_ref == plan.target_ref
        && binding.byte_count <= plan.max_bytes
}

fn same_live(
    prepared: &OfflineWorldlineAuthorityObservation,
    live: &OfflineWorldlineAuthorityObservation,
) -> bool {
    prepared.repository_id == live.repository_id
        && prepared.work_item_id == live.work_item_id
        && prepared.contract_digest == live.contract_digest
        && prepared.grant_id == live.grant_id
        && prepared.scope_digest == live.scope_digest
        && prepared.agent_actor == live.agent_actor
        && prepared.expires_at_unix == live.expires_at_unix
        && prepared.base_commit == live.base_commit
        && prepared.document == live.document
        && prepared.target_ref == live.target_ref
        && prepared.rule_identity == live.rule_identity
        && prepared.local_rule_remote == live.local_rule_remote
        && prepared.local_rule_ref == live.local_rule_ref
        && prepared.local_rule_tip == live.local_rule_tip
}

fn core_binding(
    observation: &OfflineWorldlineAuthorityObservation,
    selected: &EffectBinding,
) -> Option<ObjectExecutionBinding> {
    let attempt_digest = Digest::sha256_bytes(selected.operation.as_bytes());
    let attempt = u128::from_str_radix(&attempt_digest.as_str()[7..39], 16).ok()?;
    Some(ObjectExecutionBinding {
        repository: observation.repository_id.parse().ok()?,
        work_item: Digest::sha256_bytes(observation.work_item_id.as_bytes()),
        actor: Digest::sha256_bytes(observation.agent_actor.as_bytes()),
        attempt: NonZeroU128::new(attempt)?,
        scope: observation.scope_digest.clone(),
        effect: Effect::Write,
        operation: selected.operation.parse().ok()?,
        object: selected.document_digest.parse().ok()?,
        destination: None,
    })
}

fn core_rules(observation: &OfflineWorldlineAuthorityObservation) -> ObjectExecutionRuleBinding {
    ObjectExecutionRuleBinding {
        product_policy: Digest::sha256_bytes(
            b"worldline.offline.local-document.v0.6.max-bytes-128",
        ),
        effective_project_rule: None,
        authority: RuleAuthorityVersion {
            epoch: 1,
            snapshot: observation.rule_identity.clone(),
        },
    }
}

struct NativeWorldlineAuthority<'a> {
    root: &'a Path,
    work_item_id: &'a str,
    runtime: &'a RuntimeContext,
    prepared: &'a OfflineWorldlineAuthorityObservation,
    admitted: ObjectExecutionBinding,
}

impl ObjectEffectAuthority for NativeWorldlineAuthority<'_> {
    fn current(&self, _: &ObjectExecutionBinding) -> ObjectEffectAuthorization {
        let Ok(live) =
            observe_offline_worldline_authority(self.root, self.work_item_id, self.runtime)
        else {
            return ObjectEffectAuthorization::Unverified;
        };
        if !same_live(self.prepared, &live) {
            return ObjectEffectAuthorization::Withdrawn;
        }
        ObjectEffectAuthorization::Current {
            admitted: Box::new(self.admitted.clone()),
            reviewed_rules: core_rules(self.prepared),
            live_rules: core_rules(&live),
            host: HostEvidence::Current {
                execution: ExecutionPath::Enforced,
                rule_authority: RuleAuthority::BuiltIn,
            },
        }
    }
}

struct NativeWorldlineSink<'a> {
    root: &'a Path,
    work_item_id: &'a str,
    runtime: &'a RuntimeContext,
    prepared: &'a OfflineWorldlineAuthorityObservation,
    world: &'a OfflineWorldline,
    selected: &'a EffectBinding,
}

impl ObjectEffectSink for NativeWorldlineSink<'_> {
    fn commit_if_current(&mut self, _: &BoundObjectEffect<'_>) -> ObjectEffectCommit {
        lifecycle_lock_guard::read_committed(self.root, self.work_item_id, |_| {
            let live =
                observe_offline_worldline_authority(self.root, self.work_item_id, self.runtime)?;
            if !same_live(self.prepared, &live) {
                return Ok(ObjectEffectCommit::RejectedBeforeEffect);
            }
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| denied(self.root, "worldline_clock_unavailable"))?;
            Ok(commit_local_ref(self.world, self.selected, now.as_secs()))
        })
        .unwrap_or(ObjectEffectCommit::OutcomeUnknown)
    }

    fn observe_exact_receipt(&self, call: &BoundObjectEffect<'_>) -> Option<ObjectEffectReceipt> {
        let decision = self.world.reconcile().ok()?;
        if decision.phase != Phase::Applied || decision.operation != self.selected.operation {
            return None;
        }
        let bytes = serde_json::to_vec(&(
            "worldline.offline.local-ref-receipt.v1",
            call.receipt_binding(),
            &decision,
        ))
        .ok()?;
        Some(ObjectEffectReceipt::new(
            call.attempt(),
            call.receipt_binding().clone(),
            Digest::sha256_bytes(&bytes),
        ))
    }
}

fn commit_local_ref(
    world: &OfflineWorldline,
    selected: &EffectBinding,
    now: u64,
) -> ObjectEffectCommit {
    match world.apply(selected, now, false) {
        Ok(decision) if decision.phase == Phase::Applied => ObjectEffectCommit::Attempted,
        Ok(decision) if decision.phase == Phase::NotApplied => {
            ObjectEffectCommit::RejectedBeforeEffect
        }
        Ok(_) | Err(WorldlineError::Uncertain) => ObjectEffectCommit::OutcomeUnknown,
        Err(
            WorldlineError::BindingMismatch
            | WorldlineError::AdmissionDenied
            | WorldlineError::StaleBase
            | WorldlineError::OperationConflict
            | WorldlineError::InvalidPlan(_),
        ) => ObjectEffectCommit::RejectedBeforeEffect,
        Err(_) => ObjectEffectCommit::OutcomeUnknown,
    }
}

const OPERATION: &str = "worldline.offline";

/// A read-only observation of one native WI. It is not an effect grant.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OfflineWorldlineAuthorityObservation {
    pub repository_id: String,
    pub work_item_id: String,
    pub contract_digest: Digest,
    pub status_digest: Digest,
    pub grant_id: Digest,
    pub scope_digest: Digest,
    pub agent_actor: String,
    pub expires_at_unix: u64,
    pub base_commit: String,
    pub document: String,
    pub target_ref: String,
    pub rule_identity: Digest,
    pub local_rule_remote: String,
    pub local_rule_ref: String,
    pub local_rule_tip: String,
}

pub fn observe_offline_worldline_authority(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<OfflineWorldlineAuthorityObservation, ObserverError> {
    validate_work_item_id(work_item_id)?;
    let status = work_item_status_snapshot_with_runtime(root, work_item_id, runtime)?;
    let assessment = status
        .task_authorization
        .as_ref()
        .map(|grant| {
            assess_task_authorization(
                root,
                work_item_id,
                &TaskAuthorizationRequest {
                    schema_version: 1,
                    caller: TaskAuthorizationCaller {
                        schema_version: 1,
                        actor: grant.agent_actor.clone(),
                        authority_source: grant.authority_source.clone(),
                        assurance: grant.assurance,
                    },
                    action: "modify_source".into(),
                    paths: vec!["document.md".into()],
                    public_target: None,
                },
                runtime,
            )
            .map_err(|_| denied(root, "worldline_owner_review_missing"))
        })
        .transpose()?;
    lifecycle_lock_guard::read_committed(root, work_item_id, |root| {
        let contract_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.contract.json"));
        let metadata =
            fs::symlink_metadata(&contract_path).map_err(|source| ObserverError::Read {
                path: contract_path.clone(),
                source,
            })?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            return Err(denied(&contract_path, "worldline_contract_unavailable"));
        }
        let document = read_contract_document(&contract_path)?;
        let contract = document.contract;
        if contract.requested_operation.as_deref() != Some(OPERATION) {
            return Err(denied(&contract_path, "worldline_operation_not_declared"));
        }
        if contract.work_item_id != work_item_id
            || contract.repository_id != status.repository_id
            || status.work_item_id != work_item_id
            || status.source_digests.get("contract") != Some(&document.digest)
        {
            return Err(denied(&contract_path, "worldline_contract_changed"));
        }
        let summary_path = root
            .join(".ai/work-items/active")
            .join(format!("{work_item_id}.summary.json"));
        let summary_metadata =
            fs::symlink_metadata(&summary_path).map_err(|source| ObserverError::Read {
                path: summary_path.clone(),
                source,
            })?;
        if !summary_metadata.is_file() || summary_metadata.file_type().is_symlink() {
            return Err(denied(&summary_path, "worldline_checkpoint_unavailable"));
        }
        let summary = read_json(&summary_path)?;
        let summary_digest = cockpit_protocol::digest_json(&summary).map_err(|error| {
            denied(
                &summary_path,
                &format!("worldline_checkpoint_invalid: {error}"),
            )
        })?;
        if summary["checkpointContractDigest"] != document.digest.as_str()
            || summary["preflightContractDigest"] != document.digest.as_str()
            || summary["checkpointCount"] != 1
            || summary["workItemId"] != work_item_id
            || summary["repositoryId"] != status.repository_id
            || status.source_digests.get("summary") != Some(&summary_digest)
        {
            return Err(denied(&summary_path, "worldline_checkpoint_changed"));
        }
        if contract.authority != "authorized"
            || contract.state.as_deref() != Some("implementation_active")
            || status.lifecycle_phase != "checkpointed"
            || status.blocking
            || status.human_decision_required
        {
            return Err(denied(&contract_path, "worldline_start_not_admitted"));
        }
        if contract.scope != ["document.md"]
            || contract.base_revision != status.base_commit
            || contract.base_revision.len() != 40
            || !contract
                .base_revision
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(denied(&contract_path, "worldline_fixture_outside_scope"));
        }
        let policy = contract
            .task_authorization_policy()
            .map_err(|_| denied(&contract_path, "worldline_owner_review_missing"))?
            .ok_or_else(|| denied(&contract_path, "worldline_owner_review_missing"))?;
        let reviewed = status.task_authorization.as_ref().is_some_and(|grant| {
            grant.state == "active"
                && grant.grant_id.is_some()
                && grant.scope_digest.is_some()
                && grant.agent_actor == policy.agent_actor
                && grant.authority_source == policy.authority_source
        });
        if !reviewed
            || !policy
                .allowed_actions
                .iter()
                .any(|action| action == "modify_source")
            || !assessment.as_ref().is_some_and(|assessment| {
                assessment.authorized
                    && assessment.authority.as_ref() == status.task_authorization.as_ref()
            })
        {
            return Err(denied(&contract_path, "worldline_owner_review_missing"));
        }
        let grant = status
            .task_authorization
            .as_ref()
            .ok_or_else(|| denied(&contract_path, "worldline_owner_review_missing"))?;
        let grant_id = grant
            .grant_id
            .clone()
            .ok_or_else(|| denied(&contract_path, "worldline_owner_review_missing"))?;
        let scope_digest = grant
            .scope_digest
            .clone()
            .ok_or_else(|| denied(&contract_path, "worldline_owner_review_missing"))?;
        let expires_at_unix = policy
            .expires_at
            .as_deref()
            .and_then(|value| DateTime::parse_from_rfc3339(value).ok())
            .and_then(|value| value.timestamp().try_into().ok())
            .ok_or_else(|| denied(&contract_path, "worldline_bounded_expiry_missing"))?;
        let repository = status
            .repository_id
            .parse::<Digest>()
            .map_err(|_| denied(&contract_path, "worldline_rule_unavailable"))?;
        let (_, transport) = observe_configured_local_rule_transport(root)
            .map_err(|_| denied(&contract_path, "worldline_rule_unavailable"))?;
        if transport.repository_id != status.repository_id {
            return Err(denied(&contract_path, "worldline_rule_unavailable"));
        }
        let session = ConfiguredObjectPolicySession::synchronize(root, &repository)
            .map_err(|_| denied(&contract_path, "worldline_rule_unavailable"))?;
        let target = session
            .configured_publication_target()
            .ok_or_else(|| denied(&contract_path, "worldline_rule_unavailable"))?;
        let identity = session
            .synchronized_identity()
            .ok_or_else(|| denied(&contract_path, "worldline_rule_unavailable"))?;
        let tip = session
            .synchronized_tip()
            .ok_or_else(|| denied(&contract_path, "worldline_rule_unavailable"))?;
        if target.repository != transport.endpoint.as_str()
            || target.base_branch != transport.full_ref
        {
            return Err(denied(&contract_path, "worldline_rule_unavailable"));
        }
        Ok(OfflineWorldlineAuthorityObservation {
            repository_id: contract.repository_id,
            work_item_id: work_item_id.into(),
            contract_digest: document.digest,
            status_digest: status.status_digest.clone(),
            grant_id,
            scope_digest,
            agent_actor: grant.agent_actor.clone(),
            expires_at_unix,
            base_commit: contract.base_revision,
            document: "document.md".into(),
            target_ref: format!("refs/worldline/offline/{work_item_id}"),
            rule_identity: identity,
            local_rule_remote: transport.url,
            local_rule_ref: transport.full_ref,
            local_rule_tip: tip,
        })
    })
}

fn denied(path: &Path, reason: &str) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: reason.into(),
    }
}
