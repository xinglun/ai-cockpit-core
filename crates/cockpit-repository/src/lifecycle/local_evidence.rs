use super::*;

pub(super) fn local_fact_has_execution_pair(
    catalog: &[serde_json::Value],
    fact: &serde_json::Value,
    expected: &serde_json::Value,
) -> bool {
    let Some(id) = fact["executionId"]
        .as_str()
        .filter(|id| valid_sha256_digest(id))
    else {
        return false;
    };
    if fact["identity"] != *expected
        || fact["postExecutionIdentityValidated"] != true
        || fact["parentAttemptRequired"] != true
    {
        return false;
    }
    let observations = catalog
        .iter()
        .filter(|o| o["kind"] == "verification_execution_checkpoint" && o["executionId"] == id)
        .collect::<Vec<_>>();
    let mut prepared = false;
    let mut completed = false;
    for observation in observations {
        if observation["commands"]
            .as_array()
            .is_none_or(|commands| commands.len() != 1)
            || !local_observation_matches(observation, expected)
            || !local_command_matches_identity(observation, expected)
        {
            return false;
        }
        match observation["state"].as_str() {
            Some("execution_prepared") => prepared = true,
            Some("node_execution_completed") => {
                if local_checkpoint_is_pure_reuse(observation, expected) {
                    continue;
                }
                let Some(records) = observation["executionRecords"].as_array() else {
                    return false;
                };
                let Some(results) = observation["receipt"]["results"].as_array() else {
                    return false;
                };
                if observation["receipt"]["passed"] != true
                    || records.len() != 1
                    || records[0] != fact["executionRecord"]
                    || observation["receipt"]["executionRecords"] != observation["executionRecords"]
                    || results.len() != 1
                    || results[0]["reused"] != false
                    || ![
                        "nodeId",
                        "passed",
                        "protected",
                        "outputDigest",
                        "outputTruncated",
                        "timedOut",
                    ]
                    .iter()
                    .all(|key| results[0][*key] == fact["result"][*key])
                {
                    return false;
                }
                completed = true;
            }
            _ => return false,
        }
    }
    prepared && completed
}

fn local_command_matches_identity(
    observation: &serde_json::Value,
    identity: &serde_json::Value,
) -> bool {
    let Some(commands) = observation["commands"].as_array() else {
        return false;
    };
    let matches = commands
        .iter()
        .filter(|c| c["nodeId"] == identity["nodeId"])
        .collect::<Vec<_>>();
    matches.len() == 1
        && [
            "nodeId",
            "program",
            "args",
            "scope",
            "stage",
            "runner",
            "baseCommit",
        ]
        .iter()
        .all(|key| matches[0][*key] == identity[*key])
        && matches[0]["runtimeDigest"] == identity["runtimeDigest"]
        && matches[0]["commandDigest"] == identity["executionInput"]["commandDigest"]
        && matches[0]["timeoutSeconds"] == identity["executionInput"]["timeoutSeconds"]
}

pub(super) fn local_receipt_records_match(parent: &serde_json::Value) -> bool {
    match parent["receipt"].get("executionRecords") {
        None => parent["executionRecords"]
            .as_array()
            .is_some_and(Vec::is_empty),
        Some(records) => records.is_array() && parent["executionRecords"] == *records,
    }
}

pub(super) fn local_historical_parent_reuse_valid(
    catalog: &[serde_json::Value],
    facts: &[serde_json::Value],
    parent: &serde_json::Value,
    stack: &mut BTreeSet<String>,
    depth: usize,
) -> bool {
    local_historical_parent_reuse_valid_bounded(catalog, facts, parent, stack, depth, &mut 256)
}

fn local_historical_parent_reuse_valid_bounded(
    catalog: &[serde_json::Value],
    facts: &[serde_json::Value],
    parent: &serde_json::Value,
    stack: &mut BTreeSet<String>,
    depth: usize,
    remaining: &mut usize,
) -> bool {
    if *remaining == 0 {
        return false;
    }
    *remaining -= 1;
    let Some(parent_id) = parent["attemptId"]
        .as_str()
        .filter(|id| valid_sha256_digest(id))
    else {
        return false;
    };
    if depth >= 16 || !stack.insert(parent_id.to_owned()) {
        return false;
    }
    let valid = local_parent_inventory_valid(parent)
        && parent["receipt"]["results"]
            .as_array()
            .is_some_and(|results| {
                results
                    .iter()
                    .filter(|r| r["reused"] == true)
                    .all(|result| {
                        let referenced = facts
                            .iter()
                            .filter(|f| f["factId"] == result["receiptId"])
                            .collect::<Vec<_>>();
                        if referenced.len() != 1 {
                            return false;
                        }
                        let fact = referenced[0];
                        let identity = &fact["identity"];
                        if !local_observation_matches(parent, identity)
                            || !local_command_matches_identity(parent, identity)
                            || identity["producer"] != "native_local"
                            || identity["assurance"] != "self_declared"
                            || identity["requestPolicy"] != "profile_authorized"
                            || identity["effectivePolicy"] != "reusable"
                            || !local_historical_profile_binding_valid(identity)
                            || identity["executionInput"]["environmentComplete"] != true
                            || !local_dependency_reuse_supported(&identity["executionInput"])
                            || !successful_local_record(
                                &fact["executionRecord"],
                                identity["nodeId"].as_str().unwrap_or_default(),
                                identity["executionInput"]["commandDigest"]
                                    .as_str()
                                    .unwrap_or_default(),
                            )
                            || fact["result"]["reused"] != false
                            || !local_fact_has_execution_pair(catalog, fact, identity)
                            || ![
                                "nodeId",
                                "passed",
                                "protected",
                                "outputDigest",
                                "outputTruncated",
                                "timedOut",
                            ]
                            .iter()
                            .all(|key| result[*key] == fact["result"][*key])
                        {
                            return false;
                        }
                        let original = catalog
                            .iter()
                            .filter(|p| {
                                p["kind"] == "verification_attempt"
                                    && p["nodeExecutionFacts"].as_array().is_some_and(|links| {
                                        links.iter().any(|link| {
                                            link["factId"] == fact["factId"]
                                                && link["executionId"] == fact["executionId"]
                                        })
                                    })
                            })
                            .collect::<Vec<_>>();
                        if original.iter().any(|p| {
                            catalog
                                .iter()
                                .any(|other| other["supersedesAttemptId"] == p["attemptId"])
                        }) {
                            return false;
                        }
                        original.iter().any(|source| {
                            local_observation_matches(source, identity)
                                && local_command_matches_identity(source, identity)
                                && local_run_completed(catalog, source, identity)
                                && source["executionRecords"]
                                    .as_array()
                                    .is_some_and(|records| {
                                        records
                                            .iter()
                                            .filter(|record| **record == fact["executionRecord"])
                                            .count()
                                            == 1
                                    })
                                && source["receipt"]["results"]
                                    .as_array()
                                    .is_some_and(|results| {
                                        results
                                            .iter()
                                            .filter(|r| {
                                                r["nodeId"] == identity["nodeId"]
                                                    && **r == fact["result"]
                                            })
                                            .count()
                                            == 1
                                    })
                                && local_historical_parent_reuse_valid_bounded(
                                    catalog,
                                    facts,
                                    source,
                                    stack,
                                    depth + 1,
                                    remaining,
                                )
                        })
                    })
            });
    stack.remove(parent_id);
    valid
}

pub(crate) fn local_profile_cache_requires_fresh(
    root: &Path,
    expected: &serde_json::Value,
    own_run: Option<&LocalVerificationRunIdentity>,
) -> bool {
    let check = || -> Result<bool, ObserverError> {
        let wi = expected["workItemId"]
            .as_str()
            .ok_or_else(|| local_node_error(root, "local profile guard WI missing"))?;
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
        let catalog =
            read_local_json_directory(root, &evidence, &format!("{wi}.verification-attempt."))?;
        let facts = local_facts(root, wi)?;
        let fresh = local_causal_gap(root, &catalog, &facts, expected, own_run).is_some()
            || facts.iter().any(|fact| {
                fact["identity"] == *expected
                    && !local_fact_has_execution_pair(&catalog, fact, expected)
            });
        pinned.require_current()?;
        Ok(fresh)
    };
    check().unwrap_or(true)
}

fn local_historical_profile_binding_valid(identity: &serde_json::Value) -> bool {
    let authorization = &identity["profileAuthorization"];
    let Ok(context) = serde_json::from_value::<cockpit_evidence::EvidenceContext>(
        authorization["context"].clone(),
    ) else {
        return false;
    };
    authorization["repositoryId"] == identity["repositoryId"]
        && authorization["nodeId"] == identity["nodeId"]
        && ["profileDigest", "configFileDigest", "profileFileDigest"]
            .iter()
            .all(|key| {
                authorization[*key]
                    .as_str()
                    .is_some_and(valid_sha256_digest)
            })
        && authorization["profileDigest"] == context.profile_digest
        && identity["repositorySnapshotDigest"] == context.content_digest
}

fn local_checkpoint_is_pure_reuse(
    observation: &serde_json::Value,
    expected: &serde_json::Value,
) -> bool {
    let receipt = &observation["receipt"];
    observation["kind"] == "verification_execution_checkpoint"
        && observation["state"] == "node_execution_completed"
        && observation["commands"]
            .as_array()
            .is_some_and(|commands| commands.len() == 1)
        && local_observation_matches(observation, expected)
        && local_command_matches_identity(observation, expected)
        && serde_json::from_value::<cockpit_verification::VerificationReceipt>(receipt.clone())
            .is_ok()
        && local_receipt_records_match(observation)
        && observation["executionRecords"]
            .as_array()
            .is_some_and(Vec::is_empty)
        && receipt["passed"] == true
        && receipt["nodesPlanned"] == 1
        && receipt["nodesExecuted"] == 0
        && receipt["nodesReused"] == 1
        && receipt["processesSpawned"] == 0
        && receipt["results"].as_array().is_some_and(|results| {
            results.len() == 1
                && results[0]["nodeId"] == expected["nodeId"]
                && results[0]["passed"] == true
                && results[0]["reused"] == true
                && results[0]["protected"] == false
                && results[0]["timedOut"] == false
                && results[0]["outputTruncated"] == false
                && results[0]["receiptId"]
                    .as_str()
                    .is_some_and(valid_sha256_digest)
        })
}

pub(crate) fn local_unbound_profile_cache_requires_fresh(
    root: &Path,
    request: &RepositoryVerificationRequest,
    snapshot: &RepositorySnapshot,
) -> bool {
    let check = || -> Result<bool, ObserverError> {
        let Some(wi) = request.work_item_id.as_deref() else {
            return Ok(false);
        };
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
        let contract = work_item_artifact_path(root, wi, "contract.json")?;
        let source = snapshot_digest(snapshot)?.to_string();
        let contract_id = contract_digest(&contract)?.to_string();
        let scope_id = contract_execution_scope_digest(&contract)?.to_string();
        let repository = repository_id(root).to_string();
        let matches = |value: &serde_json::Value| {
            value["workItemId"] == wi
                && value["repositoryId"] == repository
                && value["runtimeDigest"] == request.runtime_digest
                && value["repositorySnapshotDigest"] == source
                && value["contractDigest"] == contract_id
                && value["contractExecutionScopeDigest"] == scope_id
        };
        let catalog =
            read_local_json_directory(root, &evidence, &format!("{wi}.verification-attempt."))?;
        let facts = local_facts(root, wi)?;
        let fresh = catalog.iter().any(|v| {
            matches(v)
                && v["commands"].as_array().is_some_and(|commands| {
                    commands
                        .iter()
                        .any(|command| command["nodeId"] == request.node_id)
                })
        }) || facts
            .iter()
            .any(|v| matches(&v["identity"]) && v["identity"]["nodeId"] == request.node_id);
        pinned.require_current()?;
        Ok(fresh)
    };
    check().unwrap_or(true)
}
