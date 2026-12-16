use super::{
    Contract, read_contract_document, repository_id, snapshot_digest, task_authorization,
    validate_work_item_id, verification_input_snapshot,
};
use cockpit_core::Digest;
use cockpit_git::with_read_only_observation;
use cockpit_protocol::{RuntimeContext, TaskAuthorizationCaller};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub struct LinkedImplementerRecipient {
    root: PathBuf,
    work_item_id: String,
    contract_file_digest: Digest,
}

impl LinkedImplementerRecipient {
    pub fn capture(
        root: &Path,
        work_item_id: &str,
        caller: Option<&TaskAuthorizationCaller>,
    ) -> Option<Self> {
        caller?;
        with_read_only_observation(|| {
            validate_work_item_id(work_item_id).ok()?;
            let root = root.canonicalize().ok()?;
            let document = read_contract_document(&contract_path(&root, work_item_id)).ok()?;
            if !matches_subject(&root, work_item_id, &document.contract)
                || document
                    .contract
                    .task_authorization_policy()
                    .ok()??
                    .agent_actor
                    != caller?.actor
            {
                return None;
            }
            Some(Self {
                root,
                work_item_id: work_item_id.into(),
                contract_file_digest: document.file_digest,
            })
        })
    }

    pub fn annotate(
        self,
        runtime: &RuntimeContext,
        caller: Option<&TaskAuthorizationCaller>,
        plan: &mut Value,
    ) {
        if let Some(notice) = with_read_only_observation(|| self.observe(runtime, caller, plan)) {
            plan["implementerNotices"] = json!([notice]);
        }
    }

    fn observe(
        &self,
        runtime: &RuntimeContext,
        caller: Option<&TaskAuthorizationCaller>,
        plan: &Value,
    ) -> Option<Value> {
        let caller = caller?;
        let authorize = || {
            task_authorization::require_task_caller(
                &self.root,
                &self.work_item_id,
                "run_verification",
                runtime,
                Some(caller),
            )
            .ok()
        };
        if plan["state"] != "planned"
            || plan["processesSpawned"] != 0
            || plan["workItemId"].as_str() != Some(&self.work_item_id)
            || plan["repositoryId"] != repository_id(&self.root).to_string()
            || plan["runtimeDigest"] != runtime.runtime_digest.to_string()
        {
            return None;
        }
        let path = contract_path(&self.root, &self.work_item_id);
        let document = read_contract_document(&path).ok()?;
        if document.file_digest != self.contract_file_digest
            || !matches_subject(&self.root, &self.work_item_id, &document.contract)
            || document
                .contract
                .task_authorization_policy()
                .ok()?
                .is_none()
        {
            return None;
        }
        authorize()?;
        let snapshot = verification_input_snapshot(&self.root, Some(&self.work_item_id)).ok()?;
        let digest = snapshot_digest(&snapshot).ok()?;
        if plan["repositorySnapshotDigest"] != digest.to_string() {
            return None;
        }
        let before =
            super::project_governance::linked_submission_binding(&self.root, &path, &digest)
                .ok()?;
        let finding = super::project_governance::observe_linked_implementation_notice(
            &self.root,
            &document.contract,
            &snapshot,
        )
        .ok()??;
        if finding.project_policy_digest != before.project_policy_digest {
            return None;
        }
        let current = verification_input_snapshot(&self.root, Some(&self.work_item_id)).ok()?;
        let after = super::project_governance::linked_submission_binding(
            &self.root,
            &path,
            &snapshot_digest(&current).ok()?,
        )
        .ok()?;
        if before != after
            || read_contract_document(&path).ok()?.file_digest != self.contract_file_digest
        {
            return None;
        }
        authorize()?;
        Some(json!({
            "kind": "linked_declaration_stale",
            "workItemId": self.work_item_id,
            "reference": finding.reference,
            "declaration": finding.declaration,
            "declarationInScope": super::declared_scope_allows_path(
                &document.contract.scope,
                &document.contract.out_of_scope,
                finding.declaration,
            ),
            "projectPolicyDigest": finding.project_policy_digest,
        }))
    }
}

fn contract_path(root: &Path, work_item_id: &str) -> PathBuf {
    root.join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"))
}

fn matches_subject(root: &Path, work_item_id: &str, contract: &Contract) -> bool {
    contract.work_item_id == work_item_id
        && contract.repository_id == repository_id(root).to_string()
}
