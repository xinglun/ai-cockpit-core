use super::{
    AssuranceLevel, Command, DelegatedEvidence, DelegatedEvidenceObservationSelector, Digest,
    EvidenceValidity, Path, PathBuf, PostMergeSyncEvidence,
    PostMergeSyncEvidenceObservationSelectors, PostMergeSyncRemoteBranchState,
    ResourceFinalizationBranchIdentity, ResourceFinalizationBranchState,
    ResourceFinalizationDisposition, ResourceFinalizationPullRequestIdentity,
    ResourceFinalizationPullRequestState, ResourceFinalizationReceipt, ResourceFinalizationResult,
    ResourceFinalizationState, ResourceFinalizationTransitionReceipt,
    ResourceFinalizationWorktreeIdentity, ResourceFinalizationWorktreeState, RuntimeContext, git,
    gitlab_fixture_caller, local_resources_deleted, post_merge_layout_fixture,
    validate_post_merge_sync_local_state,
};

fn github_pull_request_origin(identity: &ResourceFinalizationPullRequestIdentity) -> String {
    format!(
        "https://api.github.com/repos/example/fixture/pulls/{}",
        identity.number
    )
}

fn github_pull_request_body(
    identity: &ResourceFinalizationPullRequestIdentity,
    head_ref: &str,
) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "number": identity.number,
        "html_url": identity.url,
        "state": "closed",
        "merged": true,
        "merge_commit_sha": identity.merge_commit,
        "head": {
            "ref": head_ref,
            "sha": identity.head_revision,
            "repo": {"full_name": "example/fixture"}
        },
        "base": {
            "ref": identity.base_branch,
            "sha": identity.base_revision,
            "repo": {"full_name": "example/fixture"}
        }
    }))
    .expect("GitHub pull request observation serializes")
}

fn github_ref_origin(reference: &str) -> String {
    let branch = reference
        .strip_prefix("refs/heads/")
        .expect("branch ref has refs/heads prefix");
    format!("https://api.github.com/repos/example/fixture/git/ref/heads/{branch}")
}

pub(super) fn github_present_ref_body(reference: &str, sha: &str) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "ref": reference,
        "node_id": "fixture-node",
        "url": "https://api.github.com/repos/example/fixture/git/refs/heads/fixture",
        "object": {
            "sha": sha,
            "type": "commit",
            "url": "https://api.github.com/repos/example/fixture/git/commits/fixture"
        }
    }))
    .expect("GitHub present-ref observation serializes")
}

pub(super) fn github_deleted_ref_body(
    repository: &str,
    reference: &str,
    observation_id: &str,
    principal: &str,
    observed_at: &str,
) -> Vec<u8> {
    let branch = reference.strip_prefix("refs/heads/").unwrap();
    serde_json::to_vec(&serde_json::json!({
        "schemaVersion": 1,
        "observationId": observation_id,
        "principal": principal,
        "repository": repository,
        "ref": reference,
        "observedAt": observed_at,
        "accessCheck": {
            "observationId": observation_id,
            "principal": principal,
            "repository": repository,
            "ref": reference,
            "method": "GET",
            "url": format!("https://api.github.com/repos/{repository}/git/matching-refs/heads/{branch}"),
            "httpStatus": 200,
            "nextPageUrl": null,
            "refs": []
        },
        "refQuery": {
            "observationId": observation_id,
            "principal": principal,
            "repository": repository,
            "ref": reference,
            "method": "GET",
            "url": format!("https://api.github.com/repos/{repository}/git/ref/heads/{branch}"),
            "httpStatus": 404,
            "body": {
                "message": "Not Found",
                "documentation_url": "https://docs.github.com/rest/git/refs#get-a-reference",
                "status": "404"
            }
        }
    }))
    .expect("GitHub deleted-ref observation serializes")
}

pub(super) fn deleted_receipt(
    branch: &str,
    worktree: &Path,
    worktree_git_dir: &Path,
    common_dir: &Path,
) -> ResourceFinalizationReceipt {
    let revision = "head-1".to_owned();
    let branch = branch.to_owned();
    ResourceFinalizationReceipt {
        schema_version: cockpit_protocol::RESOURCE_FINALIZATION_POST_MERGE_SYNC_SCHEMA_VERSION,
        receipt_id: "receipt-1".into(),
        operation_id: "operation-1".into(),
        repository_id: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
            .into(),
        work_item_id: "WI-9997-post-merge-sync-fixture".into(),
        runtime_version: "test-runtime".into(),
        runtime_digest: Digest::sha256_bytes(b"runtime"),
        provider: "github".into(),
        pull_request: ResourceFinalizationPullRequestIdentity {
            number: 9001,
            url: "https://github.com/example/fixture/pull/9001".into(),
            head_revision: "source-head-revision".into(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            base_revision: "source-base-revision".into(),
            merge_commit: Some("source-merge-commit".into()),
        },
        branch: ResourceFinalizationBranchIdentity {
            name: branch.clone(),
            remote: "origin".into(),
            head_revision: revision.clone(),
        },
        worktree: ResourceFinalizationWorktreeIdentity {
            worktree_id: "worktree-1".into(),
            path: worktree.display().to_string(),
            branch: branch.clone(),
            head_revision: revision,
        },
        before: ResourceFinalizationState {
            pull_request: ResourceFinalizationPullRequestState::Merged,
            branch: ResourceFinalizationBranchState::Present,
            worktree: ResourceFinalizationWorktreeState::Clean,
        },
        after: ResourceFinalizationState {
            pull_request: ResourceFinalizationPullRequestState::Merged,
            branch: ResourceFinalizationBranchState::Deleted,
            worktree: ResourceFinalizationWorktreeState::Removed,
        },
        result: ResourceFinalizationResult {
            disposition: ResourceFinalizationDisposition::Deleted,
            failure_codes: Vec::new(),
            unknown_codes: Vec::new(),
        },
        actor: "human:test".into(),
        authority_source: "test".into(),
        reason: "test deleted post-merge sync resources".into(),
        timestamp: "2026-10-12T00:00:00Z".into(),
        contract_digest: None,
        contract_base_revision: None,
        resource_context: None,
        historical: None,
        post_merge_sync: Some(PostMergeSyncEvidence {
            lifecycle_layout: None,
            documentation: None,
            observation_selectors: None,
            source_pull_request: ResourceFinalizationPullRequestIdentity {
                number: 9001,
                url: "https://github.com/example/fixture/pull/9001".into(),
                head_revision: "source-head-revision".into(),
                base_branch: "main".into(),
                base_remote: "origin".into(),
                base_revision: "source-base-revision".into(),
                merge_commit: Some("source-merge-commit".into()),
            },
            sync_pull_request: ResourceFinalizationPullRequestIdentity {
                number: 9002,
                url: "https://github.com/example/fixture/pull/9002".into(),
                head_revision: "head-1".into(),
                base_branch: "main".into(),
                base_remote: "origin".into(),
                base_revision: "source-merge-commit".into(),
                merge_commit: Some("merge-commit".into()),
            },
            source_evidence_digest: Digest::sha256_bytes(b"source"),
            sync_evidence_digest: Digest::sha256_bytes(b"sync"),
            finish_revision: "finish-1".into(),
            archive_revision: "archive-1".into(),
            docs_revision: "head-1".into(),
            current_main_revision: "merge-commit".into(),
            remote_branch_ref: format!("refs/heads/{branch}"),
            remote_branch_state: PostMergeSyncRemoteBranchState::Deleted,
            remote_evidence_digest: Digest::sha256_bytes(b"remote"),
            git_common_dir: common_dir.display().to_string(),
            worktree_git_dir: worktree_git_dir.display().to_string(),
        }),
    }
}

pub(super) fn commit(root: &Path, message: &str) -> String {
    git(root, &["add", "--all"]);
    git(root, &["commit", "-q", "-m", message]);
    git(root, &["rev-parse", "HEAD"])
}

fn fixture_attempt_receipt(
    work_item_id: &str,
    bindings: &super::super::FinishAttemptBindings,
    passed: bool,
    execution_records: serde_json::Value,
    processes_spawned: u64,
    process_spawn_failures: u64,
) -> serde_json::Value {
    serde_json::json!({
        "workItemId": work_item_id,
        "repositoryId": bindings.repository_id,
        "runtimeVersion": bindings.runtime_version,
        "runtimeDigest": bindings.runtime_digest.to_string(),
        "results": [{
            "nodeId": "fixture-command",
            "passed": passed,
            "reused": false,
            "protected": false,
            "action": "execute",
            "state": "not_applicable",
            "reason": "reuse_not_configured",
            "receiptId": null,
            "outputDigest": Digest::sha256_bytes(b"fixture output").to_string(),
            "outputTruncated": false,
            "timedOut": false,
            "satisfiedBy": "execution"
        }],
        "executionRecords": execution_records,
        "receiptCandidates": [],
        "nodesPlanned": 1,
        "nodesExecuted": 1,
        "nodesReused": 0,
        "rerunStale": 0,
        "rerunUnknown": 0,
        "protectedNodesExecuted": 0,
        "protectedNodesSkipped": 0,
        "planningElapsedMs": 0,
        "executionElapsedMs": 1,
        "processesSpawned": processes_spawned,
        "maxConcurrentProcesses": processes_spawned,
        "processSpawnFailures": process_spawn_failures,
        "gitCalls": 0,
        "filesRead": 0,
        "filesHashed": 0,
        "elapsedMs": 1,
        "passed": passed
    })
}

fn fixture_attempt_command(bindings: &super::super::FinishAttemptBindings) -> serde_json::Value {
    serde_json::json!({
        "nodeId": "fixture-command",
        "program": "cargo",
        "args": ["test", "--locked", "--package", "cockpit-repository"],
        "scope": ["source.txt"],
        "stage": "task",
        "runner": "local",
        "runtimeDigest": bindings.runtime_digest.to_string(),
        "baseCommit": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        "timeoutSeconds": 10,
        "commandDigest": Digest::sha256_bytes(b"fixture command").to_string()
    })
}

fn fixture_attempt_value(
    work_item_id: &str,
    bindings: &super::super::FinishAttemptBindings,
    state: &str,
    passed: bool,
) -> serde_json::Value {
    let execution_records = if state == "precondition_rejected" {
        serde_json::json!([])
    } else {
        serde_json::json!([{
            "nodeId": "fixture-command",
            "commandDigest": Digest::sha256_bytes(b"fixture command").to_string(),
            "timeoutSeconds": 10,
            "deadlineMs": 1000,
            "spawned": true,
            "passed": passed,
            "exitCode": if passed { 0 } else { 1 },
            "stdout": "",
            "stderr": "",
            "stdoutTruncated": false,
            "stderrTruncated": false,
            "timedOut": false,
            "elapsedMs": 1
        }])
    };
    let processes_spawned = if state == "precondition_rejected" {
        0
    } else {
        1
    };
    let receipt = if state == "precondition_rejected" {
        serde_json::Value::Null
    } else {
        fixture_attempt_receipt(
            work_item_id,
            bindings,
            passed,
            execution_records.clone(),
            processes_spawned,
            0,
        )
    };
    let mut attempt = serde_json::json!({
        "protocolVersion": 1,
        "schemaVersion": 1,
        "kind": "verification_attempt",
        "state": state,
        "workItemId": work_item_id,
        "repositoryId": bindings.repository_id,
        "runtimeVersion": bindings.runtime_version,
        "runtimeDigest": bindings.runtime_digest.to_string(),
        "contractDigest": bindings.contract_digest.to_string(),
        "contractExecutionScopeDigest": bindings.scope_digest.to_string(),
        "repositorySnapshotDigest": bindings.snapshot_digest.to_string(),
        "commands": [fixture_attempt_command(bindings)],
        "passed": passed,
        "processesSpawned": processes_spawned,
        "executionRecords": execution_records,
        "receipt": receipt,
        "createdAt": "2026-10-12T00:00:00Z"
    });
    if state == "formal_receipt_rejected" {
        attempt["diagnostic"] =
            serde_json::json!({"code": "fixture_rejected", "message": "fixture diagnostic"});
    }
    seal_attempt(&mut attempt);
    attempt
}

fn seal_attempt(attempt: &mut serde_json::Value) {
    if let Some(object) = attempt.as_object_mut() {
        object.remove("attemptId");
    }
    let digest = cockpit_protocol::digest_json(&attempt).unwrap();
    attempt["attemptId"] = serde_json::json!(digest.to_string());
}

fn attempt_filename_digest(attempt: &serde_json::Value) -> String {
    attempt["attemptId"]
        .as_str()
        .unwrap()
        .strip_prefix("sha256:")
        .unwrap()
        .to_owned()
}

fn append_attempt(
    root: &Path,
    work_item_id: &str,
    bindings: &super::super::FinishAttemptBindings,
) -> String {
    let attempt = fixture_attempt_value(work_item_id, bindings, "execution_failed", false);
    let suffix = attempt["attemptId"]
        .as_str()
        .unwrap()
        .strip_prefix("sha256:")
        .unwrap()
        .to_owned();
    let path = root.join(format!(
        ".ai/evidence/{work_item_id}.verification-attempt.{suffix}.json"
    ));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, serde_json::to_vec_pretty(&attempt).unwrap()).unwrap();
    suffix
}

fn fixture_finish_bindings(
    root: &Path,
    work_item_id: &str,
) -> (String, super::super::FinishAttemptBindings) {
    let contract_path = root.join(format!(
        ".ai/work-items/active/{work_item_id}.contract.json"
    ));
    std::fs::create_dir_all(contract_path.parent().unwrap()).unwrap();
    let contract = serde_json::json!({"workItemId": work_item_id, "scope": ["source.txt"]});
    std::fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&contract).unwrap(),
    )
    .unwrap();
    let source_head = commit(root, "source Contract");
    let contract_digest = super::super::super::canonical_contract_digest(&contract).unwrap();
    let scope_digest = cockpit_protocol::digest_json(&serde_json::json!({
        "scope": contract["scope"],
    }))
    .unwrap();
    let bindings = super::super::FinishAttemptBindings {
        repository_id: super::super::super::repository_id(root).to_string(),
        contract_digest,
        scope_digest,
        snapshot_digest: Digest::sha256_bytes(b"fixture source snapshot"),
        runtime_version: "test-runtime".into(),
        runtime_digest: Digest::sha256_bytes(b"test runtime"),
    };
    (source_head, bindings)
}

fn write_finish_verification(
    root: &Path,
    work_item_id: &str,
    bindings: &super::super::FinishAttemptBindings,
) {
    let evidence = root.join(format!(".ai/evidence/{work_item_id}.verification.json"));
    std::fs::create_dir_all(evidence.parent().unwrap()).unwrap();
    let value = serde_json::json!({
        "passed": true,
        "repositoryId": bindings.repository_id,
        "contractDigest": bindings.contract_digest.to_string(),
        "repositorySnapshotDigest": bindings.snapshot_digest.to_string(),
        "runtimeVersion": bindings.runtime_version,
        "runtimeDigest": bindings.runtime_digest.to_string(),
        "receipt": {
            "passed": true,
            "runtimeVersion": bindings.runtime_version,
            "runtimeDigest": bindings.runtime_digest.to_string()
        }
    });
    std::fs::write(evidence, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}

pub(super) fn post_merge_history_fixture() -> tempfile::TempDir {
    let fixture = tempfile::tempdir().expect("fixture directory");
    let root = fixture.path();
    git(root, &["init", "-q"]);
    git(root, &["config", "user.name", "AI Cockpit Tests"]);
    git(root, &["config", "user.email", "tests@example.invalid"]);
    std::fs::write(root.join("source.txt"), "synthetic source\n").unwrap();
    commit(root, "source head");
    fixture
}

#[test]
fn parallel_historical_checkouts_own_distinct_directories() {
    let fixture = post_merge_history_fixture();
    let revision = git(fixture.path(), &["rev-parse", "HEAD"]);
    let barrier = std::sync::Barrier::new(8);
    let checkouts = std::thread::scope(|scope| {
        let handles = (0..8)
            .map(|_| {
                let root = fixture.path();
                let revision = &revision;
                let barrier = &barrier;
                scope.spawn(move || {
                    barrier.wait();
                    super::super::materialize_git_revision(root, revision)
                        .expect("each observer owns an isolated checkout")
                })
            })
            .collect::<Vec<_>>();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("observer completed"))
            .collect::<Vec<_>>()
    });
    let distinct = checkouts
        .iter()
        .map(|checkout| checkout.repository.clone())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(distinct.len(), checkouts.len());
    let mut checkouts = checkouts.into_iter();
    let first = checkouts.next().expect("first checkout");
    let removed = first
        .repository
        .parent()
        .expect("checkout parent")
        .to_owned();
    assert_eq!(git(&first.repository, &["rev-parse", "HEAD"]), revision);
    drop(first);
    assert!(!removed.exists());
    for other in checkouts {
        assert_eq!(git(&other.repository, &["rev-parse", "HEAD"]), revision);
    }
}

fn cutoff_report_archive_stage_fixture(
    id: &str,
    policy_before_finish: bool,
    remove_finish_policy: bool,
) -> (tempfile::TempDir, String, String) {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let active = root.join(format!(".ai/work-items/active/{id}"));
    let archive = root.join(format!(".ai/work-items/archive/{id}"));
    std::fs::create_dir_all(active.parent().unwrap()).unwrap();

    let active_reference = format!(".ai/work-items/active/{id}.contract.json");
    let report = serde_json::json!({
        "schemaVersion": 1,
        "usage": {"state": "unknown"},
        "sections": {"evidence": [{"evidenceRefs": [active_reference]}]}
    });
    let report_bytes = serde_json::to_vec_pretty(&report).unwrap();
    let markdown = format!("# Report\n\nEvidence: `{active_reference}`\n").into_bytes();
    let policy = super::super::super::new_task_outcome_projection_policy(
        &Digest::sha256_bytes(b"fixture repository").to_string(),
        id,
        Digest::sha256_bytes(b"fixture contract"),
        Digest::sha256_bytes(b"fixture source snapshot"),
        "fixture-runtime",
        Digest::sha256_bytes(b"fixture runtime"),
    );
    let policy_value = serde_json::to_value(&policy).unwrap();
    let predecessor_summary = if policy_before_finish {
        serde_json::json!({
            "state": "checkpointed",
            "taskOutcomeProjectionPolicy": policy_value,
            "lifecycleFacts": {}
        })
    } else {
        serde_json::json!({"state": "checkpointed", "lifecycleFacts": {}})
    };
    std::fs::write(
        format!("{}.contract.json", active.display()),
        b"{\"workItemId\":\"fixture\"}\n",
    )
    .unwrap();
    std::fs::write(
        format!("{}.summary.json", active.display()),
        serde_json::to_vec_pretty(&predecessor_summary).unwrap(),
    )
    .unwrap();
    std::fs::write(
        format!("{}.events.jsonl", active.display()),
        format!("{{\"workItemId\":\"{id}\"}}\n"),
    )
    .unwrap();
    commit(root, "persist finish-time projection policy");

    let binding = cockpit_protocol::TaskOutcomeProjectionFinishBinding {
        schema_version: 1,
        projection_policy_digest: cockpit_protocol::digest_json(&policy).unwrap(),
        task_report_json_digest: Digest::sha256_bytes(&report_bytes),
        task_report_markdown_digest: Digest::sha256_bytes(&markdown),
    };
    let finish_summary = if remove_finish_policy {
        serde_json::json!({"state": "finish_ready", "lifecycleFacts": {}})
    } else if policy_before_finish {
        serde_json::json!({
            "state": "finish_ready",
            "taskOutcomeProjectionPolicy": policy_value,
            "lifecycleFacts": {
                "taskOutcomeProjectionFinishBinding": binding
            }
        })
    } else {
        serde_json::json!({"state": "finish_ready", "lifecycleFacts": {}})
    };
    let outcome = serde_json::json!({
        "taskOutcomeReport": report,
        "taskReportDigest": Digest::sha256_bytes(&report_bytes),
        "taskReportMarkdownDigest": Digest::sha256_bytes(&markdown)
    });
    std::fs::write(
        format!("{}.summary.json", active.display()),
        serde_json::to_vec_pretty(&finish_summary).unwrap(),
    )
    .unwrap();
    std::fs::write(
        format!("{}.outcome.json", active.display()),
        serde_json::to_vec_pretty(&outcome).unwrap(),
    )
    .unwrap();
    std::fs::write(
        format!("{}.task-report.json", active.display()),
        &report_bytes,
    )
    .unwrap();
    std::fs::write(format!("{}.task-report.md", active.display()), &markdown).unwrap();
    let finish = commit(root, "finish with a cutoff-bound report");

    std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
    for suffix in ["contract.json", "summary.json", "events.jsonl"] {
        let source = std::fs::read(format!("{}.{}", active.display(), suffix)).unwrap();
        std::fs::write(
            format!("{}.{}", archive.display(), suffix),
            super::super::super::normalized_archive_artifact_bytes(suffix, &source, id).unwrap(),
        )
        .unwrap();
    }
    std::fs::write(
        format!("{}.task-report.json", archive.display()),
        &report_bytes,
    )
    .unwrap();
    std::fs::write(format!("{}.task-report.md", archive.display()), &markdown).unwrap();
    let outcome_bytes = std::fs::read(format!("{}.outcome.json", active.display())).unwrap();
    let mut archived_outcome: serde_json::Value = serde_json::from_slice(
        &super::super::super::normalized_archive_artifact_bytes("outcome.json", &outcome_bytes, id)
            .unwrap(),
    )
    .unwrap();
    if policy_before_finish {
        archived_outcome["taskOutcomeReport"] = report.clone();
    }
    archived_outcome["taskReportDigest"] =
        serde_json::json!(Digest::sha256_bytes(&report_bytes).to_string());
    archived_outcome["taskReportMarkdownDigest"] =
        serde_json::json!(Digest::sha256_bytes(&markdown).to_string());
    std::fs::write(
        format!("{}.outcome.json", archive.display()),
        serde_json::to_vec_pretty(&archived_outcome).unwrap(),
    )
    .unwrap();
    let archive_revision = commit(root, "archive the cutoff-bound report");
    (fixture, finish, archive_revision)
}

fn fixture_finish_checkpoint(
    id: &str,
    bindings: &super::super::FinishAttemptBindings,
    state: &str,
) -> serde_json::Value {
    let attempt = fixture_attempt_value(id, bindings, "execution_completed", true);
    let mut value = serde_json::json!({});
    for key in [
        "protocolVersion",
        "schemaVersion",
        "workItemId",
        "repositoryId",
        "runtimeVersion",
        "runtimeDigest",
        "contractDigest",
        "contractExecutionScopeDigest",
        "repositorySnapshotDigest",
        "commands",
        "createdAt",
    ] {
        value[key] = attempt[key].clone();
    }
    value["state"] = state.into();
    value["passed"] = false.into();
    value["postExecutionIdentityValidated"] = false.into();
    let mut receipt = attempt["receipt"].clone();
    for key in [
        "workItemId",
        "repositoryId",
        "runtimeVersion",
        "runtimeDigest",
    ] {
        receipt.as_object_mut().unwrap().remove(key);
    }
    receipt["timeoutSeconds"] = 10.into();
    if matches!(state, "run_prepared" | "run_completed" | "interrupted") {
        value["kind"] = "verification_run_checkpoint".into();
        value["runId"] = Digest::sha256_bytes(b"native fixture run")
            .to_string()
            .into();
        let command = &mut value["commands"][0];
        command["plannedNode"] = serde_json::json!({
            "nodeId": command["nodeId"],
            "program": command["program"],
            "args": command["args"],
            "timeoutSeconds": command["timeoutSeconds"],
            "identityBinding": {
                "commandDigest": command["commandDigest"],
                "repositoryId": bindings.repository_id,
                "repositorySnapshotDigest": bindings.snapshot_digest.to_string(),
                "runtimeDigest": bindings.runtime_digest.to_string(),
                "profileDigest": null
            },
            "dependencies": [],
            "action": "execute",
            "state": "unknown",
            "reason": "local_store_or_identity_unknown",
            "receiptId": null,
            "bindingMismatches": [],
            "satisfiedBy": "execution",
            "planningElapsedMs": 0,
            "localNodeReuseReason": "local_store_or_identity_unknown",
            "reuseAuthorization": "fresh_required_by_native_observation"
        });
        if state == "run_completed" {
            let mut parent = attempt.clone();
            parent["runId"] = value["runId"].clone();
            seal_attempt(&mut parent);
            value["parentAttemptId"] = parent["attemptId"].clone();
        } else if state == "interrupted" {
            value["completedNodes"] = serde_json::json!(["fixture-command"]);
            value["completedReceipts"] = serde_json::json!([receipt]);
            value["unavailableNodes"] = serde_json::json!([]);
            value["unstartedNodes"] = serde_json::json!([]);
            value["diagnostic"] = serde_json::json!({
                "phase": "post_execution", "message": "native observation unavailable"
            });
        }
    } else {
        value["kind"] = "verification_execution_checkpoint".into();
        value["executionId"] = Digest::sha256_bytes(b"native fixture execution")
            .to_string()
            .into();
        value["executionRecords"] = serde_json::json!([]);
        value["processesSpawned"] = 0.into();
        value["receipt"] = serde_json::Value::Null;
        if state == "node_execution_completed" {
            value["executionRecords"] = receipt["executionRecords"].clone();
            value["processesSpawned"] = receipt["processesSpawned"].clone();
            value["receipt"] = receipt;
        } else if state == "execution_outcome_unavailable" {
            value["processesSpawned"] = serde_json::Value::Null;
            value["diagnostic"] = serde_json::json!({
                "code": "executor_outcome_unavailable", "message": "native worker unavailable"
            });
        }
    }
    seal_finish_checkpoint(&mut value);
    value
}

fn seal_finish_checkpoint(value: &mut serde_json::Value) {
    value.as_object_mut().unwrap().remove("checkpointId");
    value["checkpointId"] = serde_json::json!(cockpit_protocol::digest_json(value).unwrap());
}

fn finish_checkpoint_filename_digest(value: &serde_json::Value) -> String {
    value["checkpointId"]
        .as_str()
        .unwrap()
        .strip_prefix("sha256:")
        .unwrap()
        .to_owned()
}

#[test]
fn signed_dispatch_stage_accepts_only_the_natively_attested_finish_artifact() {
    let _fixture_case = crate::windows_fixture_observation::case(55);
    use crate::verification_admission::{test_host, with_verification_admission_host};
    let host = test_host(gitlab_fixture_caller());
    with_verification_admission_host(host, || {
        let (_fixture, root, _, receipt, _) = post_merge_layout_fixture(4, false, true);
        let sync = receipt.post_merge_sync.as_ref().unwrap();
        let parent = super::super::single_parent(&root, &sync.finish_revision).unwrap();
        let merge = sync.sync_pull_request.merge_commit.as_deref().unwrap();
        let observed = |enabled| {
            super::super::validate_layout_attempt_history(
                &root,
                &receipt.work_item_id,
                &sync.source_pull_request.head_revision,
                &parent,
                &sync.finish_revision,
                merge,
                enabled,
            )
            .unwrap()
        };
        assert!(observed(false).is_none());
        let validated = observed(true).expect("one dispatch is pinned by the native attestation");
        let only = validated.dispatch_path;
        assert!(validated.predecessor_verification_oid.is_none());
        assert!(!validated.predecessor_outcome_exists);
        let verification_path = format!(".ai/evidence/{}.verification.json", receipt.work_item_id);
        assert_eq!(
            validated.evidence.bytes,
            super::super::git_blob_bytes(&root, &sync.finish_revision, &verification_path).unwrap(),
        );
        assert!(only.contains(".verification-dispatch."));
        assert!(!super::super::git_path_exists(&root, &parent, &only));
        super::super::require_same_git_blob(&root, &sync.finish_revision, merge, &only).unwrap();
    });
}

#[test]
fn historical_first_projection_rejects_retry_or_non_admitted_preflight_without_writes() {
    let _fixture_case = crate::windows_fixture_observation::case(54);
    use crate::verification_admission::{test_host, with_verification_admission_host};
    let host = test_host(gitlab_fixture_caller());
    with_verification_admission_host(host, || {
        let (_fixture, root, _, receipt, runtime) = post_merge_layout_fixture(4, false, true);
        let id = &receipt.work_item_id;
        let sync = receipt.post_merge_sync.as_ref().unwrap();
        let parent = super::super::single_parent(&root, &sync.finish_revision).unwrap();
        let checkout = super::super::materialize_git_revision(&root, &parent).unwrap();
        let isolated = &checkout.repository;
        let contract_path = isolated.join(format!(".ai/work-items/active/{id}.contract.json"));
        let summary_path = isolated.join(format!(".ai/work-items/active/{id}.summary.json"));
        let private_scaffold = isolated.join(format!(".git/cockpit-scaffold-finish-{id}.json"));
        let before_summary = std::fs::read(&summary_path).unwrap();
        let summary: serde_json::Value = serde_json::from_slice(&before_summary).unwrap();
        let contract = super::super::read_contract(&contract_path).unwrap();
        let snapshot = cockpit_git::GitRepository::discover(isolated)
            .unwrap()
            .snapshot()
            .unwrap();
        let evidence_relative = format!(".ai/evidence/{id}.verification.json");
        let evidence =
            super::super::git_json(&root, &sync.finish_revision, &evidence_relative).unwrap();
        let attempt_path =
            crate::verification_admission::attested_attempt_path(&root, id, &evidence).unwrap();
        let attempt = super::super::git_json(&root, &sync.finish_revision, &attempt_path).unwrap();
        let attempt_id =
            crate::verification_admission::exact_attempt(&root, &evidence, &attempt).unwrap();
        let proof =
            crate::verification_admission::historical_admission(&root, &evidence, attempt_id)
                .unwrap();
        for (field, value) in [
            ("recoveryRetryPending", serde_json::json!(true)),
            ("preflightState", serde_json::json!("red")),
            ("preflightState", serde_json::json!("not_run")),
        ] {
            let mut candidate = summary.clone();
            candidate[field] = value;
            let unchanged = candidate.clone();
            let rejection = crate::lifecycle::project_signed_historical_first_verification(
                isolated,
                &contract_path,
                &contract,
                crate::lifecycle::SignedHistoricalVerificationObservation {
                    snapshot: &snapshot,
                    observed_changed_paths: &proof.binding.observed_changed_paths,
                },
                &evidence,
                &runtime,
                &mut candidate,
            )
            .unwrap_err();
            assert!(
                rejection
                    .to_string()
                    .contains("supported first verification"),
                "{rejection}"
            );
            assert_eq!(unchanged, candidate);
        }
        assert_eq!(std::fs::read(&summary_path).unwrap(), before_summary);
        assert!(!private_scaffold.exists());
        assert!(!isolated.join(evidence_relative).exists());
    });
}

#[test]
fn signed_dispatch_is_exact_and_never_counts_as_an_attempt_or_terminal_result() {
    let fixture = post_merge_history_fixture();
    let id = "WI-9970-post-merge-sync-fixture";
    let (_, bindings) = fixture_finish_bindings(fixture.path(), id);
    let terminal = fixture_finish_checkpoint(id, &bindings, "node_execution_completed");
    let mut dispatch = fixture_finish_checkpoint(id, &bindings, "dispatch_admitted");
    dispatch["processesSpawned"] = serde_json::Value::Null;
    seal_finish_checkpoint(&mut dispatch);
    let digest = finish_checkpoint_filename_digest(&dispatch);
    assert!(super::super::finish_checkpoint_matches_kind(
        &dispatch, &digest, id, &bindings, true
    ));
    assert!(!super::super::finish_checkpoint_matches(
        &dispatch, &digest, id, &bindings
    ));
    assert!(!super::super::finish_checkpoint_matches_kind(
        &dispatch,
        &"0".repeat(64),
        id,
        &bindings,
        true
    ));
    let receipt = &terminal["receipt"];
    assert!(super::super::signed_terminal_matches_dispatch(
        &terminal, &dispatch, receipt
    ));
    let mut wrong = dispatch.clone();
    wrong["executionId"] =
        serde_json::json!(Digest::sha256_bytes(b"different synthetic execution"));
    seal_finish_checkpoint(&mut wrong);
    assert!(!super::super::signed_terminal_matches_dispatch(
        &terminal, &wrong, receipt
    ));
    let mut multi = receipt.clone();
    multi["nodesExecuted"] = 2.into();
    assert!(!super::super::signed_terminal_matches_dispatch(
        &terminal, &dispatch, &multi
    ));
    let mut orphan = terminal.clone();
    orphan["state"] = "execution_prepared".into();
    orphan["executionRecords"] = serde_json::json!([]);
    assert!(!super::super::signed_terminal_matches_dispatch(
        &orphan, &dispatch, receipt
    ));
    let prefix = format!(".ai/evidence/{id}.verification-dispatch.");
    let path = format!("{prefix}{digest}.json");
    assert_eq!(
        super::super::single_signed_dispatch_path(std::slice::from_ref(&path), &prefix),
        Ok(Some(path.as_str()))
    );
    assert_eq!(
        super::super::single_signed_dispatch_path(&["different-file.json".into()], &prefix),
        Ok(None)
    );
    assert!(super::super::single_signed_dispatch_path(&[path.clone(), path], &prefix).is_err());
}

#[test]
fn signed_dispatch_reader_requires_bounded_exact_regular_committed_json() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let read = cockpit_git::GitRepository::discover(root).unwrap();
    let path = ".ai/evidence/WI-9970-signed-reader-probe.json";
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    let absent = git(root, &["rev-parse", "HEAD"]);
    assert_eq!(
        super::super::signed_layout_blob_oid(&read, &absent, path),
        Ok(None)
    );
    assert!(super::super::signed_layout_json(&read, &absent, path).is_err());

    std::fs::write(&file, br#"{"state":"unchanged"}"#).unwrap();
    let original = commit(root, "commit bounded regular evidence fixture");
    let (oid, value) = super::super::signed_layout_json(&read, &original, path).unwrap();
    assert_eq!(value, serde_json::json!({"state":"unchanged"}));
    std::fs::write(&file, br#"{"state":"changed"}"#).unwrap();
    let changed = commit(root, "commit different evidence fixture");
    assert_ne!(
        super::super::signed_layout_blob_oid(&read, &changed, path).unwrap(),
        Some(oid)
    );
    assert_eq!(
        super::super::signed_layout_json(&read, &original, path)
            .unwrap()
            .1,
        value
    );

    git(root, &["update-index", "--chmod=+x", "--", path]);
    git(root, &["commit", "-qm", "mode-only fixture variation"]);
    let executable = git(root, &["rev-parse", "HEAD"]);
    assert!(super::super::signed_layout_blob_oid(&read, &executable, path).is_err());
    git(root, &["update-index", "--chmod=-x", "--", path]);
    git(root, &["commit", "-qm", "restore regular fixture mode"]);

    let mut oversized = br#"{"state":"oversized"}"#.to_vec();
    oversized.resize(crate::MAX_EXTERNAL_EVIDENCE_BYTES + 1, b' ');
    assert!(serde_json::from_slice::<serde_json::Value>(&oversized).is_ok());
    for (bytes, message) in [
        (
            br#"{"state":"duplicate","state":"duplicate"}"#.to_vec(),
            "malformed duplicate key fixture",
        ),
        (oversized, "oversized valid inert JSON fixture"),
    ] {
        std::fs::write(&file, bytes).unwrap();
        let revision = commit(root, message);
        assert!(
            super::super::signed_layout_blob_oid(&read, &revision, path)
                .unwrap()
                .is_some()
        );
        assert!(super::super::signed_layout_json(&read, &revision, path).is_err());
    }
}

#[test]
fn post_merge_sync_finish_history_accepts_native_diagnostic_checkpoint_commits() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let id = "WI-9970-post-merge-sync-fixture";
    let (source, bindings) = fixture_finish_bindings(root, id);
    for state in [
        "run_prepared",
        "execution_prepared",
        "node_execution_completed",
        "run_completed",
    ] {
        let value = fixture_finish_checkpoint(id, &bindings, state);
        let suffix = finish_checkpoint_filename_digest(&value);
        let path = root.join(format!(
            ".ai/evidence/{id}.verification-attempt.{suffix}.json"
        ));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
        commit(root, state);
    }
    let mut parent = fixture_attempt_value(id, &bindings, "execution_completed", true);
    parent["runId"] = Digest::sha256_bytes(b"native fixture run")
        .to_string()
        .into();
    seal_attempt(&mut parent);
    let suffix = attempt_filename_digest(&parent);
    let path = root.join(format!(
        ".ai/evidence/{id}.verification-attempt.{suffix}.json"
    ));
    std::fs::write(path, serde_json::to_vec_pretty(&parent).unwrap()).unwrap();
    commit(
        root,
        "append the actual successful run parent after its checkpoint",
    );
    write_finish_verification(root, id, &bindings);
    let evidence_path = root.join(format!(".ai/evidence/{id}.verification.json"));
    let mut formal: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&evidence_path).unwrap()).unwrap();
    formal["receipt"] = parent["receipt"].clone();
    std::fs::write(evidence_path, serde_json::to_vec_pretty(&formal).unwrap()).unwrap();
    let finish = commit(root, "finish after native diagnostic commits");
    super::super::validate_finish_attempt_history(root, id, &source, &finish, &finish)
        .expect("native checkpoint commits remain validated immutable history");
    let completed = fixture_finish_checkpoint(id, &bindings, "run_completed");
    for key in ["parentAttemptId", "runId"] {
        let mut forged = completed.clone();
        forged[key] = Digest::sha256_bytes(b"unrelated run parent")
            .to_string()
            .into();
        seal_finish_checkpoint(&mut forged);
        assert!(
            super::super::validate_finish_checkpoint_parent(
                root, &finish, &finish, &forged, id, &bindings
            )
            .is_err(),
            "a terminal diagnostic must resolve an actual matching successful parent: {key}"
        );
    }
}

#[test]
fn post_merge_sync_finish_checkpoint_accepts_native_states_without_claiming_success() {
    let fixture = post_merge_history_fixture();
    let id = "WI-9971-post-merge-sync-fixture";
    let (_, bindings) = fixture_finish_bindings(fixture.path(), id);
    for state in [
        "run_prepared",
        "run_completed",
        "interrupted",
        "execution_prepared",
        "node_execution_completed",
        "execution_outcome_unavailable",
    ] {
        let value = fixture_finish_checkpoint(id, &bindings, state);
        assert_eq!(value["passed"], false);
        assert_eq!(value["postExecutionIdentityValidated"], false);
        assert!(
            super::super::finish_attempt_matches(
                &value,
                &finish_checkpoint_filename_digest(&value),
                id,
                &bindings
            ),
            "native {state} checkpoint"
        );
    }
    let mut reused = fixture_finish_checkpoint(id, &bindings, "node_execution_completed");
    reused["receipt"]
        .as_object_mut()
        .unwrap()
        .remove("executionRecords");
    reused["executionRecords"] = serde_json::Value::Null;
    reused["processesSpawned"] = 0.into();
    for key in [
        "nodesExecuted",
        "processesSpawned",
        "maxConcurrentProcesses",
        "executionElapsedMs",
    ] {
        reused["receipt"][key] = 0.into();
    }
    reused["receipt"]["nodesReused"] = 1.into();
    reused["receipt"]["results"][0]["reused"] = true.into();
    reused["receipt"]["results"][0]["action"] = "reuse".into();
    reused["receipt"]["results"][0]["state"] = "fresh".into();
    reused["receipt"]["results"][0]["satisfiedBy"] = "reused_receipt".into();
    reused["receipt"]["results"][0]["reason"] = "fresh_exact_binding".into();
    reused["receipt"]["results"][0]["receiptId"] = Digest::sha256_bytes(b"native fixture reuse")
        .to_string()
        .into();
    seal_finish_checkpoint(&mut reused);
    assert!(
        super::super::finish_attempt_matches(
            &reused,
            &finish_checkpoint_filename_digest(&reused),
            id,
            &bindings
        ),
        "native pure reuse omits receipt records and copies null to its checkpoint"
    );
    for spawned in [true, false] {
        let mut failed = fixture_finish_checkpoint(id, &bindings, "node_execution_completed");
        failed["receipt"]["passed"] = false.into();
        failed["receipt"]["results"][0]["passed"] = false.into();
        failed["receipt"]["executionRecords"][0]["passed"] = false.into();
        failed["receipt"]["executionRecords"][0]["spawned"] = spawned.into();
        failed["receipt"]["executionRecords"][0]["exitCode"] = if spawned {
            1.into()
        } else {
            serde_json::Value::Null
        };
        failed["receipt"]["processesSpawned"] = u64::from(spawned).into();
        failed["receipt"]["processSpawnFailures"] = u64::from(!spawned).into();
        failed["executionRecords"] = failed["receipt"]["executionRecords"].clone();
        failed["processesSpawned"] = failed["receipt"]["processesSpawned"].clone();
        seal_finish_checkpoint(&mut failed);
        assert!(
            super::super::finish_attempt_matches(
                &failed,
                &finish_checkpoint_filename_digest(&failed),
                id,
                &bindings
            ),
            "native failed observation with spawned={spawned}"
        );
    }
    for unavailable in [true, false] {
        let mut interrupted = fixture_finish_checkpoint(id, &bindings, "interrupted");
        interrupted["completedNodes"] = serde_json::json!([]);
        interrupted["completedReceipts"] = serde_json::json!([]);
        if unavailable {
            interrupted["unavailableNodes"] = serde_json::json!([{
                "nodeId": "fixture-command", "executionState": "unknown", "diagnostic": "worker unavailable"
            }]);
        } else {
            interrupted["unstartedNodes"] = serde_json::json!(["fixture-command"]);
        }
        seal_finish_checkpoint(&mut interrupted);
        assert!(
            super::super::finish_attempt_matches(
                &interrupted,
                &finish_checkpoint_filename_digest(&interrupted),
                id,
                &bindings
            ),
            "native interrupted partition with unavailable={unavailable}"
        );
    }
}

#[test]
fn post_merge_sync_finish_checkpoint_rejects_resealed_identity_and_header_forgery() {
    let fixture = post_merge_history_fixture();
    let id = "WI-9972-post-merge-sync-fixture";
    let (_, bindings) = fixture_finish_bindings(fixture.path(), id);
    for state in [
        "run_prepared",
        "run_completed",
        "execution_prepared",
        "node_execution_completed",
    ] {
        let valid = fixture_finish_checkpoint(id, &bindings, state);
        assert!(!super::super::finish_attempt_matches(
            &valid,
            &"0".repeat(64),
            id,
            &bindings
        ));
        let mut unsealed = valid.clone();
        unsealed["createdAt"] = "2026-10-13T00:00:00Z".into();
        assert!(!super::super::finish_attempt_matches(
            &unsealed,
            &finish_checkpoint_filename_digest(&unsealed),
            id,
            &bindings
        ));
        for (pointer, bad) in [
            ("/kind", serde_json::json!("unknown_checkpoint")),
            ("/state", serde_json::json!("execution_completed")),
            ("/protocolVersion", serde_json::json!(2)),
            ("/schemaVersion", serde_json::json!(2)),
            ("/workItemId", serde_json::json!("WI-0000-wrong")),
            (
                "/repositoryId",
                serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
            ),
            ("/runtimeVersion", serde_json::json!("wrong")),
            (
                "/runtimeDigest",
                serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
            ),
            (
                "/contractDigest",
                serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
            ),
            (
                "/contractExecutionScopeDigest",
                serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
            ),
            (
                "/repositorySnapshotDigest",
                serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
            ),
            ("/createdAt", serde_json::json!("invalid")),
            ("/passed", serde_json::json!(true)),
            ("/postExecutionIdentityValidated", serde_json::json!(true)),
            ("/commands/0/timeoutSeconds", serde_json::json!(0)),
            ("/commands/0/commandDigest", serde_json::json!("invalid")),
            (
                "/commands/0/runtimeDigest",
                serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
            ),
            ("/commands/0/args", serde_json::json!([1])),
        ] {
            let mut forged = valid.clone();
            *forged.pointer_mut(pointer).unwrap() = bad;
            seal_finish_checkpoint(&mut forged);
            assert!(
                !super::super::finish_attempt_matches(
                    &forged,
                    &finish_checkpoint_filename_digest(&forged),
                    id,
                    &bindings
                ),
                "reject {state} mutation {pointer}"
            );
        }
        let mut invalid_id = valid.clone();
        invalid_id[if state.starts_with("run_") {
            "runId"
        } else {
            "executionId"
        }] = "invalid".into();
        seal_finish_checkpoint(&mut invalid_id);
        assert!(!super::super::finish_attempt_matches(
            &invalid_id,
            &finish_checkpoint_filename_digest(&invalid_id),
            id,
            &bindings
        ));
        let mut invalid_digest = valid.clone();
        invalid_digest["checkpointId"] = "invalid".into();
        assert!(!super::super::finish_attempt_matches(
            &invalid_digest,
            &"0".repeat(64),
            id,
            &bindings
        ));
        let mut forged = valid.clone();
        forged["attemptId"] = Digest::sha256_bytes(b"forged attempt").to_string().into();
        seal_finish_checkpoint(&mut forged);
        assert!(!super::super::finish_attempt_matches(
            &forged,
            &finish_checkpoint_filename_digest(&forged),
            id,
            &bindings
        ));
    }
}

#[test]
fn post_merge_sync_finish_checkpoint_rejects_resealed_state_and_receipt_forgery() {
    let fixture = post_merge_history_fixture();
    let id = "WI-9973-post-merge-sync-fixture";
    let (_, bindings) = fixture_finish_bindings(fixture.path(), id);
    let completed = fixture_finish_checkpoint(id, &bindings, "node_execution_completed");
    for (pointer, bad) in [
        ("/processesSpawned", serde_json::json!(0)),
        (
            "/executionRecords/0/commandDigest",
            serde_json::json!(Digest::sha256_bytes(b"wrong").to_string()),
        ),
        ("/receipt/nodesPlanned", serde_json::json!(2)),
        ("/receipt/nodesExecuted", serde_json::json!(0)),
        ("/receipt/nodesReused", serde_json::json!(1)),
        ("/receipt/processesSpawned", serde_json::json!(0)),
        ("/receipt/processSpawnFailures", serde_json::json!(1)),
        ("/receipt/maxConcurrentProcesses", serde_json::json!(2)),
        ("/receipt/rerunUnknown", serde_json::json!(1)),
        ("/receipt/protectedNodesExecuted", serde_json::json!(1)),
        ("/receipt/results/0/nodeId", serde_json::json!("undeclared")),
        ("/receipt/results/0/passed", serde_json::json!(false)),
        ("/receipt/timeoutSeconds", serde_json::json!(11)),
    ] {
        let mut forged = completed.clone();
        *forged.pointer_mut(pointer).unwrap() = bad;
        seal_finish_checkpoint(&mut forged);
        assert!(
            !super::super::finish_attempt_matches(
                &forged,
                &finish_checkpoint_filename_digest(&forged),
                id,
                &bindings
            ),
            "reject completed mutation {pointer}"
        );
    }
    for (key, bad) in [
        (
            "commandDigest",
            serde_json::json!(Digest::sha256_bytes(b"wrong command").to_string()),
        ),
        ("timeoutSeconds", serde_json::json!(11)),
        ("exitCode", serde_json::json!(1)),
        ("spawned", serde_json::json!(false)),
        ("timedOut", serde_json::json!(true)),
        ("stdout", serde_json::json!("not hex")),
    ] {
        let mut forged = completed.clone();
        forged["executionRecords"][0][key] = bad.clone();
        forged["receipt"]["executionRecords"][0][key] = bad;
        seal_finish_checkpoint(&mut forged);
        assert!(
            !super::super::finish_attempt_matches(
                &forged,
                &finish_checkpoint_filename_digest(&forged),
                id,
                &bindings
            ),
            "matching duplicated records still must be native execution facts: {key}"
        );
    }
    let mut wrong_raw_identity = completed.clone();
    wrong_raw_identity["receipt"]["repositoryId"] =
        Digest::sha256_bytes(b"wrong repository").to_string().into();
    seal_finish_checkpoint(&mut wrong_raw_identity);
    assert!(!super::super::finish_attempt_matches(
        &wrong_raw_identity,
        &finish_checkpoint_filename_digest(&wrong_raw_identity),
        id,
        &bindings
    ));
    let mut wrong_plan = fixture_finish_checkpoint(id, &bindings, "run_prepared");
    wrong_plan["commands"][0]["plannedNode"]["identityBinding"]["commandDigest"] =
        Digest::sha256_bytes(b"wrong plan").to_string().into();
    seal_finish_checkpoint(&mut wrong_plan);
    assert!(!super::super::finish_attempt_matches(
        &wrong_plan,
        &finish_checkpoint_filename_digest(&wrong_plan),
        id,
        &bindings
    ));
    for state in [
        "run_prepared",
        "run_completed",
        "execution_prepared",
        "execution_outcome_unavailable",
    ] {
        let mut forged = fixture_finish_checkpoint(id, &bindings, state);
        forged["receipt"] = completed["receipt"].clone();
        forged["executionRecords"] = completed["executionRecords"].clone();
        forged["processesSpawned"] = 1.into();
        seal_finish_checkpoint(&mut forged);
        assert!(
            !super::super::finish_attempt_matches(
                &forged,
                &finish_checkpoint_filename_digest(&forged),
                id,
                &bindings
            ),
            "reject fabricated records on {state}"
        );
    }
    let interrupted = fixture_finish_checkpoint(id, &bindings, "interrupted");
    for (key, bad) in [
        ("completedNodes", serde_json::json!([])),
        ("unstartedNodes", serde_json::json!(["fixture-command"])),
        (
            "unavailableNodes",
            serde_json::json!([{"nodeId":"undeclared", "executionState":"unknown", "diagnostic":"unavailable"}]),
        ),
        (
            "diagnostic",
            serde_json::json!({"phase":"", "message":"unavailable"}),
        ),
    ] {
        let mut forged = interrupted.clone();
        forged[key] = bad;
        seal_finish_checkpoint(&mut forged);
        assert!(
            !super::super::finish_attempt_matches(
                &forged,
                &finish_checkpoint_filename_digest(&forged),
                id,
                &bindings
            ),
            "reject interrupted mutation {key}"
        );
    }
}

#[test]
fn post_merge_sync_finish_history_accepts_only_append_only_attempt_commits() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let work_item_id = "WI-9999-post-merge-sync-fixture";
    let (source_head, bindings) = fixture_finish_bindings(root, work_item_id);
    append_attempt(root, work_item_id, &bindings);
    commit(root, "append failed verification attempt");
    std::fs::write(root.join("finish-evidence.txt"), "finish\n").unwrap();
    write_finish_verification(root, work_item_id, &bindings);
    let finish = commit(root, "finish");
    super::super::validate_finish_attempt_history(
        root,
        work_item_id,
        &source_head,
        &finish,
        &finish,
    )
    .expect("a Runtime execution_failed attempt may be appended before a successful finish");
}

#[test]
fn post_merge_sync_finish_history_rejects_even_reverted_intermediate_product_changes() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let work_item_id = "WI-9998-post-merge-sync-fixture";
    let (source_head, bindings) = fixture_finish_bindings(root, work_item_id);
    append_attempt(root, work_item_id, &bindings);
    commit(root, "append failed verification attempt");
    std::fs::write(root.join("product.txt"), "temporary product change\n").unwrap();
    commit(root, "unexpected product change");
    git(root, &["rm", "-q", "product.txt"]);
    commit(root, "revert product change");
    std::fs::write(root.join("finish-evidence.txt"), "finish\n").unwrap();
    write_finish_verification(root, work_item_id, &bindings);
    let finish = commit(root, "finish");
    assert!(
        super::super::validate_finish_attempt_history(
            root,
            work_item_id,
            &source_head,
            &finish,
            &finish
        )
        .is_err(),
        "reverting an intermediate product change must not erase it from the reviewed history"
    );
}

#[test]
fn post_merge_sync_finish_attempts_bind_contract_snapshot_runtime_and_receipt() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let id = "WI-9991-post-merge-sync-fixture";
    let (_, bindings) = fixture_finish_bindings(root, id);
    let valid = fixture_attempt_value(id, &bindings, "execution_failed", false);
    assert!(super::super::finish_attempt_matches(
        &valid,
        &attempt_filename_digest(&valid),
        id,
        &bindings,
    ));
    let precondition = fixture_attempt_value(id, &bindings, "precondition_rejected", false);
    assert!(super::super::finish_attempt_matches(
        &precondition,
        &attempt_filename_digest(&precondition),
        id,
        &bindings,
    ));

    let mut spawn_failure = valid.clone();
    spawn_failure["executionRecords"][0]["spawned"] = false.into();
    spawn_failure["executionRecords"][0]["exitCode"] = serde_json::Value::Null;
    spawn_failure["receipt"]["executionRecords"] = spawn_failure["executionRecords"].clone();
    spawn_failure["processesSpawned"] = 0.into();
    spawn_failure["receipt"]["processesSpawned"] = 0.into();
    spawn_failure["receipt"]["processSpawnFailures"] = 1.into();
    spawn_failure["receipt"]["maxConcurrentProcesses"] = 1.into();
    seal_attempt(&mut spawn_failure);
    assert!(
        super::super::finish_attempt_matches(
            &spawn_failure,
            &attempt_filename_digest(&spawn_failure),
            id,
            &bindings,
        ),
        "a typed failed spawn must be retained as an unspawned execution record"
    );

    let mut wrong_contract = valid.clone();
    wrong_contract["contractDigest"] =
        serde_json::json!(Digest::sha256_bytes(b"other contract").to_string());
    seal_attempt(&mut wrong_contract);
    assert!(!super::super::finish_attempt_matches(
        &wrong_contract,
        &attempt_filename_digest(&wrong_contract),
        id,
        &bindings,
    ));

    let mut wrong_snapshot = valid.clone();
    wrong_snapshot["repositorySnapshotDigest"] =
        serde_json::json!(Digest::sha256_bytes(b"other snapshot").to_string());
    seal_attempt(&mut wrong_snapshot);
    assert!(!super::super::finish_attempt_matches(
        &wrong_snapshot,
        &attempt_filename_digest(&wrong_snapshot),
        id,
        &bindings,
    ));

    let mut wrong_runtime = valid.clone();
    wrong_runtime["runtimeDigest"] =
        serde_json::json!(Digest::sha256_bytes(b"other runtime").to_string());
    seal_attempt(&mut wrong_runtime);
    assert!(!super::super::finish_attempt_matches(
        &wrong_runtime,
        &attempt_filename_digest(&wrong_runtime),
        id,
        &bindings,
    ));

    let mut spawned_without_command = valid.clone();
    spawned_without_command["commands"] = serde_json::json!([]);
    seal_attempt(&mut spawned_without_command);
    assert!(
        !super::super::finish_attempt_matches(
            &spawned_without_command,
            &attempt_filename_digest(&spawned_without_command),
            id,
            &bindings,
        ),
        "a spawned execution record must resolve to a declared command"
    );

    let mut missing_command_id = valid.clone();
    missing_command_id["commands"][0]
        .as_object_mut()
        .unwrap()
        .remove("nodeId");
    seal_attempt(&mut missing_command_id);
    assert!(!super::super::finish_attempt_matches(
        &missing_command_id,
        &attempt_filename_digest(&missing_command_id),
        id,
        &bindings,
    ));

    let mut missing_command_digest = valid.clone();
    missing_command_digest["commands"][0]
        .as_object_mut()
        .unwrap()
        .remove("commandDigest");
    seal_attempt(&mut missing_command_digest);
    assert!(!super::super::finish_attempt_matches(
        &missing_command_digest,
        &attempt_filename_digest(&missing_command_digest),
        id,
        &bindings,
    ));

    let mut mismatched_command_digest = valid.clone();
    mismatched_command_digest["commands"][0]["commandDigest"] =
        Digest::sha256_bytes(b"another command").to_string().into();
    seal_attempt(&mut mismatched_command_digest);
    assert!(
        !super::super::finish_attempt_matches(
            &mismatched_command_digest,
            &attempt_filename_digest(&mismatched_command_digest),
            id,
            &bindings,
        ),
        "execution records must bind the exact declared command digest"
    );

    let mut wrong_spawned_count = valid.clone();
    wrong_spawned_count["processesSpawned"] = 0.into();
    wrong_spawned_count["receipt"]["processesSpawned"] = 0.into();
    seal_attempt(&mut wrong_spawned_count);
    assert!(!super::super::finish_attempt_matches(
        &wrong_spawned_count,
        &attempt_filename_digest(&wrong_spawned_count),
        id,
        &bindings,
    ));

    let mut mismatched_result = valid.clone();
    mismatched_result["receipt"]["results"][0]["passed"] = true.into();
    seal_attempt(&mut mismatched_result);
    assert!(!super::super::finish_attempt_matches(
        &mismatched_result,
        &attempt_filename_digest(&mismatched_result),
        id,
        &bindings,
    ));

    let mut duplicate_command_id = valid.clone();
    let duplicate = duplicate_command_id["commands"][0].clone();
    duplicate_command_id["commands"]
        .as_array_mut()
        .unwrap()
        .push(duplicate);
    seal_attempt(&mut duplicate_command_id);
    assert!(
        !super::super::finish_attempt_matches(
            &duplicate_command_id,
            &attempt_filename_digest(&duplicate_command_id),
            id,
            &bindings,
        ),
        "the command index must reject duplicate node IDs"
    );

    let mut duplicate_execution_id = valid.clone();
    let duplicate = duplicate_execution_id["executionRecords"][0].clone();
    duplicate_execution_id["executionRecords"]
        .as_array_mut()
        .unwrap()
        .push(duplicate.clone());
    duplicate_execution_id["receipt"]["executionRecords"] =
        duplicate_execution_id["executionRecords"].clone();
    duplicate_execution_id["receipt"]["processesSpawned"] = 2.into();
    duplicate_execution_id["processesSpawned"] = 2.into();
    duplicate_execution_id["receipt"]["processSpawnFailures"] = 0.into();
    duplicate_execution_id["receipt"]["nodesExecuted"] = 2.into();
    duplicate_execution_id["receipt"]["maxConcurrentProcesses"] = 2.into();
    seal_attempt(&mut duplicate_execution_id);
    assert!(
        !super::super::finish_attempt_matches(
            &duplicate_execution_id,
            &attempt_filename_digest(&duplicate_execution_id),
            id,
            &bindings,
        ),
        "the execution history must reject duplicate node IDs"
    );

    let mut wrong_receipt = valid.clone();
    wrong_receipt["receipt"]["runtimeDigest"] =
        serde_json::json!(Digest::sha256_bytes(b"foreign receipt runtime").to_string());
    seal_attempt(&mut wrong_receipt);
    assert!(!super::super::finish_attempt_matches(
        &wrong_receipt,
        &attempt_filename_digest(&wrong_receipt),
        id,
        &bindings,
    ));

    let mut invalid_state = valid;
    invalid_state["state"] = serde_json::json!("execution_completed");
    seal_attempt(&mut invalid_state);
    assert!(!super::super::finish_attempt_matches(
        &invalid_state,
        &attempt_filename_digest(&invalid_state),
        id,
        &bindings,
    ));
}

#[test]
fn post_merge_sync_finish_attempt_rejects_passed_non_reused_result_without_execution_record() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let id = "WI-9981-post-merge-sync-fixture";
    let (_, bindings) = fixture_finish_bindings(root, id);
    let mut attempt = fixture_attempt_value(id, &bindings, "execution_completed", true);
    attempt["executionRecords"] = serde_json::json!([]);
    attempt["receipt"]["executionRecords"] = serde_json::json!([]);
    attempt["receipt"]["nodesExecuted"] = 0.into();
    attempt["receipt"]["processesSpawned"] = 0.into();
    attempt["receipt"]["maxConcurrentProcesses"] = 0.into();
    attempt["processesSpawned"] = 0.into();
    seal_attempt(&mut attempt);

    assert!(
        !super::super::finish_attempt_matches(
            &attempt,
            &attempt_filename_digest(&attempt),
            id,
            &bindings,
        ),
        "every passed non-reused result must have one matching execution record"
    );
}

#[test]
fn post_merge_sync_finish_attempt_rejects_passed_record_with_nonzero_exit_code() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let id = "WI-9982-post-merge-sync-fixture";
    let (_, bindings) = fixture_finish_bindings(root, id);
    let mut attempt = fixture_attempt_value(id, &bindings, "execution_failed", false);
    attempt["state"] = "execution_completed".into();
    attempt["passed"] = true.into();
    attempt["receipt"]["passed"] = true.into();
    attempt["receipt"]["results"][0]["passed"] = true.into();
    attempt["executionRecords"][0]["passed"] = true.into();
    attempt["receipt"]["executionRecords"][0]["passed"] = true.into();
    seal_attempt(&mut attempt);

    assert!(
        !super::super::finish_attempt_matches(
            &attempt,
            &attempt_filename_digest(&attempt),
            id,
            &bindings,
        ),
        "a passed record must be spawned, successful, and not timed out"
    );
}

#[test]
fn post_merge_sync_finish_attempt_preserves_spawned_observer_failure_without_exit_code() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let id = "WI-9983-post-merge-sync-fixture";
    let (_, bindings) = fixture_finish_bindings(root, id);
    let mut attempt = fixture_attempt_value(id, &bindings, "execution_failed", false);
    attempt["executionRecords"][0]["exitCode"] = serde_json::Value::Null;
    attempt["receipt"]["executionRecords"][0]["exitCode"] = serde_json::Value::Null;
    seal_attempt(&mut attempt);

    assert!(
        super::super::finish_attempt_matches(
            &attempt,
            &attempt_filename_digest(&attempt),
            id,
            &bindings,
        ),
        "a process observer failure can be spawned but have no exit code"
    );
}

#[test]
fn post_merge_sync_finish_attempt_preserves_success_with_truncated_output() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let id = "WI-9984-post-merge-sync-fixture";
    let (_, bindings) = fixture_finish_bindings(root, id);
    let mut attempt = fixture_attempt_value(id, &bindings, "execution_completed", true);
    attempt["executionRecords"][0]["stdoutTruncated"] = true.into();
    attempt["receipt"]["executionRecords"][0]["stdoutTruncated"] = true.into();
    attempt["receipt"]["results"][0]["outputTruncated"] = true.into();
    seal_attempt(&mut attempt);

    assert!(
        super::super::finish_attempt_matches(
            &attempt,
            &attempt_filename_digest(&attempt),
            id,
            &bindings,
        ),
        "successful execution remains valid when captured output is truncated"
    );
}

#[test]
fn post_merge_sync_historical_json_is_read_from_the_committed_revision() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let path = ".ai/evidence/WI-9996-post-merge-sync-fixture.verification.json";
    let absolute = root.join(path);
    std::fs::create_dir_all(absolute.parent().unwrap()).unwrap();
    std::fs::write(&absolute, br#"{"passed":false}"#).unwrap();
    let revision = commit(root, "commit immutable verification evidence");
    std::fs::write(&absolute, br#"{"passed":true}"#).unwrap();

    let historical =
        super::super::git_json(root, &revision, path).expect("read committed JSON blob");
    assert_eq!(historical["passed"], serde_json::json!(false));
    let checkout = super::super::materialize_git_revision(root, &revision)
        .expect("materialize an isolated historical checkout");
    let materialized = std::fs::read_to_string(checkout.repository.join(path)).unwrap();
    assert!(materialized.contains("false"));
    assert!(!materialized.contains("true"));
}

#[test]
fn post_merge_sync_current_archive_must_match_the_selected_archive_commit() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let id = "WI-9992-post-merge-sync-fixture";
    let archive = root.join(format!(".ai/work-items/archive/{id}"));
    std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
    for (suffix, contents) in [
        (
            "contract.json",
            b"{\"workItemId\":\"fixture\"}\n".as_slice(),
        ),
        ("summary.json", b"summary\n".as_slice()),
        ("outcome.json", b"outcome\n".as_slice()),
        ("task-report.json", b"report\n".as_slice()),
        ("task-report.md", b"report markdown\n".as_slice()),
        ("events.jsonl", b"event\n".as_slice()),
        ("archive.json", b"manifest\n".as_slice()),
    ] {
        std::fs::write(format!("{}.{}", archive.display(), suffix), contents).unwrap();
    }
    let archive_revision = commit(root, "select archive identity");
    super::super::validate_current_archive_matches_revision(root, id, &archive_revision)
        .expect("live archive records match their immutable archive commit");

    std::fs::write(
        format!("{}.summary.json", archive.display()),
        b"self-consistent replacement summary\n",
    )
    .unwrap();
    assert!(
        super::super::validate_current_archive_matches_revision(root, id, &archive_revision)
            .is_err(),
        "a self-consistent replacement archive set cannot replace the selected commit blobs"
    );
}

#[test]
fn post_merge_sync_archive_stage_requires_exact_normalized_finish_bytes() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let id = "WI-9994-post-merge-sync-fixture";
    let active = root.join(format!(".ai/work-items/active/{id}"));
    std::fs::create_dir_all(active.parent().unwrap()).unwrap();
    let repository_id = format!("sha256:{}", "a".repeat(64));
    std::fs::write(
        root.join(".ai/agent-interface.json"),
        serde_json::to_vec(&serde_json::json!({"repositoryId": repository_id})).unwrap(),
    )
    .unwrap();
    std::fs::write(
        format!("{}.contract.json", active.display()),
        serde_json::to_vec(&serde_json::json!({
            "repositoryId": repository_id, "workItemId": id, "state": "implementation_active"
        }))
        .unwrap(),
    )
    .unwrap();
    std::fs::write(
        format!("{}.summary.json", active.display()),
        b"{\"state\":\"checkpointed\",\"lifecycleFacts\":{}}\n",
    )
    .unwrap();
    commit(root, "legacy checkpoint without a projection policy");
    for (suffix, bytes) in [
        ("outcome.json", b"{}\n".as_slice()),
        (
            "summary.json",
            b"{\"state\":\"finish_ready\",\"lifecycleFacts\":{}}\n".as_slice(),
        ),
        ("task-report.json", b"{}\n".as_slice()),
        ("task-report.md", b"report\n".as_slice()),
        ("events.jsonl", b"event\n".as_slice()),
    ] {
        std::fs::write(format!("{}.{}", active.display(), suffix), bytes).unwrap();
    }
    let finish = commit(root, "finish stage");

    let archive = root.join(format!(".ai/work-items/archive/{id}"));
    std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
    for suffix in [
        "contract.json",
        "summary.json",
        "task-report.json",
        "task-report.md",
        "events.jsonl",
    ] {
        let bytes = std::fs::read(format!("{}.{}", active.display(), suffix)).unwrap();
        std::fs::write(
            format!("{}.{}", archive.display(), suffix),
            super::super::super::normalized_archive_artifact_bytes(suffix, &bytes, id).unwrap(),
        )
        .unwrap();
    }
    let report = std::fs::read(format!("{}.task-report.json", archive.display())).unwrap();
    let markdown = std::fs::read(format!("{}.task-report.md", archive.display())).unwrap();
    let mut outcome = serde_json::json!({});
    outcome["taskReportDigest"] = serde_json::json!(Digest::sha256_bytes(&report).to_string());
    outcome["taskReportMarkdownDigest"] =
        serde_json::json!(Digest::sha256_bytes(&markdown).to_string());
    std::fs::write(
        format!("{}.outcome.json", archive.display()),
        serde_json::to_vec_pretty(&outcome).unwrap(),
    )
    .unwrap();
    let write_manifest = || {
        let mut files = serde_json::Map::new();
        for (field, suffix) in [
            ("contract", "contract.json"),
            ("summary", "summary.json"),
            ("events", "events.jsonl"),
            ("outcome", "outcome.json"),
            ("taskReport", "task-report.json"),
            ("taskReportMarkdown", "task-report.md"),
        ] {
            let path = format!(".ai/work-items/archive/{id}.{suffix}");
            let bytes = std::fs::read(root.join(&path)).unwrap();
            files.insert(format!("{field}Path"), path.into());
            files.insert(
                format!("{field}Digest"),
                Digest::sha256_bytes(&bytes).to_string().into(),
            );
        }
        let manifest = serde_json::json!({"workItemId": id, "state": "archived", "files": files});
        std::fs::write(
            format!("{}.archive.json", archive.display()),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
    };
    for suffix in [
        "contract.json",
        "summary.json",
        "events.jsonl",
        "outcome.json",
        "task-report.json",
        "task-report.md",
    ] {
        std::fs::remove_file(format!("{}.{suffix}", active.display())).unwrap();
    }
    write_manifest();
    let archive_revision = commit(root, "archive stage");
    super::super::validate_archive_stage_bytes(root, id, &finish, &archive_revision)
        .expect("archive stage may copy the exact normal form of finish-stage artifacts");
    super::super::validate_local_archive_transition(root, id, &finish, &archive_revision)
        .expect("accept the exact two-commit archive transition");

    std::fs::write(
        format!("{}.summary.json", archive.display()),
        b"substituted summary\n",
    )
    .unwrap();
    write_manifest();
    let substituted_archive = commit(root, "tamper with archived summary and update its digest");
    let error =
        super::super::validate_local_archive_transition(root, id, &finish, &substituted_archive)
            .expect_err("a new digest does not authorize changing archived history");
    assert!(
        error
            .to_string()
            .contains("archive-stage summary.json bytes"),
        "{error}"
    );
    assert!(
        super::super::validate_archive_stage_bytes(root, id, &finish, &substituted_archive)
            .is_err(),
        "an archive manifest cannot authorize a substituted archived summary blob"
    );
}

#[test]
fn post_merge_sync_archive_stage_preserves_cutoff_bound_embedded_report_bytes() {
    let id = "WI-9997-post-merge-sync-fixture";
    let (fixture, finish, archive_revision) = cutoff_report_archive_stage_fixture(id, true, false);
    let root = fixture.path();
    super::super::validate_archive_stage_bytes(root, id, &finish, &archive_revision)
        .expect("the archived embedded report must preserve the exact frozen finish bytes");
}

#[test]
fn post_merge_sync_legacy_archive_stage_normalizes_embedded_report_references() {
    let id = "WI-9996-post-merge-sync-fixture";
    let (fixture, finish, archive_revision) = cutoff_report_archive_stage_fixture(id, false, false);
    super::super::validate_archive_stage_bytes(fixture.path(), id, &finish, &archive_revision)
        .expect("fixed legacy projection keeps the historical normalized archive references");
}

#[test]
fn post_merge_sync_archive_stage_rejects_policy_removal_before_finish() {
    let id = "WI-9995-post-merge-sync-fixture";
    let (fixture, finish, archive_revision) = cutoff_report_archive_stage_fixture(id, true, true);
    let error =
        super::super::validate_archive_stage_bytes(fixture.path(), id, &finish, &archive_revision)
            .expect_err("a policy-bound predecessor cannot be reclassified as legacy");
    assert!(
        format!("{error:?}").contains("removed"),
        "expected a policy removal diagnostic, got {error:?}"
    );
}

#[test]
fn post_merge_sync_document_projection_preserves_pending_state() {
    let id = "WI-9995-post-merge-sync-fixture";
    let old_digest = Digest::sha256_bytes(b"old contract");
    let archive_digest = Digest::sha256_bytes(b"archived contract");
    let before = format!(
        "---\ntitle: Fixture\nworkItemId: {id}\nstatus: in_progress\nlastVerifiedBy: {id}\ncontractDigest: {old_digest}\n---\n\nThis page projects the active [{id} Contract](../../.ai/work-items/active/{id}.contract.json), bound to `{old_digest}`. Runtime records remain authoritative.\n"
    );
    let after = format!(
        "---\ntitle: Fixture\nworkItemId: {id}\nstatus: in_progress\nlastVerifiedBy: {id}\ncontractDigest: {archive_digest}\n---\n\nThis page projects the archived [{id} Contract](../../.ai/work-items/archive/{id}.contract.json), bound to `{archive_digest}`. Runtime records remain authoritative.\n"
    );
    super::super::validate_work_item_document_projection(
        Path::new("/synthetic/repository"),
        id,
        "",
        &archive_digest,
        &before,
        &after,
    )
    .expect("the archived Contract link and digest may change while the page stays pending");

    let premature_terminal = after.replace("status: in_progress", "status: implemented");
    assert!(
        super::super::validate_work_item_document_projection(
            Path::new("/synthetic/repository"),
            id,
            "",
            &archive_digest,
            &before,
            &premature_terminal,
        )
        .is_err(),
        "documentation projection must reject premature terminal status"
    );

    let changed_body = after.replace("Runtime records remain authoritative.", "unrelated edit");
    assert!(
        super::super::validate_work_item_document_projection(
            Path::new("/synthetic/repository"),
            id,
            "",
            &archive_digest,
            &before,
            &changed_body,
        )
        .is_err()
    );
}

#[test]
fn post_merge_sync_docs_projection_accepts_pending_archive_and_rejects_other_row_changes() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let id = "WI-9993-post-merge-sync-fixture";
    let archive = root.join(format!(".ai/work-items/archive/{id}.contract.json"));
    std::fs::create_dir_all(archive.parent().unwrap()).unwrap();
    let contract = serde_json::json!({"workItemId": id, "scope": ["source.txt"]});
    std::fs::write(&archive, serde_json::to_vec_pretty(&contract).unwrap()).unwrap();
    let archive_digest = super::super::super::canonical_contract_digest(&contract).unwrap();
    let old_digest = Digest::sha256_bytes(b"active contract digest");
    for (suffix, status, active_label) in [
        (
            "",
            "In progress → Implemented after verified close",
            "active",
        ),
        (".zh-CN", "进行中 → 验证关闭后已实现", "当前"),
        (".ja", "進行中 → 検証済みクローズ後に実装済み", "active な"),
    ] {
        let parity = root.join(format!("docs/reference/reference-parity{suffix}.md"));
        std::fs::create_dir_all(parity.parent().unwrap()).unwrap();
        let before_evidence = format!(
            "[Work Item](../work-items/{id}{suffix}.md); {active_label} Contract `.ai/work-items/active/{id}.contract.json` (`{old_digest}`); planned archive `.ai/work-items/archive/{id}.contract.json`; planned verification `.ai/evidence/{id}.verification.json`; planned finalization `.ai/decisions/{id}.finalize.json`; planned close `.ai/decisions/{id}.close.json`."
        );
        std::fs::write(
            parity,
            format!("| Work Item | Status | Evidence |\n| --- | --- | --- |\n| WI-9993 | {status} | {before_evidence} |\n| WI-8888 | Unrelated | unchanged |\n"),
        )
        .unwrap();
        let document = root.join(format!("docs/work-items/{id}{suffix}.md"));
        std::fs::create_dir_all(document.parent().unwrap()).unwrap();
        let (before_label, before_digest_text) = match suffix {
            ".zh-CN" => ("当前", "，绑定摘要"),
            ".ja" => ("active な", " に結び付いています。"),
            _ => ("active", ", bound to"),
        };
        let body = match suffix {
            ".zh-CN" => format!(
                "本页投影{before_label} [{id} Contract](../../.ai/work-items/active/{id}.contract.json){before_digest_text} `{old_digest}`。Runtime records remain authoritative.\n"
            ),
            ".ja" => format!(
                "このページは {before_label} [{id} Contract](../../.ai/work-items/active/{id}.contract.json) の投影であり、`{old_digest}`{before_digest_text}Runtime records remain authoritative.\n"
            ),
            _ => format!(
                "This page projects the {before_label} [{id} Contract](../../.ai/work-items/active/{id}.contract.json){before_digest_text} `{old_digest}`. Runtime records remain authoritative.\n"
            ),
        };
        std::fs::write(
            document,
            format!("---\ntitle: Fixture\nworkItemId: {id}\nstatus: in_progress\nlastVerifiedBy: {id}\ncontractDigest: {old_digest}\n---\n\n{body}"),
        )
        .unwrap();
    }
    let archive_revision = commit(root, "archive projection source");
    for (suffix, status) in [
        ("", "In progress → Implemented after verified close"),
        (".zh-CN", "进行中 → 验证关闭后已实现"),
        (".ja", "進行中 → 検証済みクローズ後に実装済み"),
    ] {
        let parity = root.join(format!("docs/reference/reference-parity{suffix}.md"));
        let mut current = std::fs::read_to_string(&parity).unwrap();
        let work_item = format!("[Work Item](../work-items/{id}{suffix}.md)");
        let new_evidence = match suffix {
            ".zh-CN" => format!(
                "{work_item}; archived Contract `.ai/work-items/archive/{id}.contract.json` (canonical Contract digest `{archive_digest}`); 验证 `.ai/evidence/{id}.verification.json` 已通过；归档 `.ai/work-items/archive/{id}.archive.json` 已记录；provider 最终化 `.ai/decisions/{id}.finalize.json` 和真人 close `.ai/decisions/{id}.close.json` 仍待完成."
            ),
            ".ja" => format!(
                "{work_item}; archived Contract `.ai/work-items/archive/{id}.contract.json` (canonical Contract digest `{archive_digest}`); verification `.ai/evidence/{id}.verification.json` は検証済み; archive `.ai/work-items/archive/{id}.archive.json` は記録済み; provider finalization `.ai/decisions/{id}.finalize.json` と human close `.ai/decisions/{id}.close.json` は未完了."
            ),
            _ => format!(
                "{work_item}; archived Contract `.ai/work-items/archive/{id}.contract.json` (canonical Contract digest `{archive_digest}`); verification `.ai/evidence/{id}.verification.json` is verified; archive `.ai/work-items/archive/{id}.archive.json` is recorded; provider finalization `.ai/decisions/{id}.finalize.json` and human close `.ai/decisions/{id}.close.json` remain pending."
            ),
        };
        let old_row = current
            .lines()
            .find(|line| line.starts_with("| WI-9993 |"))
            .expect("target fixture row exists");
        let new_row = format!("| WI-9993 | {status} | {new_evidence} |");
        current = current.replace(old_row, &new_row);
        std::fs::write(&parity, current).unwrap();
        let document = root.join(format!("docs/work-items/{id}{suffix}.md"));
        let mut current = std::fs::read_to_string(&document).unwrap();
        let target = format!("../../.ai/work-items/active/{id}.contract.json");
        let archive_target = format!("../../.ai/work-items/archive/{id}.contract.json");
        current = current.replace(&target, &archive_target);
        let (old_label, new_label) = match suffix {
            ".zh-CN" => ("当前 [", "已归档的 ["),
            ".ja" => (" active な [", "アーカイブ済みの ["),
            _ => ("active [", "archived ["),
        };
        current = current.replace(old_label, new_label);
        current = current.replace(&old_digest.to_string(), &archive_digest.to_string());
        std::fs::write(document, current).unwrap();
        let row = format!("| WI-9993 | {status} | ");
        assert!(std::fs::read_to_string(parity).unwrap().contains(&row));
    }
    let docs_revision = commit(root, "sync pending archive documentation");
    super::super::validate_documentation_projection(root, id, &archive_revision, &docs_revision)
        .expect("the real archive-pending-close projection must pass in all languages");

    let parity = root.join("docs/reference/reference-parity.md");
    let current = std::fs::read_to_string(&parity).unwrap().replace(
        "WI-8888 | Unrelated | unchanged",
        "WI-8888 | Unrelated | changed",
    );
    std::fs::write(parity, current).unwrap();
    let tampered_docs = commit(root, "change unrelated parity row");
    assert!(
        super::super::validate_documentation_projection(
            root,
            id,
            &archive_revision,
            &tampered_docs
        )
        .is_err(),
        "documentation projection must reject unrelated Work Item row changes"
    );
}

#[test]
fn schema_v2_first_root_must_be_retained() {
    let fixture = tempfile::tempdir().expect("fixture directory");
    let root = fixture.path();
    let common = root.join(".git");
    let worktree = root.join("target-worktree");
    let worktree_git_dir = root.join(".git/worktrees/target-worktree");
    let deleted = deleted_receipt(
        "codex/test-post-merge-sync",
        &worktree,
        &worktree_git_dir,
        &common,
    );
    let deleted_digest =
        cockpit_protocol::digest_json(&serde_json::to_value(&deleted).unwrap()).unwrap();
    assert!(
        super::super::resolve_resource_finalization_head_from_observed(
            root,
            &deleted.work_item_id,
            deleted.clone(),
            PathBuf::from(".ai/decisions/root.json"),
            deleted_digest,
            Vec::new(),
        )
        .is_err(),
        "a schema-v2 Deleted receipt cannot masquerade as the canonical root"
    );

    let mut retained = deleted;
    retained.result.disposition = ResourceFinalizationDisposition::Retained;
    retained.after.branch = ResourceFinalizationBranchState::Present;
    retained.after.worktree = ResourceFinalizationWorktreeState::Clean;
    retained
        .post_merge_sync
        .as_mut()
        .unwrap()
        .remote_branch_state = PostMergeSyncRemoteBranchState::Present;
    let digest = cockpit_protocol::digest_json(&serde_json::to_value(&retained).unwrap()).unwrap();
    let retained_work_item_id = retained.work_item_id.clone();
    super::super::resolve_resource_finalization_head_from_observed(
        root,
        &retained_work_item_id,
        retained,
        PathBuf::from(".ai/decisions/root.json"),
        digest,
        Vec::new(),
    )
    .expect("a schema-v2 Retained receipt is a valid first root");
}

#[test]
fn post_merge_sync_requires_imported_provider_assurance_without_upgrading_evidence() {
    let fixture = tempfile::tempdir().expect("fixture directory");
    let root = fixture.path();
    let output = Command::new("git")
        .args(["init", "-q"])
        .current_dir(root)
        .status()
        .expect("git init starts");
    assert!(output.success());
    git(root, &["config", "user.name", "AI Cockpit Tests"]);
    git(root, &["config", "user.email", "tests@example.invalid"]);
    std::fs::write(root.join("tracked.txt"), "fixture\n").unwrap();
    git(root, &["add", "tracked.txt"]);
    git(root, &["commit", "-q", "-m", "fixture baseline"]);
    super::super::super::attach(root).expect("attach fixture repository");
    super::super::super::start_work_item(
        root,
        "WI-9997-post-merge-sync-fixture",
        "bind post-merge evidence",
        "test the delegated evidence trust boundary",
        &[".ai/**".into()],
    )
    .expect("start Work Item for evidence binding");
    let runtime = RuntimeContext {
        runtime_version: "test-runtime".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"test-runtime"),
    };
    let collect_time = (chrono::Utc::now() - chrono::Duration::seconds(10))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let common_dir = super::super::git_common_dir(root).unwrap();
    let mut receipt = deleted_receipt(
        "codex/test-post-merge-sync",
        &fixture.path().join("target-worktree"),
        &fixture.path().join(".git/worktrees/target-worktree"),
        &common_dir,
    );
    receipt.timestamp = (chrono::Utc::now() + chrono::Duration::minutes(2))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let post_merge_sync = receipt.post_merge_sync.as_ref().unwrap().clone();
    let remote_reference = post_merge_sync.remote_branch_ref.clone();
    let mut retained_root = receipt.clone();
    retained_root.result.disposition = ResourceFinalizationDisposition::Retained;
    retained_root.after.branch = ResourceFinalizationBranchState::Present;
    retained_root.after.worktree = ResourceFinalizationWorktreeState::Clean;
    retained_root.timestamp = (chrono::Utc::now() - chrono::Duration::seconds(60))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    retained_root
        .post_merge_sync
        .as_mut()
        .unwrap()
        .remote_branch_state = PostMergeSyncRemoteBranchState::Present;
    let retained_root_path =
        super::super::resource_finalization_decision_path(root, "WI-9997-post-merge-sync-fixture");
    std::fs::create_dir_all(retained_root_path.parent().unwrap()).unwrap();
    std::fs::write(
        &retained_root_path,
        serde_json::to_vec_pretty(&retained_root).unwrap(),
    )
    .unwrap();
    let imports = [
        (
            "source",
            post_merge_sync.source_pull_request.url.clone(),
            github_pull_request_origin(&post_merge_sync.source_pull_request),
            github_pull_request_body(&post_merge_sync.source_pull_request, "source"),
            AssuranceLevel::ProviderVerified,
        ),
        (
            "sync",
            post_merge_sync.sync_pull_request.url.clone(),
            github_pull_request_origin(&post_merge_sync.sync_pull_request),
            github_pull_request_body(&post_merge_sync.sync_pull_request, &receipt.branch.name),
            AssuranceLevel::ProviderVerified,
        ),
        (
            "remote",
            remote_reference.clone(),
            github_ref_origin(&remote_reference),
            github_deleted_ref_body(
                "example/fixture",
                &remote_reference,
                "observation-1",
                "fixture-user",
                &collect_time,
            ),
            AssuranceLevel::ProviderVerified,
        ),
    ];
    let mut digests = Vec::new();
    for (name, subject, origin, raw, assurance) in imports {
        let evidence = DelegatedEvidence {
            provider: "github".into(),
            subject,
            origin,
            assurance,
            collected_at: collect_time.clone(),
            digest: Digest::sha256_bytes(&raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: format!(".ai/evidence/external/sync-fixture-{name}.json"),
        };
        super::super::super::import_delegated_evidence(
            root,
            "WI-9997-post-merge-sync-fixture",
            &evidence,
            &raw,
            &runtime,
        )
        .expect("import delegated evidence");
        digests.push(evidence.digest);
    }
    {
        let sync = receipt.post_merge_sync.as_mut().unwrap();
        sync.source_evidence_digest = digests[0].clone();
        sync.sync_evidence_digest = digests[1].clone();
        sync.remote_evidence_digest = digests[2].clone();
    }
    super::super::validate_post_merge_sync_delegated_evidence(
        root,
        &receipt,
        receipt.post_merge_sync.as_ref().unwrap(),
    )
    .expect("structured provider facts must match both PR identities and exact ref state");

    let import_remote = |name: &str, raw: Vec<u8>, collected_at: String| {
        let evidence = DelegatedEvidence {
            provider: "github".into(),
            subject: remote_reference.clone(),
            origin: github_ref_origin(&remote_reference),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at,
            digest: Digest::sha256_bytes(&raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: format!(".ai/evidence/external/sync-fixture-{name}.json"),
        };
        super::super::super::import_delegated_evidence(
            root,
            "WI-9997-post-merge-sync-fixture",
            &evidence,
            &raw,
            &runtime,
        )
        .expect("import remote observation fixture");
        evidence.digest
    };

    let mut permission_denied: serde_json::Value =
        serde_json::from_slice(&github_deleted_ref_body(
            "example/fixture",
            &remote_reference,
            "permission-404",
            "fixture-user",
            &collect_time,
        ))
        .unwrap();
    permission_denied["accessCheck"]["httpStatus"] = serde_json::json!(404);
    let permission_digest = import_remote(
        "permission-404",
        serde_json::to_vec(&permission_denied).unwrap(),
        collect_time.clone(),
    );
    let mut permission_receipt = receipt.clone();
    permission_receipt
        .post_merge_sync
        .as_mut()
        .unwrap()
        .remote_evidence_digest = permission_digest;
    assert!(
        super::super::validate_post_merge_sync_delegated_evidence(
            root,
            &permission_receipt,
            permission_receipt.post_merge_sync.as_ref().unwrap(),
        )
        .is_err(),
        "a permission-denied 404 cannot prove that an accessible exact ref is absent"
    );

    retained_root.timestamp = (chrono::Utc::now() - chrono::Duration::minutes(12))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    std::fs::write(
        &retained_root_path,
        serde_json::to_vec_pretty(&retained_root).unwrap(),
    )
    .unwrap();
    let stale_time = (chrono::Utc::now() - chrono::Duration::minutes(10))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let mut stale_replay: serde_json::Value = serde_json::from_slice(&github_deleted_ref_body(
        "example/fixture",
        &remote_reference,
        "observation-1",
        "fixture-user",
        &stale_time,
    ))
    .unwrap();
    stale_replay["accessCheck"]["refs"] = serde_json::json!([
        {"ref": format!("{remote_reference}/nested"), "object": {"sha": "child"}}
    ]);
    let stale_digest = import_remote(
        "stale-replay-rehashed",
        serde_json::to_vec(&stale_replay).unwrap(),
        stale_time,
    );
    let mut stale_receipt = receipt.clone();
    stale_receipt
        .post_merge_sync
        .as_mut()
        .unwrap()
        .remote_evidence_digest = stale_digest;
    assert!(
        super::super::validate_post_merge_sync_delegated_evidence(
            root,
            &stale_receipt,
            stale_receipt.post_merge_sync.as_ref().unwrap(),
        )
        .is_err(),
        "rehashing a replayed observation cannot refresh its timestamp"
    );

    let future_time = (chrono::Utc::now() + chrono::Duration::minutes(10))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let future_digest = import_remote(
        "future-observation",
        github_deleted_ref_body(
            "example/fixture",
            &remote_reference,
            "future-observation",
            "fixture-user",
            &future_time,
        ),
        future_time,
    );
    let mut future_receipt = receipt.clone();
    future_receipt
        .post_merge_sync
        .as_mut()
        .unwrap()
        .remote_evidence_digest = future_digest;
    assert!(
        super::super::validate_post_merge_sync_delegated_evidence(
            root,
            &future_receipt,
            future_receipt.post_merge_sync.as_ref().unwrap(),
        )
        .is_err(),
        "a future-dated provider observation cannot authorize deletion"
    );

    let arbitrary_pr = b"source PR metadata";
    let arbitrary_pr_evidence = DelegatedEvidence {
        provider: "github".into(),
        subject: post_merge_sync.source_pull_request.url.clone(),
        origin: github_pull_request_origin(&post_merge_sync.source_pull_request),
        assurance: AssuranceLevel::ProviderVerified,
        collected_at: collect_time.clone(),
        digest: Digest::sha256_bytes(arbitrary_pr),
        validity: EvidenceValidity::Valid,
        raw_evidence_ref: ".ai/evidence/external/sync-fixture-arbitrary-pr.json".into(),
    };
    super::super::super::import_delegated_evidence(
        root,
        "WI-9997-post-merge-sync-fixture",
        &arbitrary_pr_evidence,
        arbitrary_pr,
        &runtime,
    )
    .expect("arbitrary bytes remain digest-bound but must not become semantic proof");
    let mut arbitrary_pr_receipt = receipt.clone();
    arbitrary_pr_receipt
        .post_merge_sync
        .as_mut()
        .unwrap()
        .source_evidence_digest = arbitrary_pr_evidence.digest;
    assert!(
        super::super::validate_post_merge_sync_delegated_evidence(
            root,
            &arbitrary_pr_receipt,
            arbitrary_pr_receipt.post_merge_sync.as_ref().unwrap(),
        )
        .is_err(),
        "arbitrary provider-verified text must not assert a merged source PR"
    );

    let mut wrong_pr_value: serde_json::Value = serde_json::from_slice(&github_pull_request_body(
        &post_merge_sync.source_pull_request,
        "source",
    ))
    .unwrap();
    wrong_pr_value["head"]["sha"] = serde_json::json!("different-source-head");
    let wrong_pr_bytes = serde_json::to_vec(&wrong_pr_value).unwrap();
    let wrong_pr_evidence = DelegatedEvidence {
        provider: "github".into(),
        subject: post_merge_sync.source_pull_request.url.clone(),
        origin: github_pull_request_origin(&post_merge_sync.source_pull_request),
        assurance: AssuranceLevel::ProviderVerified,
        collected_at: collect_time.clone(),
        digest: Digest::sha256_bytes(&wrong_pr_bytes),
        validity: EvidenceValidity::Valid,
        raw_evidence_ref: ".ai/evidence/external/sync-fixture-wrong-source-head.json".into(),
    };
    super::super::super::import_delegated_evidence(
        root,
        "WI-9997-post-merge-sync-fixture",
        &wrong_pr_evidence,
        &wrong_pr_bytes,
        &runtime,
    )
    .expect("wrong-head GitHub response remains raw imported evidence");
    let mut wrong_pr_receipt = receipt.clone();
    wrong_pr_receipt
        .post_merge_sync
        .as_mut()
        .unwrap()
        .source_evidence_digest = wrong_pr_evidence.digest;
    assert!(
        super::super::validate_post_merge_sync_delegated_evidence(
            root,
            &wrong_pr_receipt,
            wrong_pr_receipt.post_merge_sync.as_ref().unwrap(),
        )
        .is_err(),
        "ProviderVerified metadata cannot override a mismatched PR head SHA in the raw body"
    );

    let arbitrary_remote = b"remote branch metadata";
    let arbitrary_remote_evidence = DelegatedEvidence {
        provider: "github".into(),
        subject: remote_reference.clone(),
        origin: github_ref_origin(&remote_reference),
        assurance: AssuranceLevel::ProviderVerified,
        collected_at: collect_time.clone(),
        digest: Digest::sha256_bytes(arbitrary_remote),
        validity: EvidenceValidity::Valid,
        raw_evidence_ref: ".ai/evidence/external/sync-fixture-arbitrary-remote.json".into(),
    };
    super::super::super::import_delegated_evidence(
        root,
        "WI-9997-post-merge-sync-fixture",
        &arbitrary_remote_evidence,
        arbitrary_remote,
        &runtime,
    )
    .expect("arbitrary ref bytes remain digest-bound");
    let mut arbitrary_remote_receipt = receipt.clone();
    arbitrary_remote_receipt
        .post_merge_sync
        .as_mut()
        .unwrap()
        .remote_evidence_digest = arbitrary_remote_evidence.digest;
    assert!(
        super::super::validate_post_merge_sync_delegated_evidence(
            root,
            &arbitrary_remote_receipt,
            arbitrary_remote_receipt.post_merge_sync.as_ref().unwrap(),
        )
        .is_err(),
        "arbitrary provider-verified text must not assert an absent remote ref"
    );

    let present_remote = github_present_ref_body(&remote_reference, "head-1");
    let present_remote_evidence = DelegatedEvidence {
        provider: "github".into(),
        subject: remote_reference.clone(),
        origin: github_ref_origin(&remote_reference),
        assurance: AssuranceLevel::ProviderVerified,
        collected_at: collect_time.clone(),
        digest: Digest::sha256_bytes(&present_remote),
        validity: EvidenceValidity::Valid,
        raw_evidence_ref: ".ai/evidence/external/sync-fixture-present-remote.json".into(),
    };
    super::super::super::import_delegated_evidence(
        root,
        "WI-9997-post-merge-sync-fixture",
        &present_remote_evidence,
        &present_remote,
        &runtime,
    )
    .expect("present ref observation imports as raw provider evidence");
    let mut deleted_from_present_receipt = receipt.clone();
    deleted_from_present_receipt
        .post_merge_sync
        .as_mut()
        .unwrap()
        .remote_evidence_digest = present_remote_evidence.digest.clone();
    assert!(
        super::super::validate_post_merge_sync_delegated_evidence(
            root,
            &deleted_from_present_receipt,
            deleted_from_present_receipt
                .post_merge_sync
                .as_ref()
                .unwrap(),
        )
        .is_err(),
        "a present ref with any SHA must not authorize Deleted"
    );
    let wrong_sha = github_present_ref_body(&remote_reference, "wrong-sha");
    let wrong_sha_evidence = DelegatedEvidence {
        provider: "github".into(),
        subject: remote_reference.clone(),
        origin: github_ref_origin(&remote_reference),
        assurance: AssuranceLevel::ProviderVerified,
        collected_at: collect_time.clone(),
        digest: Digest::sha256_bytes(&wrong_sha),
        validity: EvidenceValidity::Valid,
        raw_evidence_ref: ".ai/evidence/external/sync-fixture-wrong-sha.json".into(),
    };
    super::super::super::import_delegated_evidence(
        root,
        "WI-9997-post-merge-sync-fixture",
        &wrong_sha_evidence,
        &wrong_sha,
        &runtime,
    )
    .expect("wrong-SHA observation imports as raw provider evidence");
    let mut present_from_wrong_sha_receipt = receipt.clone();
    present_from_wrong_sha_receipt.result.disposition = ResourceFinalizationDisposition::Retained;
    present_from_wrong_sha_receipt
        .post_merge_sync
        .as_mut()
        .unwrap()
        .remote_branch_state = PostMergeSyncRemoteBranchState::Present;
    present_from_wrong_sha_receipt
        .post_merge_sync
        .as_mut()
        .unwrap()
        .remote_evidence_digest = wrong_sha_evidence.digest;
    assert!(
        super::super::validate_post_merge_sync_delegated_evidence(
            root,
            &present_from_wrong_sha_receipt,
            present_from_wrong_sha_receipt
                .post_merge_sync
                .as_ref()
                .unwrap(),
        )
        .is_err(),
        "Present must bind the exact expected branch head SHA"
    );

    let raw = b"self-declared source metadata";
    let evidence = DelegatedEvidence {
        provider: "github".into(),
        subject: "https://github.com/example/fixture/pull/9001".into(),
        origin: "https://api.github.com/pulls/9001".into(),
        assurance: AssuranceLevel::SelfDeclared,
        collected_at: collect_time,
        digest: Digest::sha256_bytes(raw),
        validity: EvidenceValidity::Valid,
        raw_evidence_ref: ".ai/evidence/external/sync-fixture-self-declared.json".into(),
    };
    let imported = super::super::super::import_delegated_evidence(
        root,
        "WI-9997-post-merge-sync-fixture",
        &evidence,
        raw,
        &runtime,
    )
    .expect("import SelfDeclared evidence without changing its assurance");
    assert_eq!(imported.evidence.assurance, AssuranceLevel::SelfDeclared);
    receipt
        .post_merge_sync
        .as_mut()
        .unwrap()
        .source_evidence_digest = evidence.digest;
    let sync = receipt.post_merge_sync.as_ref().unwrap().clone();
    assert!(
        super::super::validate_post_merge_sync_delegated_evidence(root, &receipt, &sync,).is_err(),
        "SelfDeclared evidence must not be promoted to provider-backed proof"
    );
}

#[test]
fn schema_v4_requires_explicit_versioned_observation_selectors_and_keeps_v3_closed() {
    let fixture = tempfile::tempdir().expect("fixture directory");
    let mut receipt = deleted_receipt(
        "codex/v4-fixture",
        &fixture.path().join("removed"),
        &fixture.path().join(".git/worktrees/removed"),
        &fixture.path().join(".git"),
    );
    receipt.schema_version = 4;
    let sync = receipt.post_merge_sync.as_mut().unwrap();
    sync.lifecycle_layout = Some(cockpit_protocol::PostMergeLifecycleLayout::Separate);
    sync.documentation = Some(cockpit_protocol::PostMergeDocumentation::Projected);
    sync.source_pull_request.head_revision = "1".repeat(40);
    sync.source_pull_request.base_revision = "2".repeat(40);
    sync.source_pull_request.merge_commit = Some("3".repeat(40));
    sync.sync_pull_request.head_revision = "4".repeat(40);
    sync.sync_pull_request.base_revision = "5".repeat(40);
    sync.sync_pull_request.merge_commit = Some("6".repeat(40));
    sync.finish_revision = "7".repeat(40);
    sync.archive_revision = "8".repeat(40);
    sync.docs_revision = "4".repeat(40);
    sync.current_main_revision = "6".repeat(40);
    receipt.pull_request = sync.source_pull_request.clone();
    receipt.branch.head_revision = sync.sync_pull_request.head_revision.clone();
    receipt.worktree.head_revision = sync.sync_pull_request.head_revision.clone();
    let mut legacy_v3 = receipt.clone();
    legacy_v3.schema_version =
        cockpit_protocol::RESOURCE_FINALIZATION_LIFECYCLE_LAYOUT_SCHEMA_VERSION;
    let legacy_json = serde_json::to_value(&legacy_v3).expect("legacy v3 receipt JSON");
    assert!(
        !legacy_json["postMergeSync"]
            .as_object()
            .unwrap()
            .contains_key("observationSelectors"),
        "legacy v3 output must not acquire a selector field"
    );
    let selector = |name: &[u8]| {
        serde_json::json!({
            "schemaVersion": 1,
            "observationDigest": Digest::sha256_bytes(name).to_string(),
            "receiptDigest": Digest::sha256_bytes(&[name, b"-receipt"].concat()).to_string()
        })
    };
    let selectors = serde_json::json!({
        "source": selector(b"source"),
        "sync": selector(b"sync"),
        "remote": selector(b"remote")
    });
    let mut value = serde_json::to_value(&receipt).expect("receipt JSON");
    value["schemaVersion"] = serde_json::json!(4);
    value["postMergeSync"]["observationSelectors"] = selectors;

    let parsed: ResourceFinalizationReceipt =
        serde_json::from_value(value.clone()).expect("schema-v4 selectors must parse");
    cockpit_protocol::validate_resource_finalization_receipt(&parsed)
        .expect("schema-v4 receipt with three versioned selectors is valid");

    let mut missing_selector_value = value.clone();
    missing_selector_value["postMergeSync"]
        .as_object_mut()
        .unwrap()
        .remove("observationSelectors");
    let missing_selectors: ResourceFinalizationReceipt =
        serde_json::from_value(missing_selector_value).expect("missing selector parses");
    assert!(
        cockpit_protocol::validate_resource_finalization_receipt(&missing_selectors).is_err(),
        "schema-v4 receipts must require all three exact selectors"
    );

    let mut unsupported_selector_value = value.clone();
    unsupported_selector_value["postMergeSync"]["observationSelectors"]["source"]["schemaVersion"] =
        serde_json::json!(2);
    let unsupported_selector: ResourceFinalizationReceipt =
        serde_json::from_value(unsupported_selector_value).expect("selector parses");
    assert!(
        cockpit_protocol::validate_resource_finalization_receipt(&unsupported_selector).is_err(),
        "unsupported selector versions must fail closed"
    );

    value["schemaVersion"] = serde_json::json!(3);
    let legacy_with_selector: ResourceFinalizationReceipt =
        serde_json::from_value(value).expect("legacy shape remains readable for validation");
    assert!(
        cockpit_protocol::validate_resource_finalization_receipt(&legacy_with_selector).is_err(),
        "v1-v3 receipts must not consume v4 selectors"
    );
}

#[test]
fn schema_v4_deleted_transition_preserves_source_selectors_and_appends_remote_selector() {
    let fixture = tempfile::tempdir().expect("fixture directory");
    let mut retained = deleted_receipt(
        "codex/v4-transition-fixture",
        &fixture.path().join("removed"),
        &fixture.path().join(".git/worktrees/removed"),
        &fixture.path().join(".git"),
    );
    retained.schema_version =
        cockpit_protocol::RESOURCE_FINALIZATION_EVIDENCE_OBSERVATION_SCHEMA_VERSION;
    retained.result.disposition = ResourceFinalizationDisposition::Retained;
    retained.after = retained.before.clone();
    {
        let sync = retained.post_merge_sync.as_mut().unwrap();
        sync.lifecycle_layout = Some(cockpit_protocol::PostMergeLifecycleLayout::Separate);
        sync.documentation = Some(cockpit_protocol::PostMergeDocumentation::Projected);
        sync.source_pull_request.head_revision = "1".repeat(40);
        sync.source_pull_request.base_revision = "2".repeat(40);
        sync.source_pull_request.merge_commit = Some("3".repeat(40));
        sync.sync_pull_request.head_revision = "4".repeat(40);
        sync.sync_pull_request.base_revision = "5".repeat(40);
        sync.sync_pull_request.merge_commit = Some("6".repeat(40));
        sync.finish_revision = "7".repeat(40);
        sync.archive_revision = "8".repeat(40);
        sync.docs_revision = "4".repeat(40);
        sync.current_main_revision = "6".repeat(40);
        sync.remote_branch_state = PostMergeSyncRemoteBranchState::Present;
        sync.observation_selectors = Some(PostMergeSyncEvidenceObservationSelectors {
            source: DelegatedEvidenceObservationSelector {
                schema_version: 1,
                observation_digest: Digest::sha256_bytes(b"source observation"),
                receipt_digest: Digest::sha256_bytes(b"source receipt"),
            },
            sync: DelegatedEvidenceObservationSelector {
                schema_version: 1,
                observation_digest: Digest::sha256_bytes(b"sync observation"),
                receipt_digest: Digest::sha256_bytes(b"sync receipt"),
            },
            remote: DelegatedEvidenceObservationSelector {
                schema_version: 1,
                observation_digest: Digest::sha256_bytes(b"remote present observation"),
                receipt_digest: Digest::sha256_bytes(b"remote present receipt"),
            },
        });
        sync.remote_evidence_digest = Digest::sha256_bytes(b"remote present bytes");
    }
    retained.pull_request = retained
        .post_merge_sync
        .as_ref()
        .unwrap()
        .source_pull_request
        .clone();
    let sync_head = retained
        .post_merge_sync
        .as_ref()
        .unwrap()
        .sync_pull_request
        .head_revision
        .clone();
    retained.branch.head_revision = sync_head.clone();
    retained.worktree.head_revision = sync_head;

    let mut deleted = retained.clone();
    deleted.before = retained.after.clone();
    deleted.after.branch = ResourceFinalizationBranchState::Deleted;
    deleted.after.worktree = ResourceFinalizationWorktreeState::Removed;
    deleted.result.disposition = ResourceFinalizationDisposition::Deleted;
    let next_remote_digest = Digest::sha256_bytes(b"remote deleted bytes");
    let sync = deleted.post_merge_sync.as_mut().unwrap();
    sync.remote_branch_state = PostMergeSyncRemoteBranchState::Deleted;
    sync.remote_evidence_digest = next_remote_digest;
    sync.observation_selectors.as_mut().unwrap().remote = DelegatedEvidenceObservationSelector {
        schema_version: 1,
        observation_digest: Digest::sha256_bytes(b"remote deleted observation"),
        receipt_digest: Digest::sha256_bytes(b"remote deleted receipt"),
    };
    let predecessor_value = serde_json::to_value(&retained).expect("retained receipt JSON");
    let transition = ResourceFinalizationTransitionReceipt {
        schema_version: 1,
        transition_id: "transition-1".into(),
        sequence: 1,
        predecessor_receipt_digest: cockpit_protocol::digest_json(&predecessor_value)
            .expect("predecessor digest"),
        governance_append_revision: None,
        receipt: deleted,
    };

    cockpit_protocol::validate_resource_finalization_transition(&retained, &transition, 1)
        .expect("v4 transition preserves exact source/sync observations and appends remote");

    let mut changed_source = transition.clone();
    changed_source
        .receipt
        .post_merge_sync
        .as_mut()
        .unwrap()
        .observation_selectors
        .as_mut()
        .unwrap()
        .source
        .observation_digest = Digest::sha256_bytes(b"changed source selector");
    assert!(
        cockpit_protocol::validate_resource_finalization_transition(&retained, &changed_source, 1)
            .is_err(),
        "a Deleted transition must not rewrite its source observation selector"
    );
}

#[test]
fn schema_v4_uses_the_selected_corrected_observation_when_raw_digest_is_ambiguous() {
    let fixture = tempfile::tempdir().expect("fixture directory");
    let root = fixture.path();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .expect("git init")
            .success()
    );
    git(root, &["config", "user.name", "AI Cockpit Tests"]);
    git(root, &["config", "user.email", "tests@example.invalid"]);
    std::fs::write(root.join("tracked.txt"), "fixture\n").unwrap();
    git(root, &["add", "tracked.txt"]);
    git(root, &["commit", "-q", "-m", "fixture baseline"]);
    super::super::super::attach(root).expect("attach fixture repository");
    super::super::super::start_work_item_with_options(
        root,
        "WI-9997-post-merge-sync-v4-fixture",
        "bind v4 post-merge evidence",
        "resolve exact observation selectors",
        &[".ai/**".into()],
        &crate::WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .expect("start Work Item for v4 evidence binding");
    let runtime = RuntimeContext {
        runtime_version: "test-runtime".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"test-runtime"),
    };
    let collected_at = (chrono::Utc::now() - chrono::Duration::seconds(10))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let remote_ref = "refs/heads/codex/v4-fixture";
    let mut receipt = deleted_receipt(
        "codex/v4-fixture",
        &root.join("target-worktree"),
        &root.join(".git/worktrees/target-worktree"),
        &root.join(".git"),
    );
    receipt.work_item_id = "WI-9997-post-merge-sync-v4-fixture".into();
    receipt.repository_id = super::super::super::repository_id(root).to_string();
    receipt.schema_version = 4;
    receipt.result.disposition = ResourceFinalizationDisposition::Retained;
    receipt.after = receipt.before.clone();
    receipt.timestamp = (chrono::Utc::now() + chrono::Duration::minutes(1))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let sync = receipt.post_merge_sync.as_mut().unwrap();
    sync.lifecycle_layout = Some(cockpit_protocol::PostMergeLifecycleLayout::Separate);
    sync.documentation = Some(cockpit_protocol::PostMergeDocumentation::Projected);
    sync.source_pull_request.head_revision = "1".repeat(40);
    sync.source_pull_request.base_revision = "2".repeat(40);
    sync.source_pull_request.merge_commit = Some("3".repeat(40));
    sync.sync_pull_request.head_revision = "4".repeat(40);
    sync.sync_pull_request.base_revision = "5".repeat(40);
    sync.sync_pull_request.merge_commit = Some("6".repeat(40));
    sync.finish_revision = "7".repeat(40);
    sync.archive_revision = "8".repeat(40);
    sync.docs_revision = "4".repeat(40);
    sync.current_main_revision = "6".repeat(40);
    sync.remote_branch_ref = remote_ref.into();
    sync.remote_branch_state = PostMergeSyncRemoteBranchState::Present;
    receipt.pull_request = sync.source_pull_request.clone();
    receipt.branch.head_revision = sync.sync_pull_request.head_revision.clone();
    receipt.worktree.head_revision = sync.sync_pull_request.head_revision.clone();

    let source_identity = sync.source_pull_request.clone();
    let source_raw = github_pull_request_body(&source_identity, "source");
    let incorrect_source = DelegatedEvidence {
        provider: "github".into(),
        subject: source_identity.url.clone(),
        origin: "https://api.github.com/repos/example/fixture/issues/9001".into(),
        assurance: AssuranceLevel::ProviderVerified,
        collected_at: collected_at.clone(),
        digest: Digest::sha256_bytes(&source_raw),
        validity: EvidenceValidity::Valid,
        raw_evidence_ref: ".ai/evidence/external/v4-source.json".into(),
    };
    let incorrect_observation = super::super::super::import_delegated_evidence_observation(
        root,
        &receipt.work_item_id,
        &incorrect_source,
        &source_raw,
        &runtime,
    )
    .expect("retain the original incorrect source observation");
    let corrected_source = DelegatedEvidence {
        origin: github_pull_request_origin(&source_identity),
        ..incorrect_source.clone()
    };
    let corrected_observation = super::super::super::import_delegated_evidence_observation(
        root,
        &receipt.work_item_id,
        &corrected_source,
        &source_raw,
        &runtime,
    )
    .expect("append the corrected source with the same raw digest");
    assert_eq!(incorrect_source.digest, corrected_source.digest);
    assert_ne!(
        incorrect_observation.selector.observation_digest,
        corrected_observation.selector.observation_digest
    );

    let sync_identity = sync.sync_pull_request.clone();
    let sync_raw = github_pull_request_body(&sync_identity, &receipt.branch.name);
    let sync_evidence = DelegatedEvidence {
        provider: "github".into(),
        subject: sync_identity.url.clone(),
        origin: github_pull_request_origin(&sync_identity),
        assurance: AssuranceLevel::ProviderVerified,
        collected_at: collected_at.clone(),
        digest: Digest::sha256_bytes(&sync_raw),
        validity: EvidenceValidity::Valid,
        raw_evidence_ref: ".ai/evidence/external/v4-sync.json".into(),
    };
    let sync_observation = super::super::super::import_delegated_evidence_observation(
        root,
        &receipt.work_item_id,
        &sync_evidence,
        &sync_raw,
        &runtime,
    )
    .expect("append sync observation");
    let remote_raw = github_present_ref_body(remote_ref, &"4".repeat(40));
    let remote_evidence = DelegatedEvidence {
        provider: "github".into(),
        subject: remote_ref.into(),
        origin: github_ref_origin(remote_ref),
        assurance: AssuranceLevel::ProviderVerified,
        collected_at: collected_at.clone(),
        digest: Digest::sha256_bytes(&remote_raw),
        validity: EvidenceValidity::Valid,
        raw_evidence_ref: ".ai/evidence/external/v4-remote.json".into(),
    };
    let remote_observation = super::super::super::import_delegated_evidence_observation(
        root,
        &receipt.work_item_id,
        &remote_evidence,
        &remote_raw,
        &runtime,
    )
    .expect("append remote observation");

    let mut value = serde_json::to_value(&receipt).expect("v4 receipt JSON");
    value["postMergeSync"]["sourceEvidenceDigest"] =
        serde_json::json!(corrected_source.digest.to_string());
    value["postMergeSync"]["syncEvidenceDigest"] =
        serde_json::json!(sync_evidence.digest.to_string());
    value["postMergeSync"]["remoteEvidenceDigest"] =
        serde_json::json!(remote_evidence.digest.to_string());
    value["postMergeSync"]["observationSelectors"] = serde_json::json!({
        "source": corrected_observation.selector,
        "sync": sync_observation.selector,
        "remote": remote_observation.selector
    });
    let v4_receipt: ResourceFinalizationReceipt =
        serde_json::from_value(value.clone()).expect("schema-v4 selectors parse");
    cockpit_protocol::validate_resource_finalization_receipt(&v4_receipt)
        .expect("schema-v4 identity is valid");
    super::super::validate_post_merge_sync_delegated_evidence(
        root,
        &v4_receipt,
        v4_receipt.post_merge_sync.as_ref().unwrap(),
    )
    .expect("schema-v4 evidence validation must use the corrected exact selector");

    value["postMergeSync"]["observationSelectors"]["source"] =
        serde_json::to_value(&incorrect_observation.selector).unwrap();
    let wrong_selector_receipt: ResourceFinalizationReceipt =
        serde_json::from_value(value).expect("wrong selector remains structurally valid");
    assert!(
        super::super::validate_post_merge_sync_delegated_evidence(
            root,
            &wrong_selector_receipt,
            wrong_selector_receipt.post_merge_sync.as_ref().unwrap(),
        )
        .is_err(),
        "the preserved incorrect observation cannot be selected as source proof"
    );
}

#[test]
fn schema_v2_deleted_requires_branch_worktree_and_gitdir_absence() {
    let fixture = tempfile::tempdir().expect("fixture directory");
    let root = fixture.path().join("control");
    let worktree = fixture.path().join("target-worktree");
    std::fs::create_dir_all(&root).expect("control checkout directory");
    let output = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .expect("git init starts");
    assert!(output.success());
    git(&root, &["config", "user.name", "AI Cockpit Tests"]);
    git(&root, &["config", "user.email", "tests@example.invalid"]);
    std::fs::write(root.join("tracked.txt"), "fixture\n").unwrap();
    git(&root, &["add", "tracked.txt"]);
    git(&root, &["commit", "-q", "-m", "fixture baseline"]);
    git(&root, &["branch", "-M", "main"]);
    git(
        &root,
        &[
            "worktree",
            "add",
            "-b",
            "codex/sync-fixture-post-merge-proof",
            worktree.to_str().unwrap(),
            "HEAD",
        ],
    );
    let git_file = std::fs::read_to_string(worktree.join(".git")).unwrap();
    let worktree_git_dir = PathBuf::from(git_file.trim().strip_prefix("gitdir: ").unwrap());
    let common_dir = git(
        &root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    );
    git(
        &root,
        &["worktree", "remove", "--force", worktree.to_str().unwrap()],
    );
    git(
        &root,
        &["branch", "-D", "codex/sync-fixture-post-merge-proof"],
    );

    let receipt = deleted_receipt(
        "codex/sync-fixture-post-merge-proof",
        &worktree,
        &worktree_git_dir,
        Path::new(&common_dir),
    );
    assert!(local_resources_deleted(&root, &receipt).unwrap());

    std::fs::create_dir(&worktree).unwrap();
    assert!(!local_resources_deleted(&root, &receipt).unwrap());
    std::fs::remove_dir(&worktree).unwrap();

    std::fs::create_dir_all(&worktree_git_dir).unwrap();
    assert!(!local_resources_deleted(&root, &receipt).unwrap());
    std::fs::remove_dir_all(&worktree_git_dir).unwrap();

    git(
        &root,
        &["branch", "codex/sync-fixture-post-merge-proof", "HEAD"],
    );
    assert!(!local_resources_deleted(&root, &receipt).unwrap());
}

#[test]
fn schema_v2_retained_requires_exact_local_worktree_identity() {
    let fixture = tempfile::tempdir().expect("fixture directory");
    let root = fixture.path().join("control");
    let worktree = fixture.path().join("target-worktree");
    std::fs::create_dir_all(&root).expect("control checkout directory");
    let output = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status()
        .expect("git init starts");
    assert!(output.success());
    git(&root, &["config", "user.name", "AI Cockpit Tests"]);
    git(&root, &["config", "user.email", "tests@example.invalid"]);
    std::fs::write(root.join("tracked.txt"), "fixture\n").unwrap();
    git(&root, &["add", "tracked.txt"]);
    git(&root, &["commit", "-q", "-m", "fixture baseline"]);
    git(&root, &["branch", "-M", "main"]);
    let branch = "codex/sync-fixture-retained-proof";
    git(
        &root,
        &[
            "worktree",
            "add",
            "-b",
            branch,
            worktree.to_str().unwrap(),
            "HEAD",
        ],
    );
    let head = git(&worktree, &["rev-parse", "--verify", "HEAD"]);
    let git_file = std::fs::read_to_string(worktree.join(".git")).unwrap();
    let worktree_git_dir = PathBuf::from(git_file.trim().strip_prefix("gitdir: ").unwrap());
    let common_dir = super::super::git_common_dir(&root).unwrap();
    let mut receipt = deleted_receipt(branch, &worktree, &worktree_git_dir, &common_dir);
    receipt.branch.head_revision = head.clone();
    receipt.worktree.head_revision = head.clone();
    receipt.before.branch = ResourceFinalizationBranchState::Present;
    receipt.before.worktree = ResourceFinalizationWorktreeState::Clean;
    receipt.after.branch = ResourceFinalizationBranchState::Present;
    receipt.after.worktree = ResourceFinalizationWorktreeState::Clean;
    receipt.result.disposition = ResourceFinalizationDisposition::Retained;
    let sync = receipt.post_merge_sync.as_mut().unwrap();
    sync.sync_pull_request.head_revision = head;
    sync.docs_revision = sync.sync_pull_request.head_revision.clone();
    sync.remote_branch_state = PostMergeSyncRemoteBranchState::Present;
    let sync = receipt.post_merge_sync.as_ref().unwrap().clone();
    validate_post_merge_sync_local_state(&root, &receipt, &sync)
        .expect("retained worktree identity should match the receipt");

    let mut wrong_git_dir = sync.clone();
    wrong_git_dir.worktree_git_dir = fixture.path().join("wrong-git-dir").display().to_string();
    assert!(validate_post_merge_sync_local_state(&root, &receipt, &wrong_git_dir).is_err());

    std::fs::write(worktree.join("untracked.txt"), "dirty\n").unwrap();
    assert!(validate_post_merge_sync_local_state(&root, &receipt, &sync).is_err());
}
