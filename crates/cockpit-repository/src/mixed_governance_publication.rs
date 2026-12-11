use super::*;
use crate::evidence_store::{
    read_cap_file_nofollow_bounded, sync_cap_directory, write_cap_immutable_checked,
};
use crate::legacy_closeout_source::directory_identity;
use cockpit_protocol::TaskAuthorizationCaller;
use serde::{Deserialize, Serialize};
use std::io::ErrorKind;

#[path = "mixed_governance_publication_rule.rs"]
mod rule;
use rule::{mixed_governance_publication_route, mixed_terminal_receipt_missing};

const INTENT_LIMIT: u64 = 16 * 1024;
const RECEIPT_LIMIT: u64 = 128 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Intent {
    schema_version: u32,
    binding: Digest,
    prior_summary: Digest,
    final_summary: Digest,
    recorded_at: String,
    target_name: String,
    receipt_digest: Digest,
    receipt_preexisting: bool,
}

pub(super) struct Context<'a> {
    pub(super) lock: &'a crate::LifecycleLockGuard,
    pub(super) runtime: &'a RuntimeContext,
    pub(super) caller: Option<&'a TaskAuthorizationCaller>,
}

struct Area {
    dir: cap_std::fs::Dir,
    path: std::path::PathBuf,
    name: String,
}

fn state(path: &Path, message: &str) -> ObserverError {
    ObserverError::State {
        path: path.into(),
        message: message.into(),
    }
}

pub(super) fn is_request(controls: &Value) -> bool {
    controls
        .as_object()
        .is_some_and(|fields| fields.len() > 1 && fields.contains_key("decisionEvidence"))
}

fn area(
    lock: &crate::LifecycleLockGuard,
    wi: &str,
    create: bool,
) -> Result<Option<Area>, ObserverError> {
    Ok(lock
        .private_publication_intents(create)?
        .map(|(dir, root)| {
            let name = format!("{wi}.mixed-governance-intent.json");
            let path = root.join(&name);
            Area { dir, path, name }
        }))
}

fn read_optional(
    dir: &cap_std::fs::Dir,
    name: &str,
    path: &Path,
    limit: u64,
) -> Result<Option<Vec<u8>>, ObserverError> {
    match read_cap_file_nofollow_bounded(dir, name, path, limit) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(ObserverError::Read { source, .. }) if source.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

impl Area {
    fn read(&self) -> Result<Option<Vec<u8>>, ObserverError> {
        read_optional(&self.dir, &self.name, &self.path, INTENT_LIMIT)
    }
    fn clear_exact(&self, original: &[u8]) -> Result<(), ObserverError> {
        if self.read()?.as_deref() != Some(original) {
            return Err(state(&self.path, "mixed_governance_intent_changed"));
        }
        self.dir
            .remove_file(&self.name)
            .map_err(|source| ObserverError::Read {
                path: self.path.clone(),
                source,
            })?;
        sync_cap_directory(&self.dir, &self.path)
    }
}

pub(super) fn require_no_pending(
    lock: &crate::LifecycleLockGuard,
    wi: &str,
) -> Result<(), ObserverError> {
    if let Some(area) = area(lock, wi, false)?
        && area.read()?.is_some()
    {
        return Err(state(
            &area.path,
            "mixed_governance_publication_pending: retry the original mixed controls or preserve evidence and retire this Work Item",
        ));
    }
    Ok(())
}

pub(super) fn refine_admission_refusal(
    root: &Path,
    wi: &str,
    lock: &crate::LifecycleLockGuard,
    refusal: ObserverError,
) -> ObserverError {
    let check = || -> Result<bool, ObserverError> {
        let ObserverError::Read { path, source } = &refusal else {
            return Ok(false);
        };
        if source.kind() != ErrorKind::NotFound {
            return Ok(false);
        }
        let Some(area) = area(lock, wi, false)? else {
            return Ok(false);
        };
        let Some(bytes) = area.read()? else {
            return Ok(false);
        };
        crate::reject_duplicate_json_keys(&bytes).map_err(|error| state(&area.path, &error))?;
        let intent: Intent = serde_json::from_slice(&bytes)
            .map_err(|error| state(&area.path, &error.to_string()))?;
        if intent.schema_version != 1
            || Path::new(&intent.target_name)
                .file_name()
                .and_then(|value| value.to_str())
                != Some(intent.target_name.as_str())
            || *path != root.join(".ai/decisions").join(&intent.target_name)
        {
            return Ok(false);
        }
        let destinations = OwnerReviewDestinations::open(root)?;
        destinations.require_current(lock, wi)?;
        let committed =
            Digest::sha256_bytes(&destinations.read_summary(wi)?) == intent.final_summary;
        let still_missing = read_optional(
            &destinations.decisions,
            &intent.target_name,
            path,
            RECEIPT_LIMIT,
        )?
        .is_none();
        Ok(mixed_terminal_receipt_missing!(
            committed,
            still_missing,
            area.read()?.as_deref() == Some(&bytes)
        ))
    };
    if matches!(check(), Ok(true)) {
        return state(
            Path::new(".ai/decisions"),
            &format!(
                "mixed_governance_terminal_receipt_missing: Work Item {wi} has the committed Summary but its exact review receipt is missing. Preserve existing records. Only restore the verified original receipt, or explicitly retire this Work Item with current authority. Do not recreate the receipt from this request."
            ),
        );
    }
    refusal
}

fn request_binding(
    root: &Path,
    wi: &str,
    controls: &Value,
    evidence: &PreflightDecisionEvidence,
    destinations: &OwnerReviewDestinations,
    context: &Context<'_>,
) -> Result<Digest, ObserverError> {
    destinations.require_current(context.lock, wi)?;
    crate::require_current_action_admission_with_caller(
        root,
        wi,
        "record_governance_controls",
        context.runtime,
        context.caller,
    )?;
    let current = crate::work_item_status_snapshot_with_runtime(root, wi, context.runtime)?;
    if current.work_item_id != wi
        || current.repository_id != evidence.repository_id
        || current.source_digests.get("contract") != Some(&evidence.contract_digest)
        || current.snapshot_digest != evidence.repository_snapshot_digest
    {
        return Err(state(
            root,
            "mixed_governance_current_preflight_binding_changed",
        ));
    }
    let grant = current
        .task_authorization
        .as_ref()
        .map(|value| (&value.grant_id, &value.scope_digest));
    cockpit_protocol::digest_json(&(
        "ai-cockpit:mixed-governance:v1",
        &current.repository_id,
        wi,
        &current.snapshot_digest,
        directory_identity(root, &destinations.decisions)?,
        directory_identity(root, &destinations.active)?,
        controls,
        context.runtime,
        context.caller,
        grant,
    ))
    .map_err(|error| state(root, &error.to_string()))
}

pub(super) struct SummaryUpdate<'a> {
    pub(super) original: &'a [u8],
    pub(super) proposed: Value,
}

pub(super) fn publish(
    root: &Path,
    wi: &str,
    controls: &Value,
    evidence: &PreflightDecisionEvidence,
    receipt_value: &Value,
    summary_update: SummaryUpdate<'_>,
    context: Context<'_>,
) -> Result<Value, ObserverError> {
    let SummaryUpdate {
        original: original_summary,
        proposed: mut proposed_summary,
    } = summary_update;
    let destinations = OwnerReviewDestinations::open(root)?;
    let binding = request_binding(root, wi, controls, evidence, &destinations, &context)?;
    let previous = Digest::sha256_bytes(original_summary);
    let decision_parent = root.join(".ai/decisions");
    let canonical = format!("{wi}.preflight-review.json");
    let receipt_hash = cockpit_protocol::digest_json(receipt_value)
        .map_err(|error| state(root, &error.to_string()))?;
    let suffix = receipt_hash
        .as_str()
        .strip_prefix("sha256:")
        .ok_or_else(|| state(root, "mixed_governance_receipt_digest_invalid"))?;
    let suffixed = format!("{wi}.preflight-review.{suffix}.json");
    let receipt_bytes = serde_json::to_vec_pretty(receipt_value)
        .map_err(|error| state(root, &error.to_string()))?;
    if receipt_bytes.len() as u64 > RECEIPT_LIMIT {
        return Err(state(root, "mixed_governance_receipt_too_large"));
    }
    let receipt_digest = Digest::sha256_bytes(&receipt_bytes);
    let read_receipt = |name: &str| {
        read_optional(
            &destinations.decisions,
            name,
            &decision_parent.join(name),
            RECEIPT_LIMIT,
        )
    };
    let before_value = crate::parse_governance_json(root, original_summary)?;
    let already_projected = before_value.get("decisionEvidence") == Some(receipt_value)
        && controls.as_object().is_some_and(|fields| {
            fields.iter().all(|(key, value)| {
                key == "decisionEvidence"
                    || if value.is_null() {
                        before_value.get(key).is_none()
                    } else {
                        before_value.get(key) == Some(value)
                    }
            })
        });
    let prior_record = match area(context.lock, wi, false)? {
        Some(area) => area.read()?.map(|bytes| (area, bytes)),
        None => None,
    };
    let (area, plan, journal, target) = if let Some((area, bytes)) = prior_record {
        crate::reject_duplicate_json_keys(&bytes).map_err(|error| state(&area.path, &error))?;
        let plan: Intent = serde_json::from_slice(&bytes)
            .map_err(|error| state(&area.path, &error.to_string()))?;
        if plan.schema_version != 1
            || plan.binding != binding
            || plan.receipt_digest != receipt_digest
            || chrono::DateTime::parse_from_rfc3339(&plan.recorded_at).is_err()
            || (plan.target_name != canonical && plan.target_name != suffixed)
        {
            return Err(state(
                &area.path,
                "mixed_governance_intent_binding_changed: preserve the old evidence",
            ));
        }
        let target = read_receipt(&plan.target_name)?;
        (area, plan, bytes, target)
    } else {
        let canonical_bytes = read_receipt(&canonical)?;
        let name = if canonical_bytes
            .as_ref()
            .is_some_and(|bytes| bytes != &receipt_bytes)
        {
            suffixed.clone()
        } else {
            canonical.clone()
        };
        let target = if name == canonical {
            canonical_bytes
        } else {
            read_receipt(&name)?
        };
        if let Some(existing) = &target {
            if existing == &receipt_bytes && already_projected {
                return Ok(before_value);
            }
            if name != canonical
                || existing != &receipt_bytes
                || before_value.get("decisionEvidence") != Some(receipt_value)
            {
                return Err(state(
                    &decision_parent.join(name),
                    "mixed_governance_legacy_receipt_unbound: preserve the old evidence",
                ));
            }
        }
        let recorded_at = chrono::Utc::now().to_rfc3339();
        proposed_summary["updatedAt"] = serde_json::json!(&recorded_at);
        let after_bytes = serde_json::to_vec_pretty(&proposed_summary)
            .map_err(|error| state(root, &error.to_string()))?;
        let plan = Intent {
            schema_version: 1,
            binding: binding.clone(),
            prior_summary: previous.clone(),
            final_summary: Digest::sha256_bytes(&after_bytes),
            recorded_at,
            target_name: name,
            receipt_digest,
            receipt_preexisting: target.is_some(),
        };
        let area = area(context.lock, wi, true)?
            .ok_or_else(|| state(root, "mixed_governance_private_intent_unavailable"))?;
        let bytes =
            serde_json::to_vec(&plan).map_err(|error| state(&area.path, &error.to_string()))?;
        #[cfg(test)]
        cut_at("before-intent");
        write_cap_immutable_checked(&area.dir, &area.name, &area.path, &bytes, || {
            destinations.require_current(context.lock, wi)?;
            if destinations.read_summary(wi)? != original_summary {
                return Err(state(root, "mixed_governance_predecessor_changed"));
            }
            Ok(())
        })?;
        cut_at("intent");
        (area, plan, bytes, target)
    };

    let target_exact = target.as_ref().is_some_and(|bytes| bytes == &receipt_bytes);
    let route = mixed_governance_publication_route!(
        plan.binding == binding && (!plan.receipt_preexisting || target_exact),
        previous == plan.prior_summary,
        previous == plan.final_summary,
        target.is_none(),
        target_exact
    );
    let require_binding = || {
        if request_binding(root, wi, controls, evidence, &destinations, &context)? != binding
            || area.read()?.as_deref() != Some(&journal)
        {
            return Err(state(&area.path, "mixed_governance_intent_binding_changed"));
        }
        Ok(())
    };
    if route.2 {
        require_binding()?;
        if destinations.read_summary(wi)? != original_summary
            || read_receipt(&plan.target_name)?.as_deref() != Some(&receipt_bytes)
        {
            return Err(state(&area.path, "mixed_governance_terminal_changed"));
        }
        area.clear_exact(&journal)?;
        return Ok(before_value);
    }
    if !route.1 {
        return Err(state(
            &area.path,
            "mixed_governance_publication_prefix_unknown: preserve evidence and retire the original request",
        ));
    }
    proposed_summary["updatedAt"] = serde_json::json!(&plan.recorded_at);
    let after = serde_json::to_vec_pretty(&proposed_summary)
        .map_err(|error| state(root, &error.to_string()))?;
    if Digest::sha256_bytes(&after) != plan.final_summary {
        return Err(state(&area.path, "mixed_governance_candidate_changed"));
    }
    if route.0 {
        let path = decision_parent.join(&plan.target_name);
        #[cfg(test)]
        cut_at("before-receipt");
        write_cap_immutable_checked(
            &destinations.decisions,
            &plan.target_name,
            &path,
            &receipt_bytes,
            || {
                require_binding()?;
                if destinations.read_summary(wi)? != original_summary
                    || read_receipt(&plan.target_name)?.is_some()
                {
                    return Err(state(
                        &path,
                        "mixed_governance_receipt_or_predecessor_changed",
                    ));
                }
                Ok(())
            },
        )?;
    }
    cut_at("receipt");
    #[cfg(test)]
    cut_at("before-summary");
    destinations.publish_summary(context.lock, wi, original_summary, &after, &|| {
        require_binding()?;
        if read_receipt(&plan.target_name)?.as_deref() != Some(&receipt_bytes) {
            return Err(state(&area.path, "mixed_governance_receipt_changed"));
        }
        Ok(())
    })?;
    cut_at("summary");
    if destinations.read_summary(wi)? != after
        || read_receipt(&plan.target_name)?.as_deref() != Some(&receipt_bytes)
    {
        return Err(state(&area.path, "mixed_governance_terminal_changed"));
    }
    area.clear_exact(&journal)?;
    Ok(proposed_summary)
}

fn cut_at(phase: &str) {
    #[cfg(test)]
    tests::cut_at(phase);
    #[cfg(not(test))]
    let _ = phase;
}

#[cfg(test)]
#[path = "mixed_governance_publication_tests.rs"]
mod tests;
