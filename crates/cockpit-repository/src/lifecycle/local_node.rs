use super::*;

#[derive(Clone, Debug)]
pub struct LocalNodeCandidate {
    execution_id: String,
    node_id: String,
    parent_attempt_id: String,
    fact_id: String,
    parent_receipt: serde_json::Value,
}

impl LocalNodeCandidate {
    pub fn node_id(&self) -> &str {
        &self.node_id
    }
    pub fn projection(&self) -> serde_json::Value {
        serde_json::json!({"nodeId":self.node_id,"parentAttemptId":self.parent_attempt_id,
            "nodeFactId":self.fact_id,"executionId":self.execution_id,"assurance":"self_declared","producer":"native_local"})
    }
}

#[derive(Clone, Debug)]
pub struct LocalNodeDecision {
    pub node_id: String,
    pub reason: &'static str,
    pub fresh_required: bool,
    pub candidate: Option<LocalNodeCandidate>,
}

pub(super) fn local_node_error(root: &Path, message: &str) -> ObserverError {
    ObserverError::State {
        path: root.join(".ai/evidence"),
        message: message.into(),
    }
}

fn local_fact_directory(
    root: &Path,
    wi: &str,
    create: bool,
) -> Result<cap_std::fs::Dir, ObserverError> {
    validate_work_item_id(wi)?;
    let pinned = super::super::legacy_closeout_source::PinnedRoot::open(root)?;
    let mut directory = pinned.directory()?;
    let mut path = root.to_path_buf();
    for name in [
        ".ai".to_owned(),
        "evidence".into(),
        format!("{wi}.verification-admissions"),
        "local-node-facts".into(),
    ] {
        path.push(&name);
        directory = if create {
            super::super::evidence_store::create_and_open_cap_directory(&directory, &name, &path)?
        } else {
            super::super::evidence_store::open_cap_directory_nofollow_strict(
                &directory, &name, &path,
            )?
        };
    }
    pinned.require_current()?;
    Ok(directory)
}

pub(crate) fn read_local_json_directory(
    root: &Path,
    directory: &cap_std::fs::Dir,
    prefix: &str,
) -> Result<Vec<serde_json::Value>, ObserverError> {
    let mut result = Vec::new();
    let mut total = 0usize;
    let mut scanned = 0usize;
    let entries = directory.entries().map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    for entry in entries {
        let entry = entry.map_err(|source| ObserverError::Read {
            path: root.into(),
            source,
        })?;
        let name = entry.file_name();
        if !name.as_encoded_bytes().starts_with(prefix.as_bytes()) {
            continue;
        }
        let Some(name) = name.to_str() else {
            return Err(local_node_error(root, "non-UTF8 local evidence name"));
        };
        if !name.ends_with(".json") {
            continue;
        }
        scanned += 1;
        if scanned > 4096 {
            return Err(local_node_error(root, "local evidence inventory limit"));
        }
        let bytes = super::super::legacy_closeout_source::read_regular_cap_bounded(
            directory,
            name,
            &root.join(name),
            MAX_VERIFICATION_ATTEMPT_RECORD_BYTES,
        )?;
        total = total.saturating_add(bytes.len());
        if total > 32 * 1024 * 1024 {
            return Err(local_node_error(root, "local evidence total byte limit"));
        }
        super::super::reject_duplicate_json_keys(&bytes)
            .map_err(|_| local_node_error(root, "duplicate local evidence JSON key"))?;
        let value: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|_| local_node_error(root, "malformed local evidence JSON"))?;
        let id_key = if value["kind"] == "local_node_execution_fact" {
            "factId"
        } else if value["kind"] == "verification_attempt" {
            "attemptId"
        } else if value["kind"] == "verification_run_checkpoint"
            || value["kind"] == "verification_execution_checkpoint"
        {
            "checkpointId"
        } else {
            return Err(local_node_error(root, "unknown local evidence kind"));
        };
        if value["schemaVersion"] != 1 || (id_key != "factId" && value["protocolVersion"] != 1) {
            return Err(local_node_error(root, "unknown local evidence schema"));
        }
        let Some(id) = value[id_key].as_str() else {
            return Err(local_node_error(root, "missing local evidence identity"));
        };
        if !valid_sha256_digest(id)
            || !name.ends_with(&format!("{}.json", id.trim_start_matches("sha256:")))
        {
            return Err(local_node_error(
                root,
                "local evidence name/identity mismatch",
            ));
        }
        let mut unsigned = value.clone();
        unsigned
            .as_object_mut()
            .ok_or_else(|| local_node_error(root, "local evidence is not object"))?
            .remove(id_key);
        if cockpit_protocol::digest_json(&unsigned)
            .map_err(|_| local_node_error(root, "local evidence digest failure"))?
            .to_string()
            != id
        {
            return Err(local_node_error(root, "local evidence content mismatch"));
        }
        result.push(value);
    }
    Ok(result)
}

pub(super) fn local_facts(root: &Path, wi: &str) -> Result<Vec<serde_json::Value>, ObserverError> {
    validate_work_item_id(wi)?;
    let pinned = super::super::legacy_closeout_source::PinnedRoot::open(root)?;
    let ai = super::super::evidence_store::open_cap_directory_nofollow_strict(
        &pinned.directory()?,
        ".ai",
        &root.join(".ai"),
    )?;
    let evidence = super::super::evidence_store::open_cap_directory_nofollow_strict(
        &ai,
        "evidence",
        &root.join(".ai/evidence"),
    )?;
    let facts = local_facts_under_evidence(root, wi, &evidence)?;
    pinned.require_current()?;
    Ok(facts)
}

pub(super) fn local_facts_under_evidence(
    root: &Path,
    wi: &str,
    evidence: &cap_std::fs::Dir,
) -> Result<Vec<serde_json::Value>, ObserverError> {
    validate_work_item_id(wi)?;
    let admission_name = format!("{wi}.verification-admissions");
    let admission_path = root.join(".ai/evidence").join(&admission_name);
    let Some(admissions) = super::super::evidence_store::open_optional_cap_directory_nofollow(
        evidence,
        &admission_name,
        &admission_path,
    )?
    else {
        return Ok(Vec::new());
    };
    let Some(directory) = super::super::evidence_store::open_optional_cap_directory_nofollow(
        &admissions,
        "local-node-facts",
        &admission_path.join("local-node-facts"),
    )?
    else {
        return Ok(Vec::new());
    };
    read_local_json_directory(root, &directory, "")
}

pub(crate) fn capture_local_node_input(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    command: &cockpit_verification::VerificationCommand,
    executable: Option<&super::super::execution_context::ResolvedExecutableIdentity>,
    authorized: Option<&(
        super::super::ReceiptStoreBinding,
        super::super::VerificationReuseAuthorization,
    )>,
) -> Result<serde_json::Value, ObserverError> {
    let wi = request
        .work_item_id
        .as_deref()
        .ok_or_else(|| local_node_error(root, "local node requires WI"))?;
    let contract_path = work_item_artifact_path(root, wi, "contract.json")?;
    let contract = read_json(&contract_path)?;
    let input = command.input_identity();
    let request_policy = match &request.policy {
        super::super::RepositoryVerificationPolicy::ProfileAuthorized => {
            serde_json::json!("profile_authorized")
        }
        super::super::RepositoryVerificationPolicy::NeverReuse => serde_json::json!("never_reuse"),
        super::super::RepositoryVerificationPolicy::Protected(class) => {
            serde_json::json!({"protected":class})
        }
    };
    let effective_policy = serde_json::to_value(command.reuse_policy())
        .map_err(|_| local_node_error(root, "encode actual reuse policy"))?;
    let profile_authorization=authorized.map(|(binding,authorization)|serde_json::json!({
        "repositoryId":binding.repository_id,"profileDigest":binding.profile_digest,"nodeId":binding.node_id,
        "context":authorization.context,"configFileDigest":authorization.config_file_digest,
        "profileFileDigest":authorization.profile_file_digest,
    }));
    let typed_contract: cockpit_protocol::Contract = serde_json::from_value(contract.clone())
        .map_err(|_| local_node_error(root, "invalid node Contract"))?;
    let policy = super::super::effective_policy_for_contract(root, &typed_contract)?;
    Ok(
        serde_json::json!({"schemaVersion":1,"workItemId":wi,"repositoryId":repository_id(root),
        "contractDigest":contract_digest(&contract_path)?,"contractExecutionScopeDigest":contract_execution_scope_digest(&contract_path)?,
        "repositorySnapshotDigest":snapshot_digest(snapshot)?,"runtimeVersion":runtime.runtime_version,"runtimeDigest":runtime.runtime_digest,
        "declaredInventoryDigest":cockpit_protocol::digest_json(&contract["verification"]).map_err(|_|local_node_error(root,"inventory digest"))?,
        "policyDigest":cockpit_protocol::digest_json(&policy).map_err(|_|local_node_error(root,"policy digest"))?,
        "requestRuntimeDigest":request.runtime_digest,"nodeId":request.node_id,"program":request.program,"args":request.args,"scope":request.scope,
        "stage":request.stage,"runner":request.runner,"baseCommit":request.base_commit,
        "requestPolicy":request_policy,"effectivePolicy":effective_policy,"profileAuthorization":profile_authorization,
        "executionInput":input,"executablePath":executable.map(|e|&e.path),"executableDigest":executable.map(|e|&e.digest),
        "assurance":"self_declared","producer":"native_local"}),
    )
}

fn current_local_node_input(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value, ObserverError> {
    let observed =
        super::super::execution_context::resolved_executable_identity(root, &request.program)
            .map(std::sync::Arc::new)
            .ok_or_else(|| local_node_error(root, "local executable observation unavailable"))?;
    let prepared = super::super::prepare_repository_verification_command_with_frozen(
        root,
        request,
        snapshot,
        Some(observed.clone()),
    )?;
    capture_local_node_input(
        root,
        request,
        snapshot,
        runtime,
        &prepared.command,
        Some(observed.as_ref()),
        prepared.authorized_binding.as_ref(),
    )
}

pub(super) fn successful_local_record(
    record: &serde_json::Value,
    node: &str,
    digest: &str,
) -> bool {
    record["nodeId"] == node
        && record["commandDigest"] == digest
        && record["spawned"] == true
        && record["passed"] == true
        && record["exitCode"] == 0
        && record["timedOut"] == false
        && record["stdoutTruncated"] == false
        && record["stderrTruncated"] == false
        && record["stdout"].is_string()
        && record["stderr"].is_string()
}

pub(crate) fn publish_validated_local_node(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    before: &serde_json::Value,
    receipt: &cockpit_verification::VerificationReceipt,
    execution_id: &str,
) -> Result<(), ObserverError> {
    if !receipt.passed
        || receipt.nodes_executed != 1
        || receipt.nodes_reused != 0
        || receipt.execution_records.len() != 1
        || receipt.results.len() != 1
    {
        return Ok(());
    }
    if matches!(
        &request.policy,
        super::super::RepositoryVerificationPolicy::Protected(_)
    ) {
        return Ok(());
    }
    if before["requestPolicy"] != "profile_authorized"
        || before["effectivePolicy"] != "reusable"
        || before["profileAuthorization"].is_null()
    {
        return Ok(());
    }
    let after = current_local_node_input(root, request, snapshot, runtime)?;
    if before != &after {
        let differing = before
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, value)| after.get(*key) != Some(*value))
            .map(|(key, _)| key.as_str())
            .collect::<Vec<_>>();
        eprintln!("local_node_input_drift: {}", differing.join(","));
    }
    if before != &after
        || !local_dependency_reuse_supported(&after["executionInput"])
        || after["executableDigest"].is_null()
        || after["executionInput"]["environmentComplete"] != true
    {
        return Ok(());
    }
    let record = serde_json::to_value(&receipt.execution_records[0])
        .map_err(|_| local_node_error(root, "encode local record"))?;
    let Some(command_digest) = after["executionInput"]["commandDigest"].as_str() else {
        return Ok(());
    };
    if !successful_local_record(&record, &request.node_id, command_digest)
        || !receipt.results[0].passed
        || receipt.results[0].reused
    {
        return Ok(());
    }
    let wi = request
        .work_item_id
        .as_deref()
        .ok_or_else(|| local_node_error(root, "missing WI"))?;
    let mut fact = serde_json::json!({"schemaVersion":1,"kind":"local_node_execution_fact","identity":after,"executionId":execution_id,
        "executionRecord":record,"result":receipt.results[0],"postExecutionIdentityValidated":true,
        "parentAttemptRequired":true,"createdAt":chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos,true)});
    let id = cockpit_protocol::digest_json(&fact)
        .map_err(|_| local_node_error(root, "local fact digest"))?;
    fact["factId"] = serde_json::json!(id);
    let pinned = super::super::legacy_closeout_source::PinnedRoot::open(root)?;
    let directory = local_fact_directory(root, wi, true)?;
    let identity = super::super::legacy_closeout_source::directory_identity(root, &directory)?;
    let name = format!("{}.json", id.to_string().trim_start_matches("sha256:"));
    let bytes = serde_json::to_vec_pretty(&fact)
        .map_err(|_| local_node_error(root, "encode local fact"))?;
    if bytes.len() as u64 > MAX_VERIFICATION_ATTEMPT_RECORD_BYTES {
        return Err(local_node_error(root, "local node fact byte limit"));
    }
    super::super::evidence_store::write_cap_immutable(
        &directory,
        &name,
        &root.join(".ai/evidence").join(format!(
            "{wi}.verification-admissions/local-node-facts/{name}"
        )),
        &bytes,
    )?;
    pinned.require_current()?;
    if super::super::legacy_closeout_source::directory_identity(
        root,
        &local_fact_directory(root, wi, false)?,
    )? != identity
    {
        return Err(local_node_error(
            root,
            "published local fact directory replaced",
        ));
    }
    Ok(())
}

pub(crate) fn local_node_fact_links(
    root: &Path,
    wi: &str,
    records: &serde_json::Value,
) -> Result<serde_json::Value, ObserverError> {
    let facts = local_facts(root, wi)?;
    let mut links = Vec::new();
    for record in records.as_array().into_iter().flatten() {
        let matching = facts
            .iter()
            .filter(|fact| {
                fact["executionRecord"] == *record && fact["postExecutionIdentityValidated"] == true
            })
            .collect::<Vec<_>>();
        if matching.len() == 1 {
            links.push(serde_json::json!({"nodeId":record["nodeId"],"factId":matching[0]["factId"],"executionId":matching[0]["executionId"]}));
        }
    }
    Ok(serde_json::json!(links))
}

fn try_plan_local_node_reuse(
    root: &Path,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    own_run: Option<&LocalVerificationRunIdentity>,
) -> Result<Vec<LocalNodeDecision>, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    if fs::canonicalize(&snapshot.root).ok().as_ref() != Some(&root) {
        return Err(ObserverError::SnapshotRootMismatch);
    }
    let Some(wi) = requests.first().and_then(|r| r.work_item_id.as_deref()) else {
        return Ok(Vec::new());
    };
    validate_work_item_id(wi)?;
    let pinned = super::super::legacy_closeout_source::PinnedRoot::open(&root)?;
    let ai = super::super::evidence_store::open_cap_directory_nofollow_strict(
        &pinned.directory()?,
        ".ai",
        &root.join(".ai"),
    )?;
    let evidence = super::super::evidence_store::open_cap_directory_nofollow_strict(
        &ai,
        "evidence",
        &root.join(".ai/evidence"),
    )?;
    let parents =
        read_local_json_directory(&root, &evidence, &format!("{wi}.verification-attempt."))?;
    let facts = local_facts(&root, wi)?;
    let blocked = parents
        .iter()
        .filter_map(|p| {
            p.get("supersedesAttemptId")
                .and_then(serde_json::Value::as_str)
        })
        .collect::<BTreeSet<_>>();
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for request in requests {
        if request.work_item_id.as_deref() != Some(wi) || !seen.insert(&request.node_id) {
            return Err(local_node_error(
                &root,
                "mixed or duplicate local node inventory",
            ));
        }
        let expected = current_local_node_input(&root, request, snapshot, runtime)?;
        let mut decision = LocalNodeDecision {
            node_id: request.node_id.clone(),
            reason: "local_node_fact_missing_or_legacy",
            fresh_required: false,
            candidate: None,
        };
        if request.policy == super::super::RepositoryVerificationPolicy::NeverReuse {
            decision.reason = "never_reuse_requested";
            result.push(decision);
            continue;
        }
        if matches!(
            &request.policy,
            super::super::RepositoryVerificationPolicy::Protected(_)
        ) {
            decision.reason = "protected_node";
            result.push(decision);
            continue;
        }
        if crate::verification_input_observation::has_explicit_input_obligation(&root, request) {
            decision.reason = "explicit_input_closure_unknown";
            decision.fresh_required = true;
            result.push(decision);
            continue;
        }
        if expected["requestPolicy"] != "profile_authorized"
            || expected["effectivePolicy"] != "reusable"
            || expected["profileAuthorization"].is_null()
        {
            decision.reason = "current_profile_not_authorized";
            result.push(decision);
            continue;
        }
        if expected["executionInput"]["environmentComplete"] != true {
            decision.reason = "platform_or_environment_unproven";
            result.push(decision);
            continue;
        }
        if !local_dependency_reuse_supported(&expected["executionInput"]) {
            decision.reason = "dependencies_unsupported";
            decision.fresh_required = true;
            result.push(decision);
            continue;
        }
        if let Some(reason) = local_causal_gap(&root, &parents, &facts, &expected, own_run) {
            decision.reason = reason;
            decision.fresh_required = true;
            result.push(decision);
            continue;
        }
        let mut matching = parents
            .iter()
            .filter(|p| {
                p["kind"] == "verification_attempt"
                    && local_run_completed(&parents, p, &expected)
                    && p["workItemId"] == wi
                    && p["repositoryId"] == expected["repositoryId"]
                    && p["runtimeDigest"] == expected["runtimeDigest"]
                    && p["runtimeVersion"] == expected["runtimeVersion"]
                    && p["contractDigest"] == expected["contractDigest"]
                    && p["contractExecutionScopeDigest"] == expected["contractExecutionScopeDigest"]
                    && p["repositorySnapshotDigest"] == expected["repositorySnapshotDigest"]
                    && p["commands"]
                        .as_array()
                        .is_some_and(|c| c.iter().any(|c| c["nodeId"] == request.node_id))
            })
            .collect::<Vec<_>>();
        matching.sort_by_key(|parent| parent["attemptId"].as_str().unwrap_or_default().to_owned());
        for parent in matching.into_iter().rev() {
            if parent["schemaVersion"] != VERIFICATION_ATTEMPT_SCHEMA_VERSION
                || parent["protocolVersion"] != 1
                || parent["state"] != "execution_completed"
                || parent["passed"] != true
                || parent["receipt"]["passed"] != true
                || blocked.contains(parent["attemptId"].as_str().unwrap_or_default())
            {
                decision.reason = "parent_terminal_not_reusable";
                break;
            }
            if serde_json::from_value::<cockpit_verification::VerificationReceipt>(
                parent["receipt"].clone(),
            )
            .is_err()
            {
                decision.reason = "parent_typed_receipt_invalid";
                break;
            }
            for key in [
                "workItemId",
                "repositoryId",
                "runtimeVersion",
                "runtimeDigest",
            ] {
                if parent["receipt"][key] != parent[key] {
                    return Err(local_node_error(&root, "parent receipt binding mismatch"));
                }
            }
            let commands = parent["commands"]
                .as_array()
                .ok_or_else(|| local_node_error(&root, "parent commands missing"))?;
            let commands = commands
                .iter()
                .filter(|c| c["nodeId"] == request.node_id)
                .collect::<Vec<_>>();
            if commands.len() != 1
                || [
                    "nodeId",
                    "program",
                    "args",
                    "scope",
                    "stage",
                    "runner",
                    "baseCommit",
                ]
                .iter()
                .any(|k| commands[0][*k] != expected[*k])
                || commands[0]["runtimeDigest"] != expected["runtimeDigest"]
                || commands[0]["commandDigest"] != expected["executionInput"]["commandDigest"]
                || commands[0]["timeoutSeconds"] != expected["executionInput"]["timeoutSeconds"]
            {
                decision.reason = "parent_command_descriptor_mismatch";
                break;
            }
            let records = parent["executionRecords"]
                .as_array()
                .ok_or_else(|| local_node_error(&root, "parent records missing"))?;
            let records = records
                .iter()
                .filter(|r| r["nodeId"] == request.node_id)
                .collect::<Vec<_>>();
            let results = parent["receipt"]["results"]
                .as_array()
                .ok_or_else(|| local_node_error(&root, "parent results missing"))?;
            let results = results
                .iter()
                .filter(|r| r["nodeId"] == request.node_id)
                .collect::<Vec<_>>();
            if records.is_empty()
                && results.len() == 1
                && results[0]["reused"] == true
                && results[0]["passed"] == true
            {
                continue;
            }
            if records.len() != 1
                || results.len() != 1
                || results[0]["passed"] != true
                || results[0]["reused"] != false
            {
                decision.reason = "parent_node_inventory_invalid";
                break;
            }
            if !successful_local_record(
                records[0],
                &request.node_id,
                expected["executionInput"]["commandDigest"]
                    .as_str()
                    .unwrap_or_default(),
            ) {
                decision.reason = "execution_record_not_exact_success";
                break;
            }
            if !local_parent_inventory_valid(parent) {
                decision.reason = "parent_inventory_not_complete_success";
                break;
            }
            if parent["localNodeLinkState"] != "available" {
                decision.reason = "local_fact_links_unavailable";
                break;
            }
            let linked = parent["nodeExecutionFacts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|l| l["nodeId"] == request.node_id)
                .collect::<Vec<_>>();
            if linked.len() != 1 {
                decision.reason = "local_node_fact_missing_or_legacy";
                break;
            }
            let chosen = facts
                .iter()
                .filter(|f| f["factId"] == linked[0]["factId"])
                .collect::<Vec<_>>();
            if chosen.len() != 1
                || chosen[0]["identity"] != expected
                || chosen[0]["postExecutionIdentityValidated"] != true
                || chosen[0]["parentAttemptRequired"] != true
                || chosen[0]["schemaVersion"] != 1
                || chosen[0]["executionRecord"] != *records[0]
                || chosen[0]["result"] != *results[0]
                || !local_receipt_records_match(parent)
            {
                decision.reason = "local_node_fact_identity_mismatch";
                break;
            }
            if chosen[0]["executionId"] != linked[0]["executionId"]
                || !local_fact_has_execution_pair(&parents, chosen[0], &expected)
            {
                decision.reason = "local_execution_checkpoint_pair_unproven";
                break;
            }
            if !local_historical_parent_reuse_valid(
                &parents,
                &facts,
                parent,
                &mut BTreeSet::new(),
                0,
            ) {
                decision.reason = "local_parent_reused_history_unproven";
                break;
            }
            decision.reason = "fresh_local_node_exact_binding";
            decision.candidate = Some(LocalNodeCandidate {
                execution_id: chosen[0]["executionId"]
                    .as_str()
                    .filter(|id| valid_sha256_digest(id))
                    .ok_or_else(|| {
                        local_node_error(&root, "physical execution association missing")
                    })?
                    .into(),
                node_id: request.node_id.clone(),
                parent_attempt_id: parent["attemptId"]
                    .as_str()
                    .ok_or_else(|| local_node_error(&root, "parent attempt identity"))?
                    .into(),
                fact_id: chosen[0]["factId"]
                    .as_str()
                    .ok_or_else(|| local_node_error(&root, "node fact identity"))?
                    .into(),
                parent_receipt: parent["receipt"].clone(),
            });
            break;
        }
        if decision.candidate.is_none() && decision.reason != "local_node_fact_missing_or_legacy" {
            decision.fresh_required = true;
        }
        result.push(decision);
    }
    pinned.require_current()?;
    Ok(result)
}

pub fn require_local_node_candidates_current(
    root: &Path,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    used: &[LocalNodeCandidate],
) -> Result<(), ObserverError> {
    require_local_node_candidates_current_in_run(root, requests, snapshot, runtime, used, None)
}
pub fn require_local_node_candidates_current_in_run(
    root: &Path,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
    used: &[LocalNodeCandidate],
    own_run: Option<&LocalVerificationRunIdentity>,
) -> Result<(), ObserverError> {
    let current = match try_plan_local_node_reuse(root, requests, snapshot, runtime, own_run) {
        Ok(plan) => plan,
        Err(_) => return Err(local_node_error(root, "current local evidence unavailable")),
    };
    for old in used {
        let now = current
            .iter()
            .find(|d| d.node_id == old.node_id)
            .and_then(|d| d.candidate.as_ref());
        if !now.is_some_and(|n| {
            n.parent_attempt_id == old.parent_attempt_id && n.fact_id == old.fact_id
        }) {
            return Err(local_node_error(
                root,
                "local node candidate changed after planning",
            ));
        }
    }
    Ok(())
}

pub fn reuse_local_node_with_task_authorization(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    candidate: &LocalNodeCandidate,
) -> Result<Option<RepositoryVerificationRun>, ObserverError> {
    reuse_local_node_in_run_with_task_authorization(root, request, runtime, caller, candidate, None)
}
pub fn reuse_local_node_in_run_with_task_authorization(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    candidate: &LocalNodeCandidate,
    own_run: Option<&LocalVerificationRunIdentity>,
) -> Result<Option<RepositoryVerificationRun>, ObserverError> {
    let wi = request
        .work_item_id
        .as_deref()
        .ok_or_else(|| local_node_error(root, "local reuse WI missing"))?;
    let snapshot = crate::verification_input_snapshot(root, Some(wi))?;
    let permit = crate::check_declared_verification_preconditions(
        crate::DeclaredVerificationPreflightInput {
            purpose: crate::DeclaredVerificationPurpose::Execute,
            root,
            work_item_id: wi,
            runtime,
            snapshot: &snapshot,
            caller,
        },
        std::slice::from_ref(request),
    )
    .map_err(|rejection| rejection.error)?
    .freeze()?;
    reuse_frozen_local_node_in_run_with_task_authorization(
        root, request, runtime, caller, candidate, own_run, &permit,
    )
}

pub fn reuse_frozen_local_node_in_run_with_task_authorization(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
    candidate: &LocalNodeCandidate,
    own_run: Option<&LocalVerificationRunIdentity>,
    permit: &crate::FrozenDeclaredVerificationPlan,
) -> Result<Option<RepositoryVerificationRun>, ObserverError> {
    permit.require_current_node(root, request, runtime, caller)?;
    let reuse_started = std::time::Instant::now();
    super::super::task_authorization::require_declared_task_command(
        root, request, runtime, caller,
    )?;
    let snapshot = cockpit_git::GitRepository::discover(root)
        .and_then(|g| g.snapshot())
        .map_err(|error| local_node_error(root, &error.to_string()))?;
    super::super::require_verification_preconditions_with_caller(
        root,
        request
            .work_item_id
            .as_deref()
            .ok_or_else(|| local_node_error(root, "local reuse WI missing"))?,
        runtime,
        &snapshot,
        caller,
    )?;
    if require_local_node_candidates_current_in_run(
        root,
        std::slice::from_ref(request),
        &snapshot,
        runtime,
        std::slice::from_ref(candidate),
        own_run,
    )
    .is_err()
    {
        return Ok(None);
    }
    let mut receipt: cockpit_verification::VerificationReceipt =
        serde_json::from_value(candidate.parent_receipt.clone())
            .map_err(|_| local_node_error(root, "typed local parent receipt"))?;
    receipt.results.retain(|r| r.node_id == request.node_id);
    if receipt.results.len() != 1 || !receipt.results[0].passed {
        return Err(local_node_error(root, "local parent result changed"));
    }
    let result = &mut receipt.results[0];
    result.reused = true;
    result.action = cockpit_verification::PlannedAction::Reuse;
    result.state = cockpit_verification::PlannedState::Fresh;
    result.reason = "fresh_local_node_exact_binding".into();
    result.satisfied_by = cockpit_verification::PlannedSatisfaction::ReusedReceipt;
    result.receipt_id = Some(candidate.fact_id.clone());
    receipt.execution_records.clear();
    receipt.receipt_candidates.clear();
    receipt.nodes_planned = 1;
    receipt.nodes_executed = 0;
    receipt.nodes_reused = 1;
    receipt.processes_spawned = 0;
    receipt.max_concurrent_processes = 0;
    receipt.process_spawn_failures = 0;
    receipt.rerun_stale = 0;
    receipt.rerun_unknown = 0;
    receipt.protected_nodes_executed = 0;
    receipt.protected_nodes_skipped = 0;
    receipt.git_calls = snapshot.git_calls;
    receipt.files_read = snapshot.files_read;
    receipt.files_hashed = snapshot.files_hashed;
    receipt.planning_elapsed_ms = reuse_started.elapsed().as_millis();
    receipt.execution_elapsed_ms = 0;
    receipt.elapsed_ms = receipt.planning_elapsed_ms;
    receipt.plan_receipt = None;
    receipt.cost_observation = None;
    permit.require_current_node(root, request, runtime, caller)?;
    Ok(Some(RepositoryVerificationRun {
        receipt,
        final_snapshot: snapshot,
    }))
}

pub fn plan_local_node_reuse(
    root: &Path,
    requests: &[RepositoryVerificationRequest],
    snapshot: &RepositorySnapshot,
    runtime: &RuntimeContext,
) -> Result<Vec<LocalNodeDecision>, ObserverError> {
    match try_plan_local_node_reuse(root, requests, snapshot, runtime, None) {
        Ok(plan) => Ok(plan),
        Err(_) => Ok(requests
            .iter()
            .map(|r| LocalNodeDecision {
                node_id: r.node_id.clone(),
                reason: "local_store_or_identity_unknown",
                fresh_required: true,
                candidate: None,
            })
            .collect()),
    }
}

#[derive(Clone, Debug)]
pub struct LocalVerificationRunIdentity {
    pub(super) root: PathBuf,
    pub(super) run_id: String,
}
#[derive(Clone, Copy)]
pub struct LocalNodeExecutionContext<'a> {
    pub own_run: Option<&'a LocalVerificationRunIdentity>,
    pub force_fresh: bool,
}
pub struct LocalRunAttemptWrite<'a> {
    pub state: &'a str,
    pub diagnostic: Option<(&'a str, &'a str)>,
    pub receipt: Option<&'a serde_json::Value>,
    pub supersedes: Option<&'a str>,
}

pub(super) fn local_observation_matches(
    value: &serde_json::Value,
    expected: &serde_json::Value,
) -> bool {
    [
        "workItemId",
        "repositoryId",
        "runtimeVersion",
        "runtimeDigest",
        "contractDigest",
        "contractExecutionScopeDigest",
        "repositorySnapshotDigest",
    ]
    .iter()
    .all(|k| value[*k] == expected[*k])
        && value["commands"]
            .as_array()
            .is_some_and(|commands| commands.iter().any(|c| c["nodeId"] == expected["nodeId"]))
}

pub(super) fn local_parent_inventory_valid(parent: &serde_json::Value) -> bool {
    if parent["kind"] != "verification_attempt"
        || parent["schemaVersion"] != VERIFICATION_ATTEMPT_SCHEMA_VERSION
        || parent["protocolVersion"] != 1
        || parent["state"] != "execution_completed"
        || parent["passed"] != true
        || parent["receipt"]["passed"] != true
        || !local_receipt_records_match(parent)
        || serde_json::from_value::<cockpit_verification::VerificationReceipt>(
            parent["receipt"].clone(),
        )
        .is_err()
        || [
            "workItemId",
            "repositoryId",
            "runtimeVersion",
            "runtimeDigest",
        ]
        .iter()
        .any(|k| parent[*k] != parent["receipt"][*k])
    {
        return false;
    }
    let (Some(commands), Some(records), Some(results)) = (
        parent["commands"].as_array(),
        parent["executionRecords"].as_array(),
        parent["receipt"]["results"].as_array(),
    ) else {
        return false;
    };
    let command_ids = commands
        .iter()
        .filter_map(|c| c["nodeId"].as_str())
        .collect::<BTreeSet<_>>();
    let record_ids = records
        .iter()
        .filter_map(|r| r["nodeId"].as_str())
        .collect::<BTreeSet<_>>();
    let result_ids = results
        .iter()
        .filter_map(|r| r["nodeId"].as_str())
        .collect::<BTreeSet<_>>();
    !commands.is_empty()
        && command_ids.len() == commands.len()
        && result_ids == command_ids
        && results.len() == commands.len()
        && record_ids.len() == records.len()
        && record_ids.is_subset(&command_ids)
        && parent["receipt"]["nodesPlanned"] == serde_json::json!(commands.len())
        && parent["receipt"]["nodesExecuted"] == serde_json::json!(records.len())
        && parent["receipt"]["nodesReused"]
            == serde_json::json!(results.iter().filter(|r| r["reused"] == true).count())
        && parent["processesSpawned"] == serde_json::json!(records.len())
        && parent["receipt"]["processesSpawned"] == parent["processesSpawned"]
        && records.iter().all(|r| {
            successful_local_record(
                r,
                r["nodeId"].as_str().unwrap_or_default(),
                r["commandDigest"].as_str().unwrap_or_default(),
            ) && commands
                .iter()
                .filter(|c| c["nodeId"] == r["nodeId"] && c["commandDigest"] == r["commandDigest"])
                .count()
                == 1
        })
        && results.iter().all(|r| {
            r["passed"] == true
                && r["protected"] == false
                && r["timedOut"] == false
                && r["outputTruncated"] == false
                && match r["reused"].as_bool() {
                    Some(false) => {
                        records
                            .iter()
                            .filter(|record| record["nodeId"] == r["nodeId"])
                            .count()
                            == 1
                    }
                    Some(true) => {
                        !records.iter().any(|record| record["nodeId"] == r["nodeId"])
                            && r["receiptId"].as_str().is_some_and(valid_sha256_digest)
                    }
                    None => false,
                }
        })
}

pub(super) fn local_run_parent_binding_matches(
    observation: &serde_json::Value,
    parent: &serde_json::Value,
) -> bool {
    if [
        "runId",
        "workItemId",
        "repositoryId",
        "runtimeDigest",
        "runtimeVersion",
        "contractDigest",
        "contractExecutionScopeDigest",
        "repositorySnapshotDigest",
    ]
    .iter()
    .any(|key| observation[*key] != parent[*key])
    {
        return false;
    }
    let Some(commands) = observation["commands"].as_array() else {
        return false;
    };
    let mut stripped = Vec::new();
    for command in commands {
        let Some(mut command) = command.as_object().cloned() else {
            return false;
        };
        command.remove("plannedNode");
        stripped.push(serde_json::Value::Object(command));
    }
    serde_json::json!(stripped) == parent["commands"]
}

pub(super) fn local_run_completed(
    catalog: &[serde_json::Value],
    parent: &serde_json::Value,
    expected: &serde_json::Value,
) -> bool {
    let Some(run_id) = parent["runId"].as_str() else {
        return true;
    };
    if !valid_sha256_digest(run_id) {
        return false;
    }
    let observations = catalog
        .iter()
        .filter(|o| {
            o["kind"] == "verification_run_checkpoint"
                && o["runId"] == run_id
                && local_observation_matches(o, expected)
        })
        .collect::<Vec<_>>();
    observations
        .iter()
        .any(|o| o["state"] == "run_prepared" && local_run_parent_binding_matches(o, parent))
        && observations.iter().any(|o| {
            o["state"] == "run_completed"
                && o["parentAttemptId"] == parent["attemptId"]
                && local_run_parent_binding_matches(o, parent)
        })
        && !observations
            .iter()
            .any(|o| o["state"] != "run_prepared" && o["state"] != "run_completed")
        && !catalog.iter().any(|o| {
            o["kind"] == "verification_attempt"
                && o["runId"] == run_id
                && local_observation_matches(o, expected)
                && o["state"] != "execution_completed"
        })
}

pub(super) fn local_causal_gap(
    root: &Path,
    catalog: &[serde_json::Value],
    facts: &[serde_json::Value],
    expected: &serde_json::Value,
    own_run: Option<&LocalVerificationRunIdentity>,
) -> Option<&'static str> {
    let related = catalog
        .iter()
        .filter(|o| local_observation_matches(o, expected))
        .collect::<Vec<_>>();
    let blocked = related
        .iter()
        .filter_map(|o| o["supersedesAttemptId"].as_str())
        .collect::<BTreeSet<_>>();
    let completed = related
        .iter()
        .copied()
        .filter(|o| {
            local_parent_inventory_valid(o)
                && !blocked.contains(o["attemptId"].as_str().unwrap_or_default())
                && local_run_completed(catalog, o, expected)
        })
        .collect::<Vec<_>>();
    for observation in &related {
        match observation["kind"].as_str() {
            Some("verification_attempt") => {
                if observation["state"] != "execution_completed"
                    || observation["passed"] != true
                    || blocked.contains(observation["attemptId"].as_str().unwrap_or_default())
                {
                    return Some("local_terminal_failure");
                }
                if !local_parent_inventory_valid(observation) {
                    return Some("local_parent_inventory_invalid");
                }
            }
            Some("verification_run_checkpoint") => {
                let Some(run_id) = observation["runId"]
                    .as_str()
                    .filter(|id| valid_sha256_digest(id))
                else {
                    return Some("local_run_identity_unavailable");
                };
                if observation["state"] != "run_prepared" && observation["state"] != "run_completed"
                {
                    return Some("local_run_interrupted");
                }
                let is_own = own_run.is_some_and(|own| own.root == root && own.run_id == run_id);
                if !is_own && !completed.iter().any(|parent| parent["runId"] == run_id) {
                    return Some("local_run_unresolved");
                }
            }
            Some("verification_execution_checkpoint") => {
                let Some(execution_id) = observation["executionId"]
                    .as_str()
                    .filter(|id| valid_sha256_digest(id))
                else {
                    return Some("local_execution_identity_unavailable");
                };
                if observation["state"] != "execution_prepared"
                    && observation["state"] != "node_execution_completed"
                {
                    return Some("local_execution_unavailable");
                }
                if observation["state"] == "node_execution_completed"
                    && observation["receipt"]["passed"] != true
                {
                    return Some("local_execution_failed");
                }
                let resolved = completed.iter().any(|parent| {
                    parent["localNodeLinkState"] == "available"
                        && parent["nodeExecutionFacts"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .any(|link| {
                                link["nodeId"] == expected["nodeId"]
                                    && link["executionId"] == execution_id
                                    && facts.iter().any(|fact| {
                                        fact["factId"] == link["factId"]
                                            && fact["executionId"] == execution_id
                                            && fact["identity"] == *expected
                                            && parent["executionRecords"]
                                                .as_array()
                                                .into_iter()
                                                .flatten()
                                                .any(|record| *record == fact["executionRecord"])
                                            && local_fact_has_execution_pair(
                                                catalog, fact, expected,
                                            )
                                    })
                            })
                });
                if !resolved {
                    return Some("local_execution_unresolved");
                }
            }
            _ => return Some("local_observation_kind_unknown"),
        }
    }
    None
}

pub(super) fn local_dependency_reuse_supported(input: &serde_json::Value) -> bool {
    input["dependencies"].as_array().is_some_and(Vec::is_empty)
}
