use super::{local_resources_deleted, validate_post_merge_sync_local_state};
use crate::{
    RepositoryVerificationPolicy, RepositoryVerificationRequest, preflight_work_item_with_runtime,
    start_work_item_with_options,
};
use cockpit_core::Digest;
use cockpit_protocol::{
    AssuranceLevel, DelegatedEvidence, DelegatedEvidenceObservationSelector, EvidenceValidity,
    PostMergeSyncEvidence, PostMergeSyncEvidenceObservationSelectors,
    PostMergeSyncRemoteBranchState, ResourceFinalizationBranchIdentity,
    ResourceFinalizationBranchState, ResourceFinalizationContext, ResourceFinalizationDisposition,
    ResourceFinalizationPullRequestIdentity, ResourceFinalizationPullRequestState,
    ResourceFinalizationReceipt, ResourceFinalizationResult, ResourceFinalizationState,
    ResourceFinalizationTransitionReceipt, ResourceFinalizationWorktreeIdentity,
    ResourceFinalizationWorktreeState, RuntimeContext,
};
use std::path::{Path, PathBuf};
use std::process::Command;

fn git(root: &Path, args: &[&str]) -> String {
    let _fixture_step = crate::windows_fixture_observation::step(46);
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .expect("git command starts");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("git output is UTF-8")
        .trim()
        .to_owned()
}

#[test]
fn exact_archive_delta_compares_the_two_selected_commits() {
    let directory = post_merge_history_fixture();
    let root = directory.path();
    git(root, &["config", "diff.renames", "true"]);

    let active = ".ai/work-items/active/WI-DELTA-FIXTURE";
    let archive = ".ai/work-items/archive/WI-DELTA-FIXTURE";
    for location in [active, archive] {
        std::fs::create_dir_all(root.join(location).parent().unwrap()).unwrap();
    }
    let records = [
        "contract.json",
        "summary.json",
        "events.jsonl",
        "outcome.json",
        "task-report.json",
        "task-report.md",
    ];
    for record in records {
        std::fs::write(root.join(format!("{active}.{record}")), record).unwrap();
    }
    let foreign_paths = ["product.txt", ".ai/cockpit.toml"];
    for path in foreign_paths {
        std::fs::write(root.join(path), "original\n").unwrap();
    }
    let source = commit(root, "finished source");

    let mut expected = vec![format!("A:{archive}.archive.json")];
    for record in records {
        let from = format!("{active}.{record}");
        let to = format!("{archive}.{record}");
        std::fs::rename(root.join(&from), root.join(&to)).unwrap();
        expected.push(format!("D:{from}"));
        expected.push(format!("A:{to}"));
    }
    std::fs::write(root.join(format!("{archive}.archive.json")), "{}\n").unwrap();
    let archive_commit = commit(root, "archive records");
    super::validate_stage_changes(root, &archive_commit, &expected)
        .expect("the archive itself has exactly the expected path changes");

    git(
        root,
        &["commit", "--allow-empty", "-qm", "same archive tree"],
    );
    let archive_tip = git(root, &["rev-parse", "HEAD"]);
    super::validate_commit_path_changes(root, &source, &archive_tip, &expected)
        .expect("the source-to-tip comparison accepts the exact archive delta");
    assert!(
        super::validate_stage_changes(root, &archive_tip, &expected).is_err(),
        "stage validation still compares only with the direct parent"
    );

    for path in foreign_paths {
        git(root, &["checkout", "-q", "--detach", &archive_tip]);
        std::fs::write(root.join(path), "changed\n").unwrap();
        let drifted = commit(root, "unrelated change");
        let error = super::validate_commit_path_changes(root, &source, &drifted, &expected)
            .expect_err("an extra path must be rejected");
        assert!(
            error
                .to_string()
                .contains("changed paths outside its exact approved set"),
            "{path}: {error}"
        );
    }
}

#[test]
fn finish_parent_must_be_the_single_direct_predecessor() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let ancestor = git(root, &["rev-parse", "HEAD"]);
    let tree = git(root, &["rev-parse", "HEAD^{tree}"]);
    let parent = commit_tree_with_parents(root, &tree, &[&ancestor], "finish predecessor");
    let finish = commit_tree_with_parents(root, &tree, &[&parent], "finish");
    let side = commit_tree_with_parents(root, &tree, &[&ancestor], "other branch");
    let merge = commit_tree_with_parents(root, &tree, &[&parent, &side], "two-parent finish");

    assert_eq!(
        super::single_parent(root, &finish).expect("read the finish parent"),
        parent
    );
    super::require_exact_parent_chain(root, &finish, &[&parent])
        .expect("the declared direct predecessor matches");
    let error = super::require_exact_parent_chain(root, &finish, &[&ancestor])
        .expect_err("an ancestor is not the direct predecessor");
    assert!(error.to_string().contains("unexpected parent list"));

    for revision in [&ancestor, &merge] {
        let error =
            super::single_parent(root, revision).expect_err("a finish must have one parent");
        assert!(
            error.to_string().contains("must have exactly one parent"),
            "{revision}: {error}"
        );
        let error = super::require_exact_parent_chain(root, revision, &[&parent])
            .expect_err("an exact one-parent match must reject the other parent counts");
        assert!(error.to_string().contains("unexpected parent list"));
    }
}

fn github_pull_request_origin_for_repository(
    identity: &ResourceFinalizationPullRequestIdentity,
) -> String {
    let (repository, number) =
        super::github_repository_from_pull_request_url(&identity.url).unwrap();
    format!("https://api.github.com/repos/{repository}/pulls/{number}")
}

fn github_pull_request_body_for_repository(
    identity: &ResourceFinalizationPullRequestIdentity,
    head_ref: &str,
) -> Vec<u8> {
    let (repository, _) = super::github_repository_from_pull_request_url(&identity.url).unwrap();
    serde_json::to_vec(&serde_json::json!({
        "number": identity.number,
        "html_url": identity.url,
        "state": "closed",
        "merged": true,
        "merge_commit_sha": identity.merge_commit,
        "head": {
            "ref": head_ref,
            "sha": identity.head_revision,
            "repo": {"full_name": repository}
        },
        "base": {
            "ref": identity.base_branch,
            "sha": identity.base_revision,
            "repo": {"full_name": repository}
        }
    }))
    .expect("GitHub pull request observation serializes")
}

fn commit_tree_with_parents(root: &Path, tree: &str, parents: &[&str], message: &str) -> String {
    let mut args = vec!["commit-tree", tree];
    for parent in parents {
        args.extend(["-p", parent]);
    }
    args.extend(["-m", message]);
    git(root, &args)
}

#[test]
fn record_resource_finalization_accepts_tempdir_bound_initial_contract() {
    let fixture = tempfile::tempdir().expect("fixture directory");
    let root = fixture.path().join("repository");
    let worktree_path = fixture.path().join("synthetic-resource-worktree");
    std::fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "AI Cockpit Tests"]);
    git(&root, &["config", "user.email", "tests@example.invalid"]);
    git(&root, &["checkout", "-q", "-b", "main"]);
    std::fs::write(root.join("source.txt"), "synthetic repository\n").unwrap();
    git(&root, &["add", "source.txt"]);
    let head = commit(&root, "synthetic initial repository");

    let id = "WI-1080-resource-finalization-tempdir";
    let branch = "codex/wi1080-resource-finalization-tempdir";
    let pull_request = "https://github.com/example/ai-cockpit-fixture/pull/9001";
    let context = ResourceFinalizationContext {
        branch: branch.into(),
        worktree: worktree_path.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: pull_request.into(),
    };
    git(
        &root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            branch,
            worktree_path.to_str().unwrap(),
            &head,
        ],
    );

    let repository_id = super::super::repository_id(&root).to_string();
    let contract = serde_json::json!({
        "protocolVersion": 1,
        "repositoryId": repository_id,
        "workItemId": id,
        "intent": "Exercise the public resource-finalization boundary with an isolated fixture.",
        "goal": "Bind a synthetic retained resource to a TempDir-owned initial Contract.",
        "scope": ["source.txt"],
        "outOfScope": [],
        "risk": "normal",
        "authority": "authorized",
        "acceptanceCriteria": ["The retained resource receipt matches the initial Contract."],
        "requiredEvidenceClasses": ["verification"],
        "baseRevision": head,
        "projectProfileDigest": Digest::sha256_bytes(b"synthetic project profile").to_string(),
        "repositorySnapshotDigest": Digest::sha256_bytes(b"synthetic repository snapshot").to_string(),
        "resourceContext": serde_json::to_value(&context).unwrap()
    });
    let contract: cockpit_protocol::Contract =
        serde_json::from_value(contract.clone()).expect("synthetic initial Contract parses");
    contract
        .validate()
        .expect("synthetic initial Contract is valid");
    let contract_bytes = serde_json::to_vec_pretty(&contract).unwrap();
    let contract_digest = Digest::sha256_bytes(&contract_bytes);

    let archive = root.join(".ai/work-items/archive");
    let active = root.join(".ai/work-items/active");
    std::fs::create_dir_all(&archive).unwrap();
    std::fs::create_dir_all(&active).unwrap();
    let contract_path = archive.join(format!("{id}.contract.json"));
    std::fs::write(&contract_path, &contract_bytes).unwrap();
    std::fs::write(active.join(format!("{id}.contract.json")), &contract_bytes).unwrap();
    let summary_bytes = serde_json::to_vec(&serde_json::json!({"workItemId": id})).unwrap();
    let outcome_bytes = serde_json::to_vec(&serde_json::json!({"workItemId": id})).unwrap();
    std::fs::write(archive.join(format!("{id}.summary.json")), &summary_bytes).unwrap();
    std::fs::write(archive.join(format!("{id}.outcome.json")), &outcome_bytes).unwrap();
    let manifest = serde_json::json!({
        "workItemId": id,
        "state": "archived",
        "files": {
            "contractDigest": contract_digest.to_string(),
            "summaryDigest": Digest::sha256_bytes(&summary_bytes).to_string(),
            "outcomeDigest": Digest::sha256_bytes(&outcome_bytes).to_string()
        }
    });
    std::fs::write(
        archive.join(format!("{id}.archive.json")),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    git(
        &root,
        &[
            "add",
            "--",
            &format!(".ai/work-items/archive/{id}.archive.json"),
            &format!(".ai/work-items/archive/{id}.contract.json"),
            &format!(".ai/work-items/archive/{id}.summary.json"),
            &format!(".ai/work-items/archive/{id}.outcome.json"),
        ],
    );
    git(
        &root,
        &[
            "commit",
            "--quiet",
            "-m",
            "record the synthetic archive introduction",
        ],
    );

    let runtime = RuntimeContext {
        runtime_version: "test-runtime".into(),
        protocol_version: 1,
        runtime_digest: Digest::sha256_bytes(b"synthetic test runtime"),
    };
    let mut receipt = deleted_receipt(
        branch,
        &worktree_path,
        &worktree_path.join(".git"),
        &root.join(".git"),
    );
    receipt.schema_version = cockpit_protocol::RESOURCE_FINALIZATION_SCHEMA_VERSION;
    receipt.work_item_id = id.into();
    receipt.repository_id = repository_id;
    receipt.runtime_version = runtime.runtime_version.clone();
    receipt.runtime_digest = runtime.runtime_digest.clone();
    receipt.provider = "github".into();
    receipt.pull_request = ResourceFinalizationPullRequestIdentity {
        number: 9001,
        url: pull_request.into(),
        head_revision: head.clone(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        base_revision: head.clone(),
        merge_commit: Some(head.clone()),
    };
    receipt.branch = ResourceFinalizationBranchIdentity {
        name: branch.into(),
        remote: "origin".into(),
        head_revision: head.clone(),
    };
    receipt.worktree = ResourceFinalizationWorktreeIdentity {
        worktree_id: "synthetic-tempdir-worktree".into(),
        path: worktree_path.display().to_string(),
        branch: branch.into(),
        head_revision: head,
    };
    receipt.before = ResourceFinalizationState {
        pull_request: ResourceFinalizationPullRequestState::Merged,
        branch: ResourceFinalizationBranchState::Present,
        worktree: ResourceFinalizationWorktreeState::Clean,
    };
    receipt.after = receipt.before.clone();
    receipt.result.disposition = ResourceFinalizationDisposition::Retained;
    receipt.contract_digest = Some(contract_digest.clone());
    receipt.contract_base_revision = Some(contract.base_revision.clone());
    receipt.resource_context = Some(context.clone());
    receipt.post_merge_sync = None;
    receipt.timestamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    cockpit_protocol::validate_resource_finalization_receipt_for(
        &receipt,
        &contract.repository_id,
        id,
        Some(&contract_digest),
        Some(&context),
    )
    .expect("the synthetic receipt must pass protocol identity validation");
    let receipt_path = fixture.path().join("retained-resource-receipt.json");
    std::fs::write(&receipt_path, serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
    let result = super::record_resource_finalization(&root, id, &receipt_path, &runtime)
        .expect("the public repository finalization entry point accepts the TempDir fixture");
    assert_eq!(result["state"], "recorded");
}

fn recorded_post_merge_layout_fixture(
    schema_version: u32,
) -> (
    tempfile::TempDir,
    PathBuf,
    PathBuf,
    ResourceFinalizationReceipt,
    RuntimeContext,
) {
    let _fixture_step = crate::windows_fixture_observation::step(37);
    recorded_post_merge_layout_fixture_with_docs(schema_version, false)
}

fn recorded_post_merge_layout_fixture_with_docs(
    schema_version: u32,
    projected: bool,
) -> (
    tempfile::TempDir,
    PathBuf,
    PathBuf,
    ResourceFinalizationReceipt,
    RuntimeContext,
) {
    let _fixture_step = crate::windows_fixture_observation::step(38);
    post_merge_layout_fixture(schema_version, projected, false)
}

fn gitlab_fixture_caller() -> cockpit_protocol::TaskAuthorizationCaller {
    cockpit_protocol::TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:gitlab-fixture".into(),
        authority_source: "conversation:gitlab-fixture-owner".into(),
        assurance: AssuranceLevel::SelfDeclared,
    }
}

fn post_merge_layout_fixture(
    schema_version: u32,
    projected: bool,
    gitlab: bool,
) -> (
    tempfile::TempDir,
    PathBuf,
    PathBuf,
    ResourceFinalizationReceipt,
    RuntimeContext,
) {
    let _fixture_step = crate::windows_fixture_observation::step(39);
    post_merge_layout_fixture_with_retained(schema_version, projected, gitlab, true)
}

fn post_merge_layout_fixture_with_retained(
    schema_version: u32,
    projected: bool,
    gitlab: bool,
    record_retained: bool,
) -> (
    tempfile::TempDir,
    PathBuf,
    PathBuf,
    ResourceFinalizationReceipt,
    RuntimeContext,
) {
    let _fixture_step = crate::windows_fixture_observation::step(40);
    post_merge_layout_fixture_at_verification_boundary(
        schema_version,
        projected,
        gitlab,
        record_retained,
        !gitlab,
    )
}

fn retained_remote_observation_fixture() -> (
    tempfile::TempDir,
    PathBuf,
    PathBuf,
    ResourceFinalizationReceipt,
    RuntimeContext,
) {
    let _fixture_step = crate::windows_fixture_observation::step(41);
    post_merge_layout_fixture_at_verification_boundary(4, false, false, true, true)
}

fn post_merge_layout_fixture_at_verification_boundary(
    schema_version: u32,
    projected: bool,
    gitlab: bool,
    record_retained: bool,
    verification_already_at_source: bool,
) -> (
    tempfile::TempDir,
    PathBuf,
    PathBuf,
    ResourceFinalizationReceipt,
    RuntimeContext,
) {
    let _fixture_step = crate::windows_fixture_observation::step(42);
    post_merge_layout_fixture_for_base(
        schema_version,
        projected,
        gitlab,
        record_retained,
        verification_already_at_source,
        ("origin", "main"),
    )
}

fn post_merge_layout_fixture_for_base(
    schema_version: u32,
    projected: bool,
    gitlab: bool,
    record_retained: bool,
    verification_already_at_source: bool,
    (base_remote, base_branch): (&str, &str),
) -> (
    tempfile::TempDir,
    PathBuf,
    PathBuf,
    ResourceFinalizationReceipt,
    RuntimeContext,
) {
    let _fixture_step = crate::windows_fixture_observation::step(43);
    use cockpit_protocol::PROTOCOL_VERSION;

    let fixture_op_150 = crate::windows_fixture_observation::step(150);
    let fixture = tempfile::tempdir().expect("fixture directory");
    drop(fixture_op_150);
    let fixture_op_151 = crate::windows_fixture_observation::step(151);
    let root = fixture.path().join("repository");
    drop(fixture_op_151);
    let fixture_op_152 = crate::windows_fixture_observation::step(152);
    let worktree_path = fixture.path().join("synthetic-resource-worktree");
    drop(fixture_op_152);
    let fixture_op_153 = crate::windows_fixture_observation::step(153);
    std::fs::create_dir_all(&root).unwrap();
    drop(fixture_op_153);
    let fixture_op_154 = crate::windows_fixture_observation::step(154);
    git(&root, &["init", "--quiet", "-b", base_branch]);
    drop(fixture_op_154);
    let fixture_op_155 = crate::windows_fixture_observation::step(155);
    git(&root, &["config", "core.autocrlf", "false"]);
    drop(fixture_op_155);
    let fixture_op_156 = crate::windows_fixture_observation::step(156);
    git(&root, &["config", "user.name", "AI Cockpit Tests"]);
    drop(fixture_op_156);
    let fixture_op_157 = crate::windows_fixture_observation::step(157);
    git(&root, &["config", "user.email", "tests@example.invalid"]);
    drop(fixture_op_157);
    let fixture_op_158 = crate::windows_fixture_observation::step(158);
    std::fs::write(root.join("seed.txt"), "synthetic repository\n").unwrap();
    drop(fixture_op_158);
    let fixture_op_159 = crate::windows_fixture_observation::step(159);
    super::super::attach(&root).expect("attach synthetic repository");
    drop(fixture_op_159);
    if projected {
        write_synthetic_layout_docs(
            &root,
            "WI-1080-resource-finalization-v3-tempdir",
            &Digest::sha256_bytes(b"initial document placeholder"),
            false,
        );
    }
    let fixture_op_160 = crate::windows_fixture_observation::step(160);
    git(&root, &["add", "--all"]);
    drop(fixture_op_160);
    let fixture_op_161 = crate::windows_fixture_observation::step(161);
    git(
        &root,
        &["commit", "--quiet", "-m", "synthetic repository baseline"],
    );
    drop(fixture_op_161);
    let fixture_op_162 = crate::windows_fixture_observation::step(162);
    let base = git(&root, &["rev-parse", "HEAD"]);
    drop(fixture_op_162);

    let id = "WI-1080-resource-finalization-v3-tempdir";
    let branch = "codex/wi1080-resource-finalization-v3-tempdir";
    let fixture_op_163 = crate::windows_fixture_observation::step(163);
    let (provider, source_pr_url, sync_pr_url) = if gitlab {
        (
            "gitlab",
            "https://gitlab.example.invalid/team/app/-/merge_requests/9001",
            "https://gitlab.example.invalid/team/app/-/merge_requests/9002",
        )
    } else {
        (
            "github",
            "https://github.com/example/ai-cockpit-fixture/pull/9001",
            "https://github.com/example/ai-cockpit-fixture/pull/9002",
        )
    };
    drop(fixture_op_163);
    if schema_version == 4 || (base_remote, base_branch) != ("origin", "main") {
        let fixture_op_164 = crate::windows_fixture_observation::step(164);
        let fetch_url = source_pr_url
            .split_once(if gitlab {
                "/-/merge_requests/"
            } else {
                "/pull/"
            })
            .unwrap()
            .0;
        drop(fixture_op_164);
        let fixture_op_165 = crate::windows_fixture_observation::step(165);
        git(&root, &["remote", "add", base_remote, fetch_url]);
        drop(fixture_op_165);
        let fixture_op_166 = crate::windows_fixture_observation::step(166);
        git(
            &root,
            &[
                "config",
                &format!("branch.{base_branch}.remote"),
                base_remote,
            ],
        );
        drop(fixture_op_166);
        let fixture_op_167 = crate::windows_fixture_observation::step(167);
        git(
            &root,
            &[
                "config",
                &format!("branch.{base_branch}.merge"),
                &format!("refs/heads/{base_branch}"),
            ],
        );
        drop(fixture_op_167);
        let fixture_op_168 = crate::windows_fixture_observation::step(168);
        git(
            &root,
            &[
                "update-ref",
                &format!("refs/remotes/{base_remote}/{base_branch}"),
                &base,
            ],
        );
        drop(fixture_op_168);
    }
    let context = ResourceFinalizationContext {
        branch: branch.into(),
        worktree: worktree_path.display().to_string(),
        base_branch: base_branch.into(),
        base_remote: base_remote.into(),
        provider: provider.into(),
        pull_request: source_pr_url.into(),
    };
    let fixture_op_169 = crate::windows_fixture_observation::step(169);
    git(&root, &["checkout", "--quiet", "-b", branch]);
    drop(fixture_op_169);
    let fixture_op_170 = crate::windows_fixture_observation::step(170);
    start_work_item_with_options(
        &root,
        id,
        "exercise schema-v3 resource finalization end to end",
        "validate one TempDir-bound v3 receipt through the public recorder",
        &if projected {
            vec![".ai/**".into(), "seed.txt".into(), "docs/**".into()]
        } else {
            vec![".ai/**".into(), "seed.txt".into()]
        },
        &crate::WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["the same v3 receipt passes both validation layers".into()],
            required_evidence_classes: vec!["verification".into()],
            verification_commands: if gitlab { vec!["true".into()] } else { vec![] },
            ..crate::WorkItemStartOptions::default()
        },
    )
    .expect("start synthetic lifecycle");
    drop(fixture_op_170);
    let uses_archived_binding = gitlab && (base_remote, base_branch) != ("origin", "main");
    if !uses_archived_binding {
        let fixture_op_171 = crate::windows_fixture_observation::step(171);
        super::plan_resource_finalization(&root, id, &context)
            .expect("bind the TempDir-owned resource before verification");
        drop(fixture_op_171);
    }
    let runtime = RuntimeContext {
        runtime_version: "test-runtime".into(),
        protocol_version: PROTOCOL_VERSION,
        runtime_digest: Digest::sha256_bytes(b"synthetic v3 test runtime"),
    };
    let fixture_op_172 = crate::windows_fixture_observation::step(172);
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{id}.contract.json"));
    drop(fixture_op_172);
    let caller = gitlab.then(gitlab_fixture_caller);
    if gitlab {
        let fixture_op_173 = crate::windows_fixture_observation::step(173);
        let contract = super::read_json(&contract_path).unwrap();
        drop(fixture_op_173);
        let mut policy = serde_json::json!({
            "schemaVersion":1, "agentActor":"agent:gitlab-fixture", "authoritySource":"conversation:gitlab-fixture-owner",
            "allowedActions":["checkpoint","run_preflight","run_verification","finish","archive_when_reviewed","record_finalization","finalize_verify"],
            "closeoutActions":[], "expiresAt":"2099-01-01T00:00:00Z",
            "publicTarget":{"provider":"gitlab","repository":"https://gitlab.example.invalid/team/app","baseBranch":base_branch}
        });
        if uses_archived_binding {
            policy["allowedActions"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!("finalize_resources"));
        }
        let fixture_op_174 = crate::windows_fixture_observation::step(174);
        super::super::amend_work_item_contract_with_runtime(
            &root, id, &serde_json::json!({
                "schemaVersion":1, "changeId":"gitlab-fixture-policy",
                "expectedContractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
                "reason":"isolated fixture owner policy",
                "changes":[{"path":"/governanceProfile","operation":"set","value":{"taskAuthorization":policy}}]
            }), "isolated fixture owner policy", &runtime,
        ).unwrap();
        drop(fixture_op_174);
        let fixture_op_175 = crate::windows_fixture_observation::step(175);
        preflight_work_item_with_runtime(&root, &contract_path, &runtime).unwrap();
        drop(fixture_op_175);
        let fixture_op_176 = crate::windows_fixture_observation::step(176);
        let contract = super::read_json(&contract_path).unwrap();
        drop(fixture_op_176);
        let fixture_op_177 = crate::windows_fixture_observation::step(177);
        let summary =
            super::read_json(&root.join(format!(".ai/work-items/active/{id}.summary.json")))
                .unwrap();
        drop(fixture_op_177);
        let fixture_op_179 = crate::windows_fixture_observation::step(179);
        let decision = serde_json::json!({"decisionEvidence":{
            "schemaVersion":1, "decisionId":"contract-preflight-review", "decision":"confirm_review",
            "workItemId":id, "repositoryId":super::super::repository_id(&root),
            "contractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":chrono::Utc::now().to_rfc3339(), "recordedBy":"agent:fixture-authority",
            "reason":"synthetic owner confirmation in an isolated Work Item"
        }});
        drop(fixture_op_179);
        let fixture_op_180 = crate::windows_fixture_observation::step(180);
        super::super::record_work_item_governance_controls_with_runtime(
            &root, id, &decision, &runtime,
        )
        .unwrap();
        drop(fixture_op_180);
    }
    let fixture_op_181 = crate::windows_fixture_observation::step(181);
    let initial_preflight = if gitlab {
        super::super::preflight_work_item_with_caller(
            &root,
            &contract_path,
            &runtime,
            caller.as_ref(),
        )
        .expect("record GitLab fixture preflight")
        .decision
    } else {
        preflight_work_item_with_runtime(&root, &contract_path, &runtime)
            .expect("record initial preflight")
    };
    drop(fixture_op_181);
    let fixture_op_182 = crate::windows_fixture_observation::step(182);
    assert_ne!(
        initial_preflight.state,
        cockpit_core::DecisionState::Red,
        "initial fixture preflight: {initial_preflight:?}"
    );
    drop(fixture_op_182);
    if gitlab {
        let fixture_op_183 = crate::windows_fixture_observation::step(183);
        super::super::checkpoint_work_item_with_caller(&root, id, &runtime, caller.as_ref())
            .expect("checkpoint GitLab fixture source");
        drop(fixture_op_183);
    } else {
        let fixture_op_184 = crate::windows_fixture_observation::step(184);
        super::super::checkpoint_work_item(&root, id).expect("checkpoint synthetic source");
        drop(fixture_op_184);
    }
    let record_fixture_verification = || {
        let request = RepositoryVerificationRequest {
            node_id: "resource-finalization-v3-tempdir".into(),
            program: "true".into(),
            args: Vec::new(),
            scope: if projected {
                vec![".ai/**".into(), "seed.txt".into(), "docs/**".into()]
            } else {
                vec![".ai/**".into(), "seed.txt".into()]
            },
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: runtime.runtime_digest.to_string(),
            base_commit: None,
            workers: 1,
            work_item_id: Some(id.into()),
            timeout_seconds: None,
            policy: RepositoryVerificationPolicy::NeverReuse,
        };
        let fixture_op_185 = crate::windows_fixture_observation::step(185);
        let execution = if gitlab {
            super::super::run_repository_verification_with_task_authorization(
                &root,
                &request,
                &runtime,
                caller.as_ref(),
                |_, _, _| Ok(()),
            )
        } else {
            super::super::run_repository_verification(&root, &request)
        }
        .expect("run synthetic verification");
        drop(fixture_op_185);
        if let [record] = execution.receipt.execution_records.as_slice() {
            crate::windows_fixture_observation::verification_return(record.spawned, record.timed_out, record.exit_code);
        }
        let fixture_op_186 = crate::windows_fixture_observation::step(186);
        let verification_receipt =
            serde_json::to_value(&execution.receipt).expect("verification receipt serializes");
        drop(fixture_op_186);
        let fixture_op_188 = crate::windows_fixture_observation::step(188);
        let attempt = super::super::persist_verification_attempt(
            &root,
            id,
            &[request],
            &execution.final_snapshot,
            &runtime,
            "execution_completed",
            None,
            Some(&verification_receipt),
        )
        .expect("persist immutable successful verification attempt");
        drop(fixture_op_188);
        let fixture_op_234 = crate::windows_fixture_observation::step(234);
        if gitlab {
            super::super::record_verification_with_attempt(
                &root,
                id,
                &verification_receipt,
                &runtime,
                &execution.final_snapshot,
                caller.as_ref(),
                &attempt,
            )
        } else {
            super::super::record_verification_with_runtime(
                &root,
                id,
                &verification_receipt,
                &runtime,
                &execution.final_snapshot,
            )
        }
        .expect("record synthetic verification");
        drop(fixture_op_234);
    };
    let verified_before_merge = verification_already_at_source
        || (gitlab && crate::verification_admission::verification_admission_host().is_none());
    if verified_before_merge {
        let fixture_op_189 = crate::windows_fixture_observation::step(189);
        record_fixture_verification();
        drop(fixture_op_189);
    }
    let h0 = commit(&root, "source PR head with resource Contract");

    let fixture_op_190 = crate::windows_fixture_observation::step(190);
    git(&root, &["checkout", "--quiet", base_branch]);
    drop(fixture_op_190);
    let fixture_op_191 = crate::windows_fixture_observation::step(191);
    git(
        &root,
        &[
            "merge",
            "--quiet",
            "--no-ff",
            branch,
            "-m",
            "synthetic source PR merge",
        ],
    );
    drop(fixture_op_191);
    let fixture_op_192 = crate::windows_fixture_observation::step(192);
    let m0 = git(&root, &["rev-parse", "HEAD"]);
    drop(fixture_op_192);
    let fixture_op_193 = crate::windows_fixture_observation::step(193);
    git(
        &root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "synthetic provider-base advancement",
        ],
    );
    drop(fixture_op_193);
    let provider_base = m0.clone();
    let fixture_op_194 = crate::windows_fixture_observation::step(194);
    let actual_base = git(&root, &["rev-parse", "HEAD"]);
    drop(fixture_op_194);
    let fixture_op_195 = crate::windows_fixture_observation::step(195);
    assert_ne!(provider_base, actual_base);
    drop(fixture_op_195);
    let fixture_op_196 = crate::windows_fixture_observation::step(196);
    assert!(super::is_ancestor(&root, &provider_base, &actual_base).unwrap());
    drop(fixture_op_196);
    let fixture_op_197 = crate::windows_fixture_observation::step(197);
    git(&root, &["checkout", "--quiet", branch]);
    drop(fixture_op_197);
    if !verified_before_merge {
        let fixture_op_198 = crate::windows_fixture_observation::step(198);
        record_fixture_verification();
        drop(fixture_op_198);
        let fixture_op_199 = crate::windows_fixture_observation::step(199);
        git(
            &root,
            &[
                "add",
                "--all",
                "--",
                &format!(".ai/evidence/{id}.verification-attempt.*"),
            ],
        );
        drop(fixture_op_199);
        let fixture_op_200 = crate::windows_fixture_observation::step(200);
        git(
            &root,
            &[
                "commit",
                "--quiet",
                "-m",
                "append immutable verification attempt",
            ],
        );
        drop(fixture_op_200);
    }
    let fixture_op_230 = crate::windows_fixture_observation::step(230);
    if gitlab {
        super::super::finish_work_item_with_caller(&root, id, &runtime, caller.as_ref())
    } else {
        super::super::finish_work_item_with_runtime(&root, id, &runtime)
    }
    .expect("finish synthetic lifecycle");
    drop(fixture_op_230);
    let finish = commit(&root, "finish verified synthetic Work Item");
    let fixture_op_231 = crate::windows_fixture_observation::step(231);
    if gitlab {
        super::super::archive_work_item_with_caller(&root, id, &runtime, caller.as_ref())
    } else {
        super::super::archive_work_item_with_runtime(&root, id, &runtime)
    }
    .expect("archive synthetic lifecycle");
    drop(fixture_op_231);
    let fixture_op_232 = crate::windows_fixture_observation::step(232);
    let archive_revision = commit(&root, "archive synthetic Work Item");
    drop(fixture_op_232);
    let fixture_op_201 = crate::windows_fixture_observation::step(201);
    let h1 = if projected {
        let fixture_op_202 = crate::windows_fixture_observation::step(202);
        let digest =
            super::archived_contract_digest_at_revision(&root, id, &archive_revision).unwrap();
        drop(fixture_op_202);
        let fixture_op_233 = crate::windows_fixture_observation::step(233);
        write_synthetic_layout_docs(&root, id, &digest, true);
        drop(fixture_op_233);
        commit(&root, "project archived documents")
    } else {
        archive_revision.clone()
    };
    drop(fixture_op_201);

    let fixture_op_204 = crate::windows_fixture_observation::step(204);
    git(&root, &["checkout", "--quiet", base_branch]);
    drop(fixture_op_204);
    let fixture_op_205 = crate::windows_fixture_observation::step(205);
    git(
        &root,
        &[
            "merge",
            "--quiet",
            "--no-ff",
            branch,
            "-m",
            "synthetic schema-v3 M1",
        ],
    );
    drop(fixture_op_205);
    let fixture_op_206 = crate::windows_fixture_observation::step(206);
    let m1 = git(&root, &["rev-parse", "HEAD"]);
    drop(fixture_op_206);
    let fixture_op_207 = crate::windows_fixture_observation::step(207);
    assert_eq!(
        git(&root, &["rev-list", "--parents", "-n", "1", &m1])
            .split_whitespace()
            .skip(1)
            .collect::<Vec<_>>(),
        vec![actual_base.as_str(), h1.as_str()],
        "the fixture M1 must bind its actual first parent and declared H1"
    );
    drop(fixture_op_207);
    let fixture_op_208 = crate::windows_fixture_observation::step(208);
    git(
        &root,
        &[
            "update-ref",
            &format!("refs/remotes/{base_remote}/{base_branch}"),
            &m1,
        ],
    );
    drop(fixture_op_208);
    let fixture_op_209 = crate::windows_fixture_observation::step(209);
    git(
        &root,
        &[
            "update-ref",
            &format!("refs/remotes/{base_remote}/{branch}"),
            &h1,
        ],
    );
    drop(fixture_op_209);
    let fixture_op_210 = crate::windows_fixture_observation::step(210);
    git(
        &root,
        &[
            "worktree",
            "add",
            "--quiet",
            worktree_path.to_str().unwrap(),
            branch,
        ],
    );
    drop(fixture_op_210);

    let repository_id = super::super::repository_id(&root).to_string();
    let fixture_op_211 = crate::windows_fixture_observation::step(211);
    let common_dir = super::git_common_dir(&root).expect("repository common dir");
    drop(fixture_op_211);
    let mut receipt = deleted_receipt(branch, &worktree_path, Path::new("unused"), &common_dir);
    let source_identity = ResourceFinalizationPullRequestIdentity {
        number: 9001,
        url: source_pr_url.into(),
        head_revision: h0.clone(),
        base_branch: base_branch.into(),
        base_remote: base_remote.into(),
        base_revision: base.clone(),
        merge_commit: Some(m0.clone()),
    };
    let fixture_op_212 = crate::windows_fixture_observation::step(212);
    let sync_identity = ResourceFinalizationPullRequestIdentity {
        number: 9002,
        url: sync_pr_url.into(),
        head_revision: h1.clone(),
        base_branch: base_branch.into(),
        base_remote: base_remote.into(),
        base_revision: if gitlab {
            actual_base
        } else {
            provider_base.clone()
        },
        merge_commit: Some(m1.clone()),
    };
    drop(fixture_op_212);
    receipt.schema_version = schema_version;
    receipt.provider = provider.into();
    receipt.work_item_id = id.into();
    receipt.repository_id = repository_id.clone();
    receipt.runtime_version = runtime.runtime_version.clone();
    receipt.runtime_digest = runtime.runtime_digest.clone();
    receipt.pull_request = source_identity.clone();
    receipt.branch = ResourceFinalizationBranchIdentity {
        name: branch.into(),
        remote: base_remote.into(),
        head_revision: h1.clone(),
    };
    receipt.worktree = ResourceFinalizationWorktreeIdentity {
        worktree_id: "synthetic-v3-tempdir-worktree".into(),
        path: worktree_path.display().to_string(),
        branch: branch.into(),
        head_revision: h1.clone(),
    };
    receipt.before = ResourceFinalizationState {
        pull_request: ResourceFinalizationPullRequestState::Merged,
        branch: ResourceFinalizationBranchState::Present,
        worktree: ResourceFinalizationWorktreeState::Clean,
    };
    receipt.after = receipt.before.clone();
    receipt.result.disposition = ResourceFinalizationDisposition::Retained;
    receipt.contract_digest = Some(
        super::archived_contract_digest(&root, id)
            .expect("archived Contract digest")
            .1,
    );
    let fixture_op_213 = crate::windows_fixture_observation::step(213);
    let (contract, _) = super::archived_contract_digest(&root, id).unwrap();
    drop(fixture_op_213);
    if uses_archived_binding {
        let fixture_op_214 = crate::windows_fixture_observation::step(214);
        assert!(contract.resource_context.is_none());
        drop(fixture_op_214);
        let fixture_op_215 = crate::windows_fixture_observation::step(215);
        assert_eq!(
            super::plan_resource_finalization_with_caller(
                &root,
                id,
                &context,
                &runtime,
                caller.as_ref(),
            )
            .expect("record the authorized archived target")["state"],
            "recorded"
        );
        drop(fixture_op_215);
    }
    receipt.contract_base_revision = Some(contract.base_revision.clone());
    receipt.resource_context = Some(context.clone());
    receipt.timestamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let fixture_op_216 = crate::windows_fixture_observation::step(216);
    let sync = receipt.post_merge_sync.as_mut().unwrap();
    drop(fixture_op_216);
    sync.lifecycle_layout = Some(cockpit_protocol::PostMergeLifecycleLayout::Separate);
    sync.documentation = Some(if projected {
        cockpit_protocol::PostMergeDocumentation::Projected
    } else {
        cockpit_protocol::PostMergeDocumentation::Absent
    });
    sync.source_pull_request = source_identity.clone();
    sync.sync_pull_request = sync_identity.clone();
    sync.finish_revision = finish;
    sync.archive_revision = archive_revision;
    sync.docs_revision = h1.clone();
    sync.current_main_revision = m1.clone();
    sync.remote_branch_ref = format!("refs/heads/{branch}");
    sync.remote_branch_state = PostMergeSyncRemoteBranchState::Present;
    sync.git_common_dir = common_dir.display().to_string();
    sync.worktree_git_dir = git(&worktree_path, &["rev-parse", "--absolute-git-dir"]);

    if gitlab {
        return (fixture, root, worktree_path, receipt, runtime);
    }

    let collect_time = (chrono::Utc::now() - chrono::Duration::seconds(10))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let imports = [
        (
            "source",
            source_identity.clone(),
            github_pull_request_body_for_repository(&source_identity, branch),
        ),
        (
            "sync",
            sync_identity.clone(),
            github_pull_request_body_for_repository(&sync_identity, branch),
        ),
    ];
    let mut digests = Vec::new();
    let mut observation_selectors = Vec::new();
    for (name, identity, raw) in imports {
        let evidence = DelegatedEvidence {
            provider: "github".into(),
            subject: identity.url.clone(),
            origin: github_pull_request_origin_for_repository(&identity),
            assurance: AssuranceLevel::ProviderVerified,
            collected_at: collect_time.clone(),
            digest: Digest::sha256_bytes(&raw),
            validity: EvidenceValidity::Valid,
            raw_evidence_ref: format!(".ai/evidence/external/{id}-{name}.json"),
        };
        let fixture_op_217 = crate::windows_fixture_observation::step(217);
        super::super::import_delegated_evidence(&root, id, &evidence, &raw, &runtime)
            .expect("import exact synthetic provider bytes");
        drop(fixture_op_217);
        if schema_version == 4 {
            observation_selectors.push(
                super::super::import_delegated_evidence_observation(
                    &root, id, &evidence, &raw, &runtime,
                )
                .expect("append exact synthetic provider observation")
                .selector,
            );
        }
        digests.push(evidence.digest);
    }
    let remote_ref = sync.remote_branch_ref.clone();
    let remote_raw = github_present_ref_body(&remote_ref, &h1);
    let remote_evidence = DelegatedEvidence {
        provider: "github".into(),
        subject: remote_ref.clone(),
        origin: format!(
            "https://api.github.com/repos/example/ai-cockpit-fixture/git/ref/heads/{branch}"
        ),
        assurance: AssuranceLevel::ProviderVerified,
        collected_at: collect_time,
        digest: Digest::sha256_bytes(&remote_raw),
        validity: EvidenceValidity::Valid,
        raw_evidence_ref: format!(".ai/evidence/external/{id}-remote.json"),
    };
    let fixture_op_218 = crate::windows_fixture_observation::step(218);
    super::super::import_delegated_evidence(&root, id, &remote_evidence, &remote_raw, &runtime)
        .expect("import exact synthetic remote-ref bytes");
    drop(fixture_op_218);
    if schema_version == 4 {
        let fixture_op_219 = crate::windows_fixture_observation::step(219);
        let remote = super::super::import_delegated_evidence_observation(
            &root,
            id,
            &remote_evidence,
            &remote_raw,
            &runtime,
        )
        .expect("append exact synthetic remote-ref observation");
        drop(fixture_op_219);
        sync.observation_selectors = Some(PostMergeSyncEvidenceObservationSelectors {
            source: observation_selectors[0].clone(),
            sync: observation_selectors[1].clone(),
            remote: remote.selector,
        });
    }
    sync.source_evidence_digest = digests[0].clone();
    sync.sync_evidence_digest = digests[1].clone();
    sync.remote_evidence_digest = remote_evidence.digest;
    let finalization_time = if schema_version == 4 {
        chrono::Utc::now()
    } else {
        chrono::Utc::now() + chrono::Duration::minutes(2)
    };
    receipt.timestamp = finalization_time.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true);

    let fixture_op_220 = crate::windows_fixture_observation::step(220);
    let (_, contract_digest) = super::archived_contract_digest(&root, id).unwrap();
    drop(fixture_op_220);
    let fixture_op_221 = crate::windows_fixture_observation::step(221);
    cockpit_protocol::validate_resource_finalization_receipt_for(
        &receipt,
        &repository_id,
        id,
        Some(&contract_digest),
        Some(&context),
    )
    .expect("the exact synthetic v3 receipt passes protocol validation");
    drop(fixture_op_221);
    let fixture_op_222 = crate::windows_fixture_observation::step(222);
    let receipt_path = fixture.path().join("retained-v3-resource-receipt.json");
    drop(fixture_op_222);
    let fixture_op_223 = crate::windows_fixture_observation::step(223);
    std::fs::write(&receipt_path, serde_json::to_vec_pretty(&receipt).unwrap()).unwrap();
    drop(fixture_op_223);
    if record_retained {
        let fixture_op_224 = crate::windows_fixture_observation::step(224);
        let result = super::record_resource_finalization(&root, id, &receipt_path, &runtime)
            .expect("the same v3 receipt passes the public repository recorder");
        drop(fixture_op_224);
        let fixture_op_225 = crate::windows_fixture_observation::step(225);
        assert_eq!(result["state"], "recorded");
        drop(fixture_op_225);
        let fixture_op_226 = crate::windows_fixture_observation::step(226);
        let recorded: serde_json::Value =
            super::read_json(&root.join(result["path"].as_str().unwrap()))
                .expect("public recorder persists the accepted receipt");
        drop(fixture_op_226);
        let fixture_op_228 = crate::windows_fixture_observation::step(228);
        assert_eq!(recorded, serde_json::to_value(&receipt).unwrap());
        drop(fixture_op_228);
        let fixture_op_229 = crate::windows_fixture_observation::step(229);
        assert_eq!(
            recorded["postMergeSync"]["syncPullRequest"]["baseRevision"], provider_base,
            "provider raw base remains distinct from the actual M1 first parent"
        );
        drop(fixture_op_229);
    }
    (fixture, root, worktree_path, receipt, runtime)
}

#[test]
fn github_v4_writer_binds_configured_project_and_exact_development_ref() {
    let _fixture_case = crate::windows_fixture_observation::case(38);
    for (remote, branch) in [("origin", "main"), ("upstream", "develop")] {
        github_v4_configured_target(remote, branch);
    }
}

fn github_v4_configured_target(remote: &str, branch: &str) {
    let (fixture, root, _, receipt, runtime) =
        post_merge_layout_fixture_for_base(4, false, false, false, true, (remote, branch));
    let id = &receipt.work_item_id;
    let context = receipt.resource_context.as_ref().unwrap();
    assert_eq!(
        (&*context.base_remote, &*context.base_branch),
        (remote, branch)
    );

    let input = fixture.path().join("configured-v4-resource-input.json");
    std::fs::write(&input, serde_json::to_vec(&receipt).unwrap()).unwrap();
    let decision = super::resource_finalization_decision_path(&root, id);
    let record = || super::record_resource_finalization(&root, id, &input, &runtime);
    let refused = || {
        let error = record().expect_err("incorrect configured remote/ref must be refused");
        assert!(
            error
                .to_string()
                .contains("one exact fetch project and tracking ref"),
            "{error}"
        );
        assert!(!decision.exists());
    };
    let good = "https://github.com/example/ai-cockpit-fixture";
    git(
        &root,
        &[
            "remote",
            "set-url",
            remote,
            "https://github.com/example/other-project",
        ],
    );
    refused();
    git(&root, &["remote", "set-url", remote, good]);
    git(
        &root,
        &["config", "--add", &format!("remote.{remote}.url"), good],
    );
    refused();
    git(
        &root,
        &[
            "config",
            "--replace-all",
            &format!("remote.{remote}.url"),
            good,
        ],
    );

    let target = &format!("refs/remotes/{remote}/{branch}");
    let tip = git(&root, &["rev-parse", target]);
    git(&root, &["update-ref", "-d", target]);
    git(
        &root,
        &[
            "update-ref",
            &format!("refs/remotes/foreign/{branch}"),
            &tip,
        ],
    );
    refused();
    git(
        &root,
        &["update-ref", target, &receipt.pull_request.base_revision],
    );
    refused();

    git(&root, &["update-ref", target, &tip]);
    git(
        &root,
        &[
            "config",
            "--replace-all",
            &format!("remote.{remote}.fetch"),
            &format!("+refs/heads/other:{target}"),
        ],
    );
    refused();
    git(
        &root,
        &[
            "config",
            "--replace-all",
            &format!("remote.{remote}.fetch"),
            &format!("+refs/heads/{branch}:{target}"),
        ],
    );
    assert_eq!(
        record().expect("the exact configured provider project and ref are valid")["state"],
        "recorded"
    );
    let recorded = std::fs::read(&decision).unwrap();

    git(
        &root,
        &[
            "remote",
            "set-url",
            remote,
            "https://github.com/example/other-project",
        ],
    );
    super::validate_post_merge_sync_repository_records(&root, &receipt)
        .expect("the previously recorded merge and delegated evidence remain verifiable");
    assert_eq!(std::fs::read(&decision).unwrap(), recorded);
}

#[test]
fn gitlab_v4_writer_uses_configured_upstream_develop_without_widening_authority() {
    let _fixture_case = crate::windows_fixture_observation::case(41);
    gitlab_finalization_with_verified_attempt_for_base(("upstream", "develop"));
}

#[test]
fn gitlab_finalization_requires_authorized_durable_evidence_at_the_work_item_writer() {
    let _fixture_case = crate::windows_fixture_observation::case(40);
    gitlab_finalization_with_verified_attempt();
}

#[test]
fn gitlab_finalization_recomputes_post_merge_signed_verification() {
    let _fixture_case = crate::windows_fixture_observation::case(39);
    use crate::verification_admission::{test_host, with_verification_admission_host};
    let host = test_host(gitlab_fixture_caller());
    with_verification_admission_host(host, gitlab_finalization_with_verified_attempt);
}

fn gitlab_finalization_with_verified_attempt() {
    let _fixture_step = crate::windows_fixture_observation::step(44);
    gitlab_finalization_with_verified_attempt_for_base(("origin", "main"));
}

fn gitlab_finalization_with_verified_attempt_for_base(base: (&str, &str)) {
    let _fixture_step = crate::windows_fixture_observation::step(45);
    use cockpit_protocol::{
        FinalizationEvidenceRequest,
        gitlab_finalization::{
            GitlabFinalizationMerge, GitlabFinalizationObservation, GitlabFinalizationObserver,
            GitlabFinalizationRefState, GitlabFinalizationVisibility,
        },
    };
    #[derive(Clone, Copy)]
    enum State {
        Present,
        Absent,
        Unknown,
        DifferentHead,
        WrongRef,
        WrongProject,
        WrongLanding,
        Hidden,
        Stale,
        Future,
    }
    struct Observer {
        calls: std::cell::Cell<usize>,
        state: std::cell::Cell<State>,
        branch: String,
        target_tip: String,
        park_binding: std::cell::RefCell<Option<(PathBuf, PathBuf)>>,
    }
    impl GitlabFinalizationObserver for Observer {
        fn observe_finalization(
            &self,
            request: FinalizationEvidenceRequest<'_>,
            source: &ResourceFinalizationPullRequestIdentity,
            sync: &ResourceFinalizationPullRequestIdentity,
        ) -> Option<GitlabFinalizationObservation> {
            self.calls.set(self.calls.get() + 1);
            assert_eq!(
                request.work_item_id,
                "WI-1080-resource-finalization-v3-tempdir"
            );
            assert!(!request.repository_id.is_empty());
            assert_ne!(request.authorization_digest, request.plan_digest);
            assert_ne!(request.contract_digest, request.plan_digest);
            if let Some((bound, parked)) = self.park_binding.borrow_mut().take() {
                std::fs::rename(bound, parked).unwrap();
            }
            if matches!(self.state.get(), State::Unknown) {
                return None;
            }
            let merge =
                |identity: &ResourceFinalizationPullRequestIdentity| GitlabFinalizationMerge {
                    url: identity.url.clone(),
                    project_id: 17,
                    source_project_id: 17,
                    iid: identity.number,
                    branch: self.branch.clone(),
                    target_branch: identity.base_branch.clone(),
                    reviewed_head: identity.head_revision.clone(),
                    landing_base: identity.base_revision.clone(),
                    landed_sha: identity.merge_commit.clone().unwrap(),
                    target_tip: self.target_tip.clone(),
                };
            let mut observation = GitlabFinalizationObservation {
                origin: "https://gitlab.example.invalid".into(),
                source: merge(source),
                synchronization: merge(sync),
                remote_project_id: 17,
                full_ref: format!("refs/heads/{}", self.branch),
                principal: "fixture-reader".into(),
                visibility: GitlabFinalizationVisibility::CompleteExactRef,
                observed_at_millis: chrono::Utc::now().timestamp_millis(),
                state: if matches!(self.state.get(), State::Present) {
                    GitlabFinalizationRefState::Present(sync.head_revision.clone())
                } else {
                    GitlabFinalizationRefState::ObservedAbsent
                },
            };
            match self.state.get() {
                State::Stale => observation.observed_at_millis -= 360_000,
                State::Future => observation.observed_at_millis += 360_000,
                State::Hidden => observation.visibility = GitlabFinalizationVisibility::Unverified,
                State::WrongRef => observation.full_ref = "refs/heads/unrelated".into(),
                State::WrongProject => observation.remote_project_id = 31,
                State::WrongLanding => observation.synchronization.landed_sha = "1".repeat(40),
                State::DifferentHead => {
                    observation.state =
                        GitlabFinalizationRefState::Present(source.head_revision.clone())
                }
                _ => {}
            }
            Some(observation)
        }
    }
    let (fixture, root, worktree, receipt, runtime) =
        post_merge_layout_fixture_for_base(4, false, true, true, false, base);
    let id = &receipt.work_item_id;
    let caller = gitlab_fixture_caller();
    let input = fixture.path().join("gitlab-resource-input.json");
    let observer = Observer {
        calls: std::cell::Cell::new(0),
        state: std::cell::Cell::new(State::Present),
        park_binding: std::cell::RefCell::new(None),
        branch: receipt.branch.name.clone(),
        target_tip: receipt
            .post_merge_sync
            .as_ref()
            .unwrap()
            .current_main_revision
            .clone(),
    };
    std::fs::write(&input, serde_json::to_vec(&receipt).unwrap()).unwrap();
    let record = |provided_caller, observed| {
        super::record_resource_finalization_with_gitlab_observer(
            &root,
            id,
            &input,
            &runtime,
            provided_caller,
            observed,
        )
    };
    assert!(record(None, Some(&observer)).is_err());
    let check_local_guidance =
        crate::verification_admission::verification_admission_host().is_none();
    let missing_host = record(Some(&caller), None).unwrap_err().to_string();
    assert!(
        missing_host.contains("authorized read-only host"),
        "{missing_host}"
    );
    assert_eq!(
        observer.calls.get(),
        0,
        "no authorized host means no observation"
    );
    if base != ("origin", "main") {
        git(
            &root,
            &[
                "remote",
                "set-url",
                base.0,
                "https://gitlab.example.invalid/team/foreign",
            ],
        );
        let error = record(Some(&caller), Some(&observer)).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("one exact fetch project and tracking ref"),
            "{error}"
        );
        assert_eq!(observer.calls.get(), 0);
        assert!(!super::resource_finalization_decision_path(&root, id).exists());
        assert!(
            super::super::list_delegated_evidence_observations(&root, id)
                .unwrap()
                .is_empty()
        );
        git(
            &root,
            &[
                "remote",
                "set-url",
                base.0,
                "https://gitlab.example.invalid/team/app",
            ],
        );
        let key = format!("remote.{}.fetch", base.0);
        let wrong = format!("+refs/heads/other:refs/remotes/{}/{}", base.0, base.1);
        git(&root, &["config", "--replace-all", &key, &wrong]);
        let error = record(Some(&caller), Some(&observer)).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("one exact fetch project and tracking ref"),
            "{error}"
        );
        assert_eq!(observer.calls.get(), 0);
        assert!(!super::resource_finalization_decision_path(&root, id).exists());
        assert!(
            super::super::list_delegated_evidence_observations(&root, id)
                .unwrap()
                .is_empty()
        );
        let normal = format!("+refs/heads/*:refs/remotes/{}/*", base.0);
        git(&root, &["config", "--replace-all", &key, &normal]);

        let binding = super::archived_resource_context_binding_path(&root, id);
        let parked = fixture
            .path()
            .join("temporarily-parked-resource-context.json");
        let original = std::fs::read(&binding).unwrap();
        observer
            .park_binding
            .replace(Some((binding.clone(), parked.clone())));
        let error = record(Some(&caller), Some(&observer)).unwrap_err();
        assert_eq!(observer.calls.get(), 1);
        assert!(
            error
                .to_string()
                .contains("archived resource context changed during observation"),
            "{error}"
        );
        assert!(!super::resource_finalization_decision_path(&root, id).exists());
        assert!(
            super::super::list_delegated_evidence_observations(&root, id)
                .unwrap()
                .is_empty()
        );
        assert!(!binding.exists());
        std::fs::rename(parked, &binding).unwrap();
        assert_eq!(std::fs::read(binding).unwrap(), original);
    }
    for state in [
        State::Unknown,
        State::WrongRef,
        State::WrongProject,
        State::WrongLanding,
        State::Hidden,
        State::Stale,
        State::Future,
    ] {
        observer.state.set(state);
        let failure = record(Some(&caller), Some(&observer))
            .unwrap_err()
            .to_string();
        if check_local_guidance && matches!(state, State::Unknown) {
            assert!(
                failure.contains("current authorization or provider observation is unverified"),
                "{failure}"
            );
            assert!(
                !failure.contains("requires an authorized read-only host"),
                "{failure}"
            );
        }
        assert!(!super::resource_finalization_decision_path(&root, id).exists());
        assert!(
            super::super::list_delegated_evidence_observations(&root, id)
                .unwrap()
                .is_empty()
        );
    }

    observer.state.set(State::Present);
    let retained = record(Some(&caller), Some(&observer)).expect("authorized Retained root");
    if check_local_guidance {
        let before = observer.calls.get();
        let retained_bytes = std::fs::read(root.join(retained["path"].as_str().unwrap())).unwrap();
        let projected = crate::read_work_item_outcome(
            &root,
            id,
            &runtime,
            "en",
            crate::OutcomeRenderView::Summary,
            None,
        )
        .expect("read-only Outcome for the locally validated Retained root");
        let finalization = projected.input.finalization;
        assert_eq!(finalization.state, "cleanup_pending");
        assert_eq!(finalization.disposition.as_deref(), Some("retained"));
        assert!(
            !finalization.reliable,
            "Retained must not count as verified cleanup"
        );
        let next = finalization
            .next_action
            .expect("Retained has actionable guidance");
        assert_eq!(
            next.id,
            cockpit_protocol::FinalizationActionId::InspectCurrentObservation
        );
        assert_eq!(
            next.authorization,
            cockpit_protocol::FinalizationAuthorization::ProviderRequired
        );
        assert_eq!(
            next.safety,
            cockpit_protocol::FinalizationSafety::ObserveOnly
        );
        assert!(
            next.argv.is_none(),
            "don't advertise a local verify command that cannot advance"
        );
        assert!(
            projected
                .human_handoff
                .contains("host availability is unconfirmed"),
            "{}",
            projected.human_handoff
        );
        assert!(
            projected.human_handoff.contains("do not delete or close"),
            "{}",
            projected.human_handoff
        );

        assert!(
            next.evidence_refs
                .iter()
                .any(|path| path.ends_with(".finalize.json"))
        );
        assert!(
            next.evidence_refs
                .iter()
                .any(|digest| digest.starts_with("receiptDigest:sha256:"))
        );
        let unchanged = std::fs::read(root.join(retained["path"].as_str().unwrap())).unwrap();
        assert_eq!(unchanged, retained_bytes);
        assert_eq!(
            observer.calls.get(),
            before,
            "local Outcome never calls the provider"
        );
        let failed_verify =
            super::verify_resource_finalization_with_caller(&root, id, &runtime, Some(&caller))
                .unwrap_err();
        assert!(
            matches!(
                failed_verify,
                super::ObserverError::FinalizationObservation {
                    code: cockpit_protocol::FinalizationErrorCode::CleanupPending,
                    ..
                }
            ),
            "{failed_verify}"
        );
    }
    let canonical = root.canonicalize().unwrap();
    git(
        &canonical,
        &[
            "config",
            &format!("remote.{}.url", base.0),
            "https://gitlab.example.invalid/team/app.git",
        ],
    );
    let git_repository = cockpit_git::GitRepository::discover(&canonical).unwrap();
    let resolve = |request_caller: Option<&cockpit_protocol::TaskAuthorizationCaller>| {
        super::cleanup_observation::bind_retained_cleanup_observation(
            &canonical,
            id,
            &runtime,
            request_caller,
            &git_repository,
        )
    };
    let rejected = resolve(None)
        .err()
        .expect("old Work Item requires its exact caller");
    assert!(
        rejected
            .to_string()
            .contains("task_authorization_caller_required")
    );
    let mut wrong = caller.clone();
    wrong.actor = "agent:different-work-item".into();
    let rejected = resolve(Some(&wrong))
        .err()
        .expect("new caller may not inherit old authority");
    assert!(
        rejected
            .to_string()
            .contains("task_authorization_caller_mismatch")
    );
    let exact = resolve(Some(&caller))
        .unwrap()
        .expect("verified previous caller may read the same bound project");
    assert_eq!(
        exact.subject.full_ref,
        format!("refs/heads/{}", receipt.branch.name)
    );
    assert_eq!(retained["state"], "recorded");
    let path = root.join(retained["path"].as_str().unwrap());
    let predecessor = super::read_resource_finalization_receipt(&path).unwrap();
    let mut cleaned = predecessor.clone();
    cleaned.before = predecessor.after.clone();
    cleaned.after.branch = ResourceFinalizationBranchState::Deleted;
    cleaned.after.worktree = ResourceFinalizationWorktreeState::Removed;
    cleaned.result.disposition = ResourceFinalizationDisposition::Deleted;
    cleaned
        .post_merge_sync
        .as_mut()
        .unwrap()
        .remote_branch_state = PostMergeSyncRemoteBranchState::ObservedAbsent;
    let transition = ResourceFinalizationTransitionReceipt {
        schema_version: 1,
        transition_id: "gitlab-fixture-cleanup".into(),
        sequence: 1,
        predecessor_receipt_digest: cockpit_protocol::digest_json(
            &serde_json::to_value(&predecessor).unwrap(),
        )
        .unwrap(),
        governance_append_revision: None,
        receipt: cleaned,
    };
    std::fs::write(&input, serde_json::to_vec(&transition).unwrap()).unwrap();
    observer.state.set(State::Absent);
    assert!(
        record(Some(&caller), Some(&observer)).is_err(),
        "clean local resources remain"
    );
    git(&root, &["worktree", "remove", worktree.to_str().unwrap()]);
    git(&root, &["branch", "-D", &receipt.branch.name]);

    for state in [State::Present, State::DifferentHead, State::Unknown] {
        observer.state.set(state);
        assert!(record(Some(&caller), Some(&observer)).is_err());
    }
    let retained_time = chrono::DateTime::parse_from_rfc3339(&predecessor.timestamp)
        .unwrap()
        .timestamp();
    let remaining_millis = 1001 - chrono::Utc::now().timestamp_millis().rem_euclid(1000);
    if chrono::Utc::now().timestamp() <= retained_time {
        std::thread::sleep(std::time::Duration::from_millis(remaining_millis as u64));
    }
    observer.state.set(State::Absent);
    let terminal =
        record(Some(&caller), Some(&observer)).expect("verified absence in authorized transition");
    assert_eq!(terminal["state"], "appended");
    let persisted = super::read_json(&root.join(terminal["path"].as_str().unwrap())).unwrap();
    assert_eq!(
        persisted["receipt"]["postMergeSync"]["remoteBranchState"],
        "observed_absent"
    );
    let (head, _, _, sequence) = super::resolve_resource_finalization_head(&root, id).unwrap();
    assert_eq!(sequence, 1);
    assert_eq!(
        head.result.disposition,
        ResourceFinalizationDisposition::Deleted
    );
    let verified =
        super::verify_resource_finalization_with_caller(&root, id, &runtime, Some(&caller))
            .expect("standard Work Item finalize-verify reopens the durable evidence");
    assert_eq!(verified["state"], "verified");
    assert_eq!(
        verified["receipt"]["postMergeSync"]["remoteBranchState"],
        "observed_absent"
    );

    if crate::verification_admission::verification_admission_host().is_some() {
        let readonly_again =
            super::verify_resource_finalization_with_caller(&root, id, &runtime, Some(&caller))
                .expect("read-only revalidation is repeatable");
        assert_eq!(readonly_again["headDigest"], verified["headDigest"]);
        let missing_trust = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    super::verify_resource_finalization_with_caller(
                        &root,
                        id,
                        &runtime,
                        Some(&caller),
                    )
                    .unwrap_err()
                    .to_string()
                })
                .join()
                .unwrap()
        });
        assert!(
            missing_trust.contains("trusted historical verifier is unavailable"),
            "{missing_trust}"
        );
        assert!(
            crate::work_item_status_snapshot_with_runtime(&root, id, &runtime)
                .expect("status projection rechecks historical evidence")
                .safe_actions
                .iter()
                .any(|action| action == "close")
        );
    }
    assert!(
        record(Some(&caller), Some(&observer)).is_err(),
        "cannot replay terminal cleanup"
    );
    if crate::verification_admission::verification_admission_host().is_some() {
        let decision = cockpit_protocol::HumanDecision {
            decision: "approved".into(),
            actor: "fixture-owner".into(),
            authority_source: "isolated-test".into(),
            reason: "close verified synthetic Work Item".into(),
            evidence_refs: Vec::new(),
            policy_refs: Vec::new(),
            decided_at: chrono::Utc::now().to_rfc3339(),
            resume_condition: None,
        };
        let closed = crate::close_work_item_with_structured_decision_and_runtime(
            &root, id, &decision, &runtime,
        )
        .expect("standard Work Item close checks the signed historical admission");
        assert_eq!(closed.state, "closed");
        use crate::verification_admission::{VerificationAdmissionHost, VerificationTrust};

        struct OfflineTrust(String, VerificationTrust);

        impl VerificationAdmissionHost for OfflineTrust {
            fn trust(&self, repository_id: &str, issuer: &str) -> Option<VerificationTrust> {
                (repository_id == self.0 && issuer == self.1.issuer).then(|| self.1.clone())
            }
        }

        let trust = crate::verification_admission::verification_admission_host()
            .unwrap()
            .trust(&receipt.repository_id, "test-verification-host")
            .unwrap();
        crate::verification_admission::with_verification_admission_host(
            std::sync::Arc::new(OfflineTrust(receipt.repository_id.clone(), trust)),
            || {
                assert!(crate::promotion_selection::fixture_proves_resource_closure(
                    &root,
                    id,
                    receipt.resource_context.as_ref().unwrap(),
                ));
            },
        );
    }
}

#[test]
fn record_resource_finalization_accepts_tempdir_bound_schema_v3_history() {
    let _fixture_case = crate::windows_fixture_observation::case(42);
    let _fixture = recorded_post_merge_layout_fixture(3);
}

fn write_synthetic_layout_docs(root: &Path, id: &str, archive_digest: &Digest, projected: bool) {
    let old_digest = Digest::sha256_bytes(b"active contract digest");
    if !projected {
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
            format!("| Work Item | Status | Evidence |\n| --- | --- | --- |\n| {id} | {status} | {before_evidence} |\n| WI-8888 | Unrelated | unchanged |\n"),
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
    } else {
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
                .find(|line| line.starts_with(&format!("| {id} |")))
                .expect("target fixture row exists");
            let new_row = format!("| {id} | {status} | {new_evidence} |");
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
            let row = format!("| {id} | {status} | ");
            assert!(std::fs::read_to_string(parity).unwrap().contains(&row));
        }
    }
}

#[test]
fn schema_v3_separate_projected_accepts_complete_lifecycle() {
    let _fixture_case = crate::windows_fixture_observation::case(50);
    let (_fixture, root, _worktree, receipt, _runtime) =
        recorded_post_merge_layout_fixture_with_docs(3, true);
    let sync = receipt.post_merge_sync.as_ref().unwrap();
    assert_eq!(
        sync.documentation,
        Some(cockpit_protocol::PostMergeDocumentation::Projected)
    );
    super::validate_post_merge_layout_stages(&root, &receipt.work_item_id, sync)
        .expect("complete Separate+Projected lifecycle");
}

#[test]
fn schema_v3_delegated_provider_base_mismatch_is_rejected_from_raw_bytes() {
    let _fixture_case = crate::windows_fixture_observation::case(46);
    let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
    let mut sync = receipt.post_merge_sync.as_ref().unwrap().clone();
    super::validate_post_merge_sync_delegated_evidence(&root, &receipt, &sync)
        .expect("the unmodified recorded receipt and raw provider bytes are valid");
    let original_provider_base = sync.sync_pull_request.base_revision.clone();
    let tampered_base = sync.sync_pull_request.head_revision.clone();
    assert_ne!(original_provider_base, tampered_base);
    sync.sync_pull_request.base_revision = tampered_base;

    let error = super::validate_post_merge_sync_delegated_evidence(&root, &receipt, &sync)
        .expect_err("the imported provider bytes still bind the original base revision");
    assert!(
        format!("{error:?}").contains(
            "delegated GitHub PR response does not prove the exact merged PR, head, base, and merge commit"
        ),
        "a receipt cannot replace the base reported by unchanged raw provider bytes: {error:?}"
    );
}

#[test]
fn schema_v3_layout_rejects_wrong_m1_parent_bindings_and_tampered_tree() {
    let _fixture_case = crate::windows_fixture_observation::case(48);
    let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
    let root = root.as_path();
    let id = receipt.work_item_id.as_str();
    let baseline = receipt.post_merge_sync.as_ref().unwrap();
    super::validate_post_merge_layout_stages(root, id, baseline)
        .expect("the recorded fixture passes the complete layout validator before mutations");
    let m1 = baseline.sync_pull_request.merge_commit.as_deref().unwrap();
    let m1_tree = git(root, &["rev-parse", &format!("{m1}^{{tree}}")]);
    let parents = git(root, &["rev-list", "--parents", "-n", "1", m1])
        .split_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let actual_base = parents[0].as_str();
    let sync_head = parents[1].as_str();

    for (case, wrong_parents, expected) in [
        ("one parent", vec![actual_base], "exactly two parents"),
        (
            "extra parent",
            vec![
                actual_base,
                sync_head,
                baseline.source_pull_request.head_revision.as_str(),
            ],
            "exactly two parents",
        ),
        (
            "wrong parent order",
            vec![sync_head, actual_base],
            "second parent does not match",
        ),
        (
            "wrong reviewed PR head",
            vec![
                actual_base,
                baseline.source_pull_request.head_revision.as_str(),
            ],
            "second parent does not match",
        ),
    ] {
        let candidate = commit_tree_with_parents(
            root,
            &m1_tree,
            &wrong_parents,
            &format!("synthetic {case} M1"),
        );
        let mut sync = baseline.clone();
        sync.sync_pull_request.merge_commit = Some(candidate.clone());
        sync.current_main_revision = candidate.clone();
        git(
            root,
            &["update-ref", "refs/remotes/origin/main", &candidate],
        );
        let error = super::validate_post_merge_layout_stages(root, id, &sync).unwrap_err();
        assert!(
            format!("{error:?}").contains(expected),
            "must reject {case} at the complete layout boundary, got {error:?}"
        );
    }

    let provider_base = baseline.sync_pull_request.base_revision.as_str();
    let provider_base_tree = git(root, &["rev-parse", &format!("{provider_base}^{{tree}}")]);
    let sibling_base = commit_tree_with_parents(
        root,
        &provider_base_tree,
        &[provider_base],
        "synthetic sibling provider base",
    );
    let mut non_ancestor = baseline.clone();
    non_ancestor.sync_pull_request.base_revision = sibling_base;
    let error = super::validate_post_merge_layout_stages(root, id, &non_ancestor).unwrap_err();
    assert!(
        format!("{error:?}").contains("not an ancestor of the actual merge first parent"),
        "provider base must be an ancestor of the M1 first parent, got {error:?}"
    );

    let clean_fork_tree = git(
        root,
        &["merge-tree", "--write-tree", actual_base, sync_head],
    );
    let forked_base = commit_tree_with_parents(
        root,
        clean_fork_tree.lines().next().unwrap(),
        &[actual_base, sync_head],
        "synthetic actual base already containing the sync head",
    );
    let forked_m1 = commit_tree_with_parents(
        root,
        &m1_tree,
        &[&forked_base, sync_head],
        "synthetic M1 whose first parent already contains H1",
    );
    let mut collapsed_fork = baseline.clone();
    collapsed_fork.sync_pull_request.merge_commit = Some(forked_m1.clone());
    collapsed_fork.current_main_revision = forked_m1.clone();
    git(
        root,
        &["update-ref", "refs/remotes/origin/main", &forked_m1],
    );
    let error = super::validate_post_merge_layout_stages(root, id, &collapsed_fork).unwrap_err();
    assert!(
        format!("{error:?}")
            .contains("actual sync base must preserve the original source-head fork"),
        "M1 first parent must preserve the source-head fork, got {error:?}"
    );
    git(root, &["checkout", "--quiet", "--detach", m1]);
    std::fs::write(root.join("unreviewed-m1-content.txt"), "unreviewed\n").unwrap();
    git(root, &["add", "unreviewed-m1-content.txt"]);
    let tampered_tree = git(root, &["write-tree"]);
    git(root, &["reset", "--hard", m1]);
    let _ = std::fs::remove_file(root.join("unreviewed-m1-content.txt"));
    let tampered_m1 = commit_tree_with_parents(
        root,
        &tampered_tree,
        &[actual_base, sync_head],
        "synthetic M1 with unreviewed tree content",
    );
    let mut tampered = baseline.clone();
    tampered.sync_pull_request.merge_commit = Some(tampered_m1.clone());
    tampered.current_main_revision = tampered_m1.clone();
    git(
        root,
        &["update-ref", "refs/remotes/origin/main", &tampered_m1],
    );
    let error = super::validate_post_merge_layout_stages(root, id, &tampered).unwrap_err();
    assert!(
        format!("{error:?}").contains("actual merge tree contains unproven content"),
        "M1 tree must equal the clean merge of its reviewed parents, got {error:?}"
    );
}

#[test]
fn schema_v3_absent_docs_rejects_page_at_actual_m1_first_parent() {
    let _fixture_case = crate::windows_fixture_observation::case(43);
    let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
    let root = root.as_path();
    let id = receipt.work_item_id.as_str();
    let mut sync = receipt.post_merge_sync.as_ref().unwrap().clone();
    super::validate_post_merge_layout_stages(root, id, &sync)
        .expect("the recorded fixture passes the complete layout validator before mutation");
    let m1 = sync.sync_pull_request.merge_commit.as_deref().unwrap();
    let parents = git(root, &["rev-list", "--parents", "-n", "1", m1])
        .split_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let actual_base = parents[0].as_str();
    let sync_head = parents[1].as_str();

    git(root, &["checkout", "--quiet", "--detach", actual_base]);
    let page = root.join(format!("docs/work-items/{id}.md"));
    std::fs::create_dir_all(page.parent().unwrap()).unwrap();
    std::fs::write(&page, "unexpected page at the actual M1 first parent\n").unwrap();
    git(root, &["add", &format!("docs/work-items/{id}.md")]);
    let actual_base_with_page = commit(root, "synthetic page at actual M1 first parent");
    assert!(
        super::is_ancestor(
            root,
            &sync.sync_pull_request.base_revision,
            &actual_base_with_page
        )
        .unwrap()
    );

    let merged_tree = git(
        root,
        &[
            "merge-tree",
            "--write-tree",
            &actual_base_with_page,
            sync_head,
        ],
    );
    let m1_with_page = commit_tree_with_parents(
        root,
        merged_tree.lines().next().unwrap(),
        &[&actual_base_with_page, sync_head],
        "synthetic clean M1 with page at actual first parent",
    );
    sync.sync_pull_request.merge_commit = Some(m1_with_page.clone());
    sync.current_main_revision = m1_with_page.clone();
    git(
        root,
        &["update-ref", "refs/remotes/origin/main", &m1_with_page],
    );
    let error = super::validate_post_merge_layout_stages(root, id, &sync).unwrap_err();
    assert!(
        format!("{error:?}").contains("absent projection has an existing Work Item page"),
        "absent documentation must inspect the actual M1 first parent, got {error:?}"
    );
}

#[test]
fn schema_v3_combined_absent_accepts_self_contained_lifecycle() {
    let _fixture_case = crate::windows_fixture_observation::case(44);
    let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
    let mut sync = receipt.post_merge_sync.as_ref().unwrap().clone();
    let finish_parent = git(&root, &["rev-parse", &format!("{}^", sync.finish_revision)]);
    let archive_tree = git(
        &root,
        &["rev-parse", &format!("{}^{{tree}}", sync.archive_revision)],
    );
    let combined = commit_tree_with_parents(
        &root,
        &archive_tree,
        &[&finish_parent],
        "synthetic combined finish and archive",
    );
    let actual_base = git(
        &root,
        &["rev-parse", &format!("{}^1", sync.current_main_revision)],
    );
    let merged_tree = git(
        &root,
        &["merge-tree", "--write-tree", &actual_base, &combined],
    );
    let merged = commit_tree_with_parents(
        &root,
        merged_tree.lines().next().unwrap(),
        &[&actual_base, &combined],
        "synthetic combined M1",
    );
    sync.lifecycle_layout = Some(cockpit_protocol::PostMergeLifecycleLayout::Combined);
    sync.finish_revision = combined.clone();
    sync.archive_revision = combined.clone();
    sync.docs_revision = combined.clone();
    sync.sync_pull_request.head_revision = combined;
    sync.sync_pull_request.merge_commit = Some(merged.clone());
    sync.current_main_revision = merged.clone();
    git(&root, &["update-ref", "refs/remotes/origin/main", &merged]);
    assert_eq!(
        sync.documentation,
        Some(cockpit_protocol::PostMergeDocumentation::Absent)
    );
    super::validate_post_merge_layout_stages(&root, &receipt.work_item_id, &sync)
        .expect("combined+absent must pass the complete production layout validator");
}

#[test]
fn schema_v3_combined_finish_semantics_rejects_resealed_artifacts() {
    let _fixture_case = crate::windows_fixture_observation::case(45);
    let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
    let id = &receipt.work_item_id;
    let sync = receipt.post_merge_sync.as_ref().unwrap();
    let parent = git(&root, &["rev-parse", &format!("{}^", sync.finish_revision)]);
    let archive = format!(".ai/work-items/archive/{id}");
    let tree = git(
        &root,
        &["rev-parse", &format!("{}^{{tree}}", sync.archive_revision)],
    );
    let baseline =
        commit_tree_with_parents(&root, &tree, &[&parent], "synthetic combined baseline");
    super::validate_layout_finish_semantics(&root, id, &parent, &baseline, &baseline, true)
        .expect("combined finish semantic baseline must pass before mutation");
    for case in [
        "summary",
        "events",
        "report",
        "outcome",
        "verification",
        "runtime",
    ] {
        git(&root, &["read-tree", "--reset", "-u", &baseline]);
        let (path, key) = match case {
            "summary" => (format!("{archive}.summary.json"), Some("summaryDigest")),
            "events" => (format!("{archive}.events.jsonl"), Some("eventsDigest")),
            "report" => (
                format!("{archive}.task-report.json"),
                Some("taskReportDigest"),
            ),
            "outcome" => (format!("{archive}.outcome.json"), Some("outcomeDigest")),
            _ => (format!(".ai/evidence/{id}.verification.json"), None),
        };
        let file = root.join(&path);
        if case == "events" {
            let mut bytes = std::fs::read(&file).unwrap();
            bytes.extend_from_slice(b"{\"forged\":true}\n");
            std::fs::write(&file, bytes).unwrap();
        } else {
            let mut value: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            match case {
                "summary" => value["checkpointCount"] = 2.into(),
                "report" => value["sections"]["outcomeSummary"][0]["text"] = "forged report".into(),
                "outcome" => value["acceptanceResults"][0] = "forged acceptance".into(),
                "verification" => value["passed"] = false.into(),
                _ => {
                    value["runtimeDigest"] =
                        Digest::sha256_bytes(b"forged runtime").to_string().into()
                }
            }
            std::fs::write(&file, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
        }
        git(&root, &["add", "-f", "--", &path]);
        if let Some(key) = key {
            let path = format!("{archive}.archive.json");
            let mut manifest: serde_json::Value =
                serde_json::from_slice(&std::fs::read(root.join(&path)).unwrap()).unwrap();
            manifest["files"][key] = Digest::sha256_bytes(&std::fs::read(&file).unwrap())
                .to_string()
                .into();
            std::fs::write(
                root.join(&path),
                serde_json::to_vec_pretty(&manifest).unwrap(),
            )
            .unwrap();
            git(&root, &["add", "-f", "--", &path]);
        }
        let tree = git(&root, &["write-tree"]);
        let candidate = commit_tree_with_parents(
            &root,
            &tree,
            &[&parent],
            "synthetic resealed combined finish",
        );
        let error = super::validate_layout_finish_semantics(
            &root, id, &parent, &candidate, &candidate, true,
        )
        .expect_err("resealing cannot authorize forged finish semantics");
        assert!(
            !format!("{error:?}").contains("stage commit changed paths"),
            "{case} must reach finish semantics: {error:?}"
        );
    }
}

#[test]
fn schema_v3_same_green_finish_requires_valid_material() {
    let _fixture_case = crate::windows_fixture_observation::case(49);
    let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
    let id = &receipt.work_item_id;
    let sync = receipt.post_merge_sync.as_ref().unwrap();
    let original_parent = git(&root, &["rev-parse", &format!("{}^", sync.finish_revision)]);
    let active = format!(".ai/work-items/active/{id}.summary.json");
    let observed = super::git_json(
        &root,
        &sync.archive_revision,
        &format!(".ai/work-items/archive/{id}.summary.json"),
    )
    .unwrap();
    for case in ["valid", "missing", "invalid"] {
        git(&root, &["read-tree", "--reset", "-u", &original_parent]);
        let mut summary = super::git_json(&root, &original_parent, &active).unwrap();
        for key in ["preflightState", "preflightDecisionDigest", "preflightAt"] {
            summary[key] = observed[key].clone();
        }
        let material_path = format!(".ai/evidence/material-inspection-review/{id}/synthetic.json");
        if case != "valid" {
            summary["materialReviewReceipt"] = serde_json::json!({
                "path": material_path,
                "digest": Digest::sha256_bytes(b"synthetic invalid material").to_string()
            });
        }
        std::fs::write(
            root.join(&active),
            serde_json::to_vec_pretty(&summary).unwrap(),
        )
        .unwrap();
        git(&root, &["add", "-f", "--", &active]);
        if case == "invalid" {
            let path = root.join(&material_path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, b"{\"rationale\":\"invalid synthetic sidecar\"}").unwrap();
            git(&root, &["add", "-f", "--", &material_path]);
        }
        let parent_tree = git(&root, &["write-tree"]);
        let parent = commit_tree_with_parents(
            &root,
            &parent_tree,
            &[&original_parent],
            "synthetic unchanged-green preflight",
        );
        let tree = git(
            &root,
            &["rev-parse", &format!("{}^{{tree}}", sync.archive_revision)],
        );
        let combined = commit_tree_with_parents(
            &root,
            &tree,
            &[&parent],
            "synthetic combined material check",
        );
        let result =
            super::validate_layout_finish_semantics(&root, id, &parent, &combined, &combined, true);
        if case == "valid" {
            result.expect("same green valid material baseline");
        } else {
            let error = result.expect_err("same green must not bypass invalid material");
            assert!(
                error
                    .to_string()
                    .contains("material_review_receipt_invalid"),
                "unexpected {case} failure: {error}"
            );
            let checkout = super::materialize_git_revision(&root, &parent).unwrap();
            let isolated = &checkout.repository;
            let contract = crate::read_contract(
                &isolated.join(format!(".ai/work-items/active/{id}.contract.json")),
            )
            .unwrap();
            let projection = crate::material_review::material_review_gate_projection(
                isolated,
                &contract,
                &isolated.join(&active),
            )
            .unwrap();
            assert!(
                projection
                    .effective_unknowns
                    .iter()
                    .any(|code| code == "material_review_receipt_invalid"),
                "{case} must be rejected specifically for material receipt: {:?}",
                projection.effective_unknowns
            );
        }
    }
}

#[test]
fn schema_v3_layout_rejects_resealed_archive_tamper_foreign_paths_and_attempt_loss() {
    let _fixture_case = crate::windows_fixture_observation::case(47);
    let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
    let root = root.as_path();
    let id = receipt.work_item_id.as_str();
    let baseline = receipt.post_merge_sync.as_ref().unwrap();
    super::validate_post_merge_layout_stages(root, id, baseline)
        .expect("the recorded fixture passes the complete layout validator before stage mutations");
    let original_head = baseline.sync_pull_request.head_revision.as_str();
    let finish = baseline.finish_revision.as_str();
    let current_m1 = baseline.sync_pull_request.merge_commit.as_deref().unwrap();
    let parents = git(root, &["rev-list", "--parents", "-n", "1", current_m1])
        .split_whitespace()
        .skip(1)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let actual_base = parents[0].as_str();
    let attempt_prefix = format!(".ai/evidence/{id}.verification-attempt.");
    let attempt = git(
        root,
        &[
            "ls-tree",
            "-r",
            "--name-only",
            original_head,
            ".ai/evidence",
        ],
    )
    .lines()
    .find(|path| path.starts_with(&attempt_prefix))
    .expect("fixture contains an immutable verification attempt")
    .to_owned();
    let archive_prefix = format!(".ai/work-items/archive/{id}");

    for case in [
        "source",
        "foreign_archive_path",
        "unknown_artifact",
        "contract",
        "summary",
        "events",
        "report",
        "outcome",
        "deleted_attempt",
        "changed_attempt",
        "verification",
        "runtime_rebinding",
    ] {
        git(root, &["checkout", "--quiet", "--detach", original_head]);
        git(root, &["read-tree", "--reset", "-u", original_head]);
        let path = match case {
            "source" => "seed.txt".to_owned(),
            "foreign_archive_path" => ".ai/work-items/archive/WI-FOREIGN.summary.json".to_owned(),
            "unknown_artifact" => format!("{archive_prefix}.unknown.json"),
            "contract" => format!("{archive_prefix}.contract.json"),
            "summary" => format!("{archive_prefix}.summary.json"),
            "events" => format!("{archive_prefix}.events.jsonl"),
            "report" => format!("{archive_prefix}.task-report.json"),
            "outcome" => format!("{archive_prefix}.outcome.json"),
            "deleted_attempt" | "changed_attempt" => attempt.clone(),
            _ => format!(".ai/evidence/{id}.verification.json"),
        };
        let absolute = root.join(&path);
        if case == "deleted_attempt" {
            std::fs::remove_file(&absolute).unwrap();
        } else if case == "events" {
            let mut bytes = std::fs::read(&absolute).unwrap();
            bytes.extend_from_slice(b"{\"forged\":true}\n");
            std::fs::write(&absolute, bytes).unwrap();
        } else if matches!(case, "source" | "foreign_archive_path" | "unknown_artifact") {
            std::fs::write(&absolute, "unreviewed content\n").unwrap();
        } else {
            let mut value: serde_json::Value =
                serde_json::from_slice(&std::fs::read(&absolute).unwrap()).unwrap();
            match case {
                "contract" => value["goal"] = "forged Contract goal".into(),
                "summary" => value["checkpointCount"] = 2.into(),
                "report" => value["sections"]["outcomeSummary"][0]["text"] = "forged report".into(),
                "outcome" => value["acceptanceResults"][0] = "forged acceptance".into(),
                "verification" => value["passed"] = false.into(),
                _ => {
                    value["runtimeDigest"] =
                        Digest::sha256_bytes(b"forged runtime").to_string().into()
                }
            }
            std::fs::write(&absolute, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
        }
        git(root, &["add", "-f", "--", &path]);
        let digest_key = match case {
            "contract" => Some("contractDigest"),
            "summary" => Some("summaryDigest"),
            "events" => Some("eventsDigest"),
            "report" => Some("taskReportDigest"),
            "outcome" => Some("outcomeDigest"),
            _ => None,
        };
        if let Some(key) = digest_key {
            let manifest_path = format!("{archive_prefix}.archive.json");
            let mut manifest: serde_json::Value =
                serde_json::from_slice(&std::fs::read(root.join(&manifest_path)).unwrap()).unwrap();
            manifest["files"][key] = Digest::sha256_bytes(&std::fs::read(&absolute).unwrap())
                .to_string()
                .into();
            std::fs::write(
                root.join(&manifest_path),
                serde_json::to_vec_pretty(&manifest).unwrap(),
            )
            .unwrap();
            git(root, &["add", "-f", "--", &manifest_path]);
        }
        let tree = git(root, &["write-tree"]);
        let archive_head =
            commit_tree_with_parents(root, &tree, &[finish], &format!("tampered archive {case}"));
        let merged_tree = git(
            root,
            &["merge-tree", "--write-tree", actual_base, &archive_head],
        );
        let m1 = commit_tree_with_parents(
            root,
            merged_tree.lines().next().unwrap(),
            &[actual_base, &archive_head],
            &format!("synthetic M1 after {case}"),
        );
        let mut sync = baseline.clone();
        sync.sync_pull_request.head_revision = archive_head.clone();
        sync.sync_pull_request.merge_commit = Some(m1.clone());
        sync.archive_revision = archive_head.clone();
        sync.docs_revision = archive_head;
        sync.current_main_revision = m1.clone();
        git(root, &["update-ref", "refs/remotes/origin/main", &m1]);

        let error = super::validate_post_merge_layout_stages(root, id, &sync).unwrap_err();
        let expected = match case {
            "summary" | "events" | "report" | "outcome" => "exact normalized finish-stage artifact",
            "contract" => "immutable artifact changed",
            "deleted_attempt" => "required final blob is missing",
            "changed_attempt" => "immutable historical blob changed after its stage",
            _ => "stage commit changed paths outside its exact approved set",
        };
        assert!(
            format!("{error:?}").contains(expected),
            "must reject {case} through the complete layout validator, got {error:?}"
        );
    }
}

#[test]
fn schema_v4_rejects_source_sync_observation_selector_role_swap() {
    let _fixture_case = crate::windows_fixture_observation::case(52);
    let (_fixture, root, _worktree, mut receipt, _runtime) = recorded_post_merge_layout_fixture(4);
    let sync = receipt.post_merge_sync.as_mut().unwrap();
    let selectors = sync.observation_selectors.as_mut().unwrap();
    std::mem::swap(&mut selectors.source, &mut selectors.sync);
    assert_ne!(sync.source_evidence_digest, sync.sync_evidence_digest);
    let result = super::validate_post_merge_sync_delegated_evidence(
        &root,
        &receipt,
        receipt.post_merge_sync.as_ref().unwrap(),
    );
    assert!(
        result.is_err(),
        "source/sync selectors must retain their exact role/raw bindings"
    );
}

#[test]
fn cleanup_recheck_binds_only_the_exact_current_retained_remote() {
    let _fixture_case = crate::windows_fixture_observation::case(34);
    let (_fixture, root, _worktree, retained, runtime) = retained_remote_observation_fixture();
    let root = root.canonicalize().unwrap();
    let id = &retained.work_item_id;
    let snapshots = retained.post_merge_sync.as_ref().unwrap();
    git(
        &root,
        &[
            "config",
            "remote.origin.url",
            "https://github.com/example/ai-cockpit-fixture.git",
        ],
    );
    let repository = cockpit_git::GitRepository::discover(&root).unwrap();
    let bind = || {
        super::cleanup_observation::bind_retained_cleanup_observation(
            &root,
            id,
            &runtime,
            None,
            &repository,
        )
    };
    let approved = bind()
        .unwrap()
        .expect("the recorded exact Retained binding is observable");
    assert_eq!(approved.subject.full_ref, snapshots.remote_branch_ref);
    assert_eq!(
        approved.subject.expected_revision,
        snapshots.sync_pull_request.head_revision
    );
    assert!(super::verify_resource_finalization(&root, id, &runtime).is_err());
    git(
        &root,
        &[
            "config",
            "remote.origin.url",
            "https://github.com/example/unrelated.git",
        ],
    );
    assert!(bind().unwrap().is_none());
}

#[test]
fn cleanup_recheck_separates_missing_first_retained_receipt_from_blocked_local_binding() {
    let _fixture_case = crate::windows_fixture_observation::case(36);
    use std::fs;

    for (case, expected) in [
        ("not_recorded", "awaiting_retained_receipt"),
        ("malformed", "local_binding_blocked"),
        ("foreign", "local_binding_blocked"),
        ("deleted_without_predecessor", "local_binding_blocked"),
    ] {
        let (_fixture, root, _worktree, retained, runtime) =
            post_merge_layout_fixture_with_retained(4, false, false, false);
        let root = root.canonicalize().unwrap();
        let id = &retained.work_item_id;
        let decision = super::resource_finalization_decision_path(&root, id);
        assert!(!decision.exists(), "archive precedes first finalization");
        let payload = match case {
            "not_recorded" => None,
            "malformed" => Some(b"{".to_vec()),
            "foreign" => {
                let mut receipt = retained.clone();
                receipt.repository_id = "foreign-repository".into();
                Some(serde_json::to_vec(&receipt).unwrap())
            }
            "deleted_without_predecessor" => {
                let mut receipt = retained.clone();
                receipt.result.disposition = ResourceFinalizationDisposition::Deleted;
                Some(serde_json::to_vec(&receipt).unwrap())
            }
            _ => unreachable!(),
        };
        if let Some(payload) = &payload {
            fs::write(&decision, payload).unwrap();
        }
        git(
            &root,
            &[
                "config",
                "remote.origin.url",
                "https://github.com/example/ai-cockpit-fixture.git",
            ],
        );
        crate::cleanup_recheck::refresh_cleanup_discovery(&root).unwrap();
        crate::cleanup_recheck::register_cleanup_candidate(&root, id).unwrap();
        let archive = ["contract", "summary", "archive", "outcome"].map(|name| {
            let path = root.join(format!(".ai/work-items/archive/{id}.{name}.json"));
            (path.clone(), fs::read(path).unwrap())
        });
        let head = git(&root, &["rev-parse", "HEAD"]);
        if case == "not_recorded" {
            let budgeted = crate::cleanup_recheck::after_prepared_start_with(
                &root,
                "WI-CLEANUP-READINESS-NEXT",
                &runtime,
                None,
                "checkpointed",
                |_, _, _| panic!("the budgeted scan cannot observe remote state without binding"),
            )
            .expect("report the budgeted scan of the original resource-bound archive");
            let budgeted = serde_json::to_value(budgeted).unwrap();
            assert_eq!(
                budgeted["networkObservation"], "not_attempted",
                "{budgeted:#}"
            );
            if budgeted["reason"] == "cleanup_observation_budget_exhausted" {
                assert!(
                    matches!(
                        budgeted["state"].as_str(),
                        Some("local_scan_incomplete" | "local_scan_unavailable")
                    ),
                    "{budgeted:#}"
                );
            } else {
                assert!(
                    budgeted["items"].as_array().unwrap().iter().any(|item| {
                        item["workItemId"] == id.as_str()
                            && item["confirmation"] == "unconfirmed"
                            && item["remoteConfirmation"] == "binding_unconfirmed"
                            && item["localObservationReason"] == expected
                    }),
                    "a budgeted scan must report either the bound classification or a reason it was deferred: {budgeted:#}"
                );
            }
            eprintln!("budgeted cleanup scan: {budgeted}");
        }
        let report = crate::cleanup_recheck::after_prepared_start_before(
            &root,
            "WI-CLEANUP-READINESS-NEXT",
            &runtime,
            None,
            "checkpointed",
            std::time::Instant::now() + std::time::Duration::from_secs(30),
            |_, _, _| panic!("no remote observation may start without Retained binding"),
        )
        .expect("report the original resource-bound archive");
        let report = serde_json::to_value(report).unwrap();
        assert_eq!(
            report["networkObservation"], "not_attempted",
            "{case}: {report:#}"
        );
        let matching = report["items"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|item| item["workItemId"] == id.as_str())
            .collect::<Vec<_>>();
        let [item] = matching.as_slice() else {
            panic!("{case}: {report:#}");
        };
        assert_eq!(item["confirmation"], "unconfirmed", "{case}: {report:#}");
        assert_eq!(
            item["remoteConfirmation"], "binding_unconfirmed",
            "{case}: {report:#}"
        );
        assert_eq!(
            item["localObservationReason"], expected,
            "{case}: {report:#}"
        );
        assert!(
            !item["safeActions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|action| action == "close" || action == "cleanup_resources")
        );
        assert!(
            crate::cleanup_recheck::previously_recorded_remote_confirmation(
                &root,
                id,
                &retained.repository_id
            )
            .is_none()
        );
        let common = cockpit_git::GitRepository::discover(&root)
            .unwrap()
            .topology()
            .unwrap()
            .common_dir;
        let sidecar_key = Digest::sha256_bytes(id.as_bytes());
        let sidecar = common
            .join("cockpit-cleanup-observations")
            .join(format!("{}.json", &sidecar_key.as_str()[7..]));
        assert!(
            matches!(fs::symlink_metadata(sidecar), Err(error) if error.kind() == std::io::ErrorKind::NotFound)
        );
        assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
        assert_eq!(fs::read(&decision).ok(), payload);
        for (path, bytes) in archive {
            assert_eq!(fs::read(path).unwrap(), bytes);
        }
    }
}

#[test]
fn cleanup_recheck_checkpoint_reopens_the_bound_item_and_never_completes_from_advertisement() {
    let _fixture_case = crate::windows_fixture_observation::case(35);
    use cockpit_git::{RemoteBranchObservation, RemoteBranchUnknown};
    let (_fixture, root, _worktree, retained, runtime) = retained_remote_observation_fixture();
    let root = root.canonicalize().unwrap();
    crate::cleanup_recheck::refresh_cleanup_discovery(&root).unwrap();
    let id = &retained.work_item_id;
    let expected = retained.post_merge_sync.as_ref().unwrap();
    git(
        &root,
        &[
            "config",
            "remote.origin.url",
            "https://github.com/example/ai-cockpit-fixture.git",
        ],
    );
    let run = |state: &str, observation: RemoteBranchObservation| {
        crate::cleanup_recheck::after_prepared_start_with(
            &root,
            "WI-002-new",
            &runtime,
            None,
            state,
            |_, binding, _| {
                assert_eq!(state, "checkpointed");
                assert_eq!(binding.subject.work_item_id, *id);
                assert_eq!(binding.subject.full_ref, expected.remote_branch_ref);
                observation.clone()
            },
        )
        .map(|value| serde_json::to_value(value).unwrap())
    };
    assert_eq!(
        run("checkpoint_blocked", RemoteBranchObservation::NotAdvertised),
        None
    );
    let first = run(
        "checkpointed",
        RemoteBranchObservation::Unknown(RemoteBranchUnknown::Transport),
    )
    .expect("archived item is pending");
    let observed = |value: &serde_json::Value| {
        value["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["workItemId"] == id.as_str())
            .unwrap()["remoteConfirmation"]
            .clone()
    };
    assert_eq!(
        first["networkObservation"], "read_only_attempted",
        "{first:#}"
    );
    assert_eq!(observed(&first), "network_or_access_unconfirmed");
    let offline_status =
        crate::work_item_status_snapshot_with_runtime(&root, id, &runtime).unwrap();
    assert_eq!(
        offline_status.completion_domains["lastRemoteCleanupObservation"],
        "network_or_access_unconfirmed"
    );
    let next = run("checkpointed", RemoteBranchObservation::NotAdvertised).unwrap();
    assert_eq!(observed(&next), "not_advertised_unconfirmed");
    let new_status = crate::work_item_status_snapshot_with_runtime(&root, id, &runtime).unwrap();
    assert_ne!(new_status.completion_domains["resourceCleanup"], "verified");
    assert_eq!(
        new_status.completion_domains["lastRemoteCleanupObservation"],
        "not_advertised_unconfirmed"
    );
    assert!(super::verify_resource_finalization(&root, id, &runtime).is_err());
}

#[test]
fn schema_v4_deleted_head_revalidates_retained_remote_observation() {
    let _fixture_case = crate::windows_fixture_observation::case(51);
    let (fixture, root, worktree, retained, runtime) = recorded_post_merge_layout_fixture(4);
    let id = retained.work_item_id.clone();
    let old_remote = retained
        .post_merge_sync
        .as_ref()
        .unwrap()
        .observation_selectors
        .as_ref()
        .unwrap()
        .remote
        .clone();
    let old_observation_path = root.join(".ai/evidence/observations").join(format!(
        "{id}.{}.observation.json",
        old_remote
            .observation_digest
            .as_str()
            .strip_prefix("sha256:")
            .unwrap()
    ));
    let original_observation_bytes = std::fs::read(&old_observation_path).unwrap();
    let root_receipt_path = super::resource_finalization_decision_path(&root, &id);
    let original_root_bytes = std::fs::read(&root_receipt_path).unwrap();

    git(
        &root,
        &["worktree", "remove", "--force", worktree.to_str().unwrap()],
    );
    git(&root, &["branch", "-D", &retained.branch.name]);
    git(
        &root,
        &[
            "update-ref",
            "-d",
            &format!("refs/remotes/origin/{}", retained.branch.name),
        ],
    );
    std::thread::sleep(std::time::Duration::from_secs(1));
    let collected_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let remote_ref = retained
        .post_merge_sync
        .as_ref()
        .unwrap()
        .remote_branch_ref
        .clone();
    let raw = github_deleted_ref_body(
        "example/ai-cockpit-fixture",
        &remote_ref,
        "v4-absence-after-retained",
        "fixture-user",
        &collected_at,
    );
    let evidence = DelegatedEvidence {
        provider: "github".into(),
        subject: remote_ref,
        origin: format!(
            "https://api.github.com/repos/example/ai-cockpit-fixture/git/ref/heads/{}",
            retained.branch.name
        ),
        assurance: AssuranceLevel::ProviderVerified,
        collected_at,
        digest: Digest::sha256_bytes(&raw),
        validity: EvidenceValidity::Valid,
        raw_evidence_ref: format!(".ai/evidence/external/{id}-remote-deleted.json"),
    };
    let observation =
        super::super::import_delegated_evidence_observation(&root, &id, &evidence, &raw, &runtime)
            .expect("append the fresh absence observation");
    let mut deleted = retained.clone();
    deleted.before = retained.after.clone();
    deleted.after.branch = ResourceFinalizationBranchState::Deleted;
    deleted.after.worktree = ResourceFinalizationWorktreeState::Removed;
    deleted.result.disposition = ResourceFinalizationDisposition::Deleted;
    deleted.timestamp = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let sync = deleted.post_merge_sync.as_mut().unwrap();
    sync.remote_branch_state = PostMergeSyncRemoteBranchState::Deleted;
    sync.remote_evidence_digest = evidence.digest;
    sync.observation_selectors.as_mut().unwrap().remote = observation.selector;
    let transition = ResourceFinalizationTransitionReceipt {
        schema_version: 1,
        transition_id: "v4-root-observation-integrity".into(),
        sequence: 1,
        predecessor_receipt_digest: cockpit_protocol::digest_json(
            &serde_json::to_value(&retained).unwrap(),
        )
        .unwrap(),
        governance_append_revision: None,
        receipt: deleted,
    };
    let input = fixture.path().join("deleted-v4-resource-transition.json");
    std::fs::write(&input, serde_json::to_vec_pretty(&transition).unwrap()).unwrap();
    super::record_resource_finalization(&root, &id, &input, &runtime)
        .expect("record the valid Deleted transition after Retained");
    let verified = super::verify_resource_finalization(&root, &id, &runtime)
        .expect("the intact v4 Deleted head verifies end to end");
    assert_eq!(verified["disposition"], "deleted");
    assert_eq!(verified["sequence"], 1);

    std::fs::remove_file(&old_observation_path).unwrap();
    assert!(
        super::verify_resource_finalization(&root, &id, &runtime).is_err(),
        "a Deleted head must not silently lose its Retained root remote observation"
    );
    std::fs::write(&old_observation_path, &original_observation_bytes).unwrap();
    let mut changed: serde_json::Value =
        serde_json::from_slice(&original_observation_bytes).unwrap();
    changed["boundAt"] = (chrono::Utc::now() + chrono::Duration::minutes(1))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        .into();
    std::fs::write(
        &old_observation_path,
        serde_json::to_vec_pretty(&changed).unwrap(),
    )
    .unwrap();
    assert!(
        super::verify_resource_finalization(&root, &id, &runtime).is_err(),
        "a Deleted head must retain the original root observation receipt bytes"
    );
    assert_eq!(
        std::fs::read(&root_receipt_path).unwrap(),
        original_root_bytes
    );
}

#[test]
fn post_merge_layout_merge_proof_rejects_wrong_base_extra_content_and_conflict() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let baseline = git(root, &["rev-parse", "HEAD"]);
    std::fs::write(root.join("shared.txt"), "baseline\n").unwrap();
    let fork = commit(root, "fork");
    git(root, &["checkout", "-q", "-b", "feature"]);
    std::fs::write(root.join("feature.txt"), "feature\n").unwrap();
    let head = commit(root, "feature");
    git(root, &["checkout", "-q", "--detach", &fork]);
    std::fs::write(root.join("advance.txt"), "main advanced\n").unwrap();
    let base = commit(root, "base advanced");
    git(
        root,
        &["merge", "-q", "--no-ff", &head, "-m", "clean merge"],
    );
    let merge = git(root, &["rev-parse", "HEAD"]);
    super::prove_clean_merge(root, &base, &head, &merge).unwrap();
    assert!(super::prove_clean_merge(root, &baseline, &head, &merge).is_err());
    std::fs::write(root.join("private.txt"), "unreviewed content\n").unwrap();
    git(root, &["add", "private.txt"]);
    git(root, &["commit", "-q", "--amend", "--no-edit"]);
    let tampered = git(root, &["rev-parse", "HEAD"]);
    assert!(super::prove_clean_merge(root, &base, &head, &tampered).is_err());
    git(root, &["checkout", "-q", "--detach", &fork]);
    std::fs::write(root.join("shared.txt"), "base conflict\n").unwrap();
    let conflicting_base = commit(root, "conflicting base");
    git(root, &["checkout", "-q", "--detach", &head]);
    std::fs::write(root.join("shared.txt"), "feature conflict\n").unwrap();
    let conflicting_head = commit(root, "conflicting head");
    let tree = git(root, &["rev-parse", &format!("{merge}^{{tree}}")]);
    let resolved = git(
        root,
        &[
            "commit-tree",
            &tree,
            "-p",
            &conflicting_base,
            "-p",
            &conflicting_head,
            "-m",
            "synthetic resolved conflict fixture",
        ],
    );
    assert!(
        super::prove_clean_merge(root, &conflicting_base, &conflicting_head, &resolved).is_err()
    );
}

#[test]
fn post_merge_layout_absent_projection_rejects_existing_pages_parity_and_active_refs() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let id = "WI-9997-layout";
    let baseline = git(root, &["rev-parse", "HEAD"]);
    super::validate_absent_projection(root, id, &baseline).unwrap();
    for path in [
        "docs/work-items/WI-9997-layout.md",
        "docs/reference/reference-parity.md",
        "docs/reference/example.md",
    ] {
        git(root, &["checkout", "-q", "--detach", &baseline]);
        let absolute = root.join(path);
        std::fs::create_dir_all(absolute.parent().unwrap()).unwrap();
        std::fs::write(
            &absolute,
            ".ai/work-items/active/WI-9997-layout.contract.json\n| WI-9997 | pending |\n",
        )
        .unwrap();
        let revision = commit(root, "existing documentation, never absent");
        assert!(super::validate_absent_projection(root, id, &revision).is_err());
        std::fs::remove_file(&absolute).unwrap();
        let deleted = commit(root, "cannot disguise old projection as absent");
        super::validate_absent_projection(root, id, &deleted).unwrap();
        assert!(super::validate_absent_projection(root, id, &revision).is_err());
    }
}

#[test]
fn finish_process_projection_rejects_an_unbound_reaped_pid() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let revision = git(root, &["rev-parse", "HEAD"]);
    let id = "WI-990130-synthetic-post-merge-sync";
    let mut expected = serde_json::json!({});
    let observed = serde_json::json!({
        "processCleanup": {
            "schemaVersion": 1,
            "entries": [{
                "executionId": format!("sha256:{}", "0".repeat(64)),
                "nodeId": "forged-node",
                "runtimeDigest": format!("sha256:{}", "1".repeat(64)),
                "processId": 123,
                "platform": "macos",
                "platformIdentity": null,
                "identityStrength": "numeric_pid_only",
                "startedAt": "2026-11-04T00:00:00Z",
                "state": "direct_child_reaped",
                "directChildReaped": true,
                "unmanagedDescendantsUnproved": true,
                "observedAt": "2026-11-04T00:00:01Z",
                "cleanupUncertainty": null
            }]
        }
    });
    assert!(
        super::reconcile_finish_process_cleanup(root, id, &revision, &mut expected, &observed,)
            .is_err(),
        "a numeric PID without a linked immutable execution cannot claim reaping"
    );
}

#[test]
fn synthetic_archive_manifest_rejects_identity_paths_and_close_boundary_tampering() {
    let _fixture_case = crate::windows_fixture_observation::case(53);
    let (_fixture, root, _worktree, receipt, _runtime) = recorded_post_merge_layout_fixture(3);
    let id = &receipt.work_item_id;
    let revision = &receipt.post_merge_sync.as_ref().unwrap().archive_revision;
    let path = format!(".ai/work-items/archive/{id}.archive.json");
    let original = super::git_json(&root, revision, &path).unwrap();
    super::validate_layout_archive_manifest(&root, id, revision, &original)
        .expect("valid synthetic manifest");
    let mut extra_files = original["files"].clone();
    extra_files["unexpectedPath"] = "outside-the-Work-Item.json".into();
    let mut missing_files = original["files"].clone();
    missing_files
        .as_object_mut()
        .unwrap()
        .remove("taskReportMarkdownPath");
    let changes = [
        ("files", extra_files),
        ("files", missing_files),
        ("workItemId", serde_json::json!("WI-foreign")),
        ("closeRequired", serde_json::json!(false)),
        ("state", serde_json::json!("retired")),
        (
            "repositoryId",
            serde_json::json!(Digest::sha256_bytes(b"foreign repository").to_string()),
        ),
        ("protocolVersion", serde_json::json!(2)),
        ("actorProvenance", serde_json::json!("human:forged")),
        ("recordedAt", serde_json::json!("2026-10-13T00:00:00Z")),
        ("createdAt", serde_json::json!("not a timestamp")),
        ("unexpectedMetadata", serde_json::json!(true)),
    ];
    for (key, value) in changes {
        let mut manifest = original.clone();
        manifest[key] = value;
        assert!(
            super::validate_layout_archive_manifest(&root, id, revision, &manifest).is_err(),
            "reject mutated {key}"
        );
    }
}

#[test]
fn post_merge_layout_historical_checkout_pins_byte_preserving_git_configuration() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let revision = git(root, &["rev-parse", "HEAD"]);
    let checkout = super::materialize_git_revision(root, &revision).unwrap();
    assert_eq!(
        checkout.repository,
        std::fs::canonicalize(&checkout.repository).unwrap(),
        "historical consumers must derive paths from the exact canonical root"
    );
    for (key, expected) in [("core.autocrlf", "false"), ("core.longpaths", "true")] {
        let output = Command::new("git")
            .arg("-C")
            .arg(&checkout.repository)
            .args(["config", "--local", "--get", key])
            .output()
            .unwrap();
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim(),
            expected,
            "historical checkout must explicitly pin {key} without altering global configuration"
        );
    }
}

fn long_spaced_checkout_path(parent: &Path) -> PathBuf {
    let mut directory = parent.canonicalize().unwrap();
    let leaf = "local repository with spaces";
    while directory.join(leaf).as_os_str().len() <= 260 {
        directory.push("long local path with spaces repeated in fixture");
    }
    std::fs::create_dir_all(&directory).unwrap();
    let checkout = directory.canonicalize().unwrap().join(leaf);
    assert!(checkout.as_os_str().len() > 260);
    checkout
}

#[test]
fn post_merge_layout_nested_checkout_uses_local_paths_with_spaces() {
    let fixture = post_merge_history_fixture();
    let root = fixture.path();
    let revision = git(root, &["rev-parse", "HEAD"]);
    let expected_tree = git(root, &["rev-parse", "HEAD^{tree}"]);
    let first = super::materialize_git_revision(root, &revision).unwrap();
    assert!(root.canonicalize().unwrap().as_os_str().len() <= 200);
    let first_alternate = first.repository.join(".git/objects/info/alternates");
    assert!(
        first_alternate.is_file(),
        "short sources retain their existing shared checkout"
    );
    git(&first.repository, &["repack", "-a", "-d"]);
    std::fs::remove_file(first_alternate).unwrap();
    assert_eq!(git(&first.repository, &["rev-parse", "HEAD"]), revision);
    assert_eq!(
        git(&first.repository, &["rev-parse", "HEAD^{tree}"]),
        expected_tree
    );
    let head_bytes = std::fs::read(first.repository.join(".git/HEAD")).unwrap();
    let original_bytes = std::fs::read(first.repository.join("source.txt")).unwrap();
    let checkout_parent = first.repository.parent().expect("checkout parent");
    let spaced = long_spaced_checkout_path(checkout_parent);
    std::fs::rename(&first.repository, &spaced).unwrap();
    let canonical = std::fs::canonicalize(&spaced).unwrap();
    assert!(canonical.as_os_str().len() > 260);
    assert!(!canonical.join(".git/objects/info/alternates").exists());
    #[cfg(not(windows))]
    let (cwd, source_argument) = super::historical_clone_location(&canonical).unwrap();
    #[cfg(not(windows))]
    {
        assert!(source_argument.is_relative());
        assert_eq!(
            std::fs::canonicalize(cwd.join(&source_argument)).unwrap(),
            canonical
        );
    }
    assert_eq!(
        std::fs::read(canonical.join(".git/HEAD")).unwrap(),
        head_bytes
    );
    assert_eq!(
        std::fs::read(canonical.join("source.txt")).unwrap(),
        original_bytes
    );
    let imported_path = fixture.path().join(".git");
    let removed = fixture.path().join("original-git-unavailable");
    std::fs::rename(imported_path, removed).unwrap();
    let nested = super::materialize_git_revision(&canonical, &revision)
        .expect("materialize historical HEAD from the exact physical long path");
    assert!(
        !nested
            .repository
            .join(".git/objects/info/alternates")
            .exists()
    );
    let invalid = match super::materialize_git_revision(&canonical, "HEAD") {
        Ok(_) => panic!("historical transport accepted a mutable revision"),
        Err(error) => error,
    };
    assert!(invalid.to_string().contains("exact object ID"));
    let missing = "1".repeat(revision.len());
    let missing = match super::materialize_git_revision(&canonical, &missing) {
        Ok(_) => panic!("historical transport accepted a missing object"),
        Err(error) => error,
    };
    assert!(missing.to_string().contains("export exact objects"));
    assert_eq!(git(&nested.repository, &["rev-parse", "HEAD"]), revision);
    assert_eq!(
        git(&nested.repository, &["rev-parse", "HEAD^{tree}"]),
        expected_tree
    );
    assert_eq!(
        std::fs::read(nested.repository.join("source.txt")).unwrap(),
        original_bytes
    );
    assert_eq!(
        std::fs::read(canonical.join(".git/HEAD")).unwrap(),
        head_bytes
    );
    assert!(
        super::materialize_git_revision(
            std::path::Path::new("ssh://invalid.example/repository"),
            &revision
        )
        .is_err(),
        "remote-looking input must fail local filesystem resolution"
    );
}

#[test]
fn post_merge_layout_preserves_existing_short_linked_source() {
    let source = post_merge_history_fixture();
    let linked = source.path().join("linked");
    let revision = git(source.path(), &["rev-parse", "HEAD"]);
    git(
        source.path(),
        &[
            "worktree",
            "add",
            "--detach",
            linked.to_str().unwrap(),
            &revision,
        ],
    );
    assert!(linked.canonicalize().unwrap().as_os_str().len() <= 200);
    assert!(linked.join(".git").is_file());
    let materialized = super::materialize_git_revision(&linked, &revision).unwrap();
    assert_eq!(
        git(&materialized.repository, &["rev-parse", "HEAD"]),
        revision
    );
    assert_eq!(git(&linked, &["rev-parse", "HEAD"]), revision);
}

#[test]
fn post_merge_layout_refuses_unbound_historical_object_alternate() {
    let source = post_merge_history_fixture();
    let external = post_merge_history_fixture();
    let revision = git(source.path(), &["rev-parse", "HEAD"]);
    let nested = long_spaced_checkout_path(source.path());
    std::fs::create_dir(&nested).unwrap();
    let nested = nested.canonicalize().unwrap();
    assert!(nested.as_os_str().len() > 260);
    std::fs::rename(source.path().join(".git"), nested.join(".git")).unwrap();
    let alternates = nested.join(".git/objects/info/alternates");
    std::fs::write(
        &alternates,
        format!("{}\n", external.path().join(".git/objects").display()),
    )
    .unwrap();
    let before = std::fs::read(&alternates).unwrap();
    let result = super::materialize_git_revision(&nested, &revision);
    assert!(matches!(
        result,
        Err(error) if error.to_string().contains("unbound historical object alternate")
    ));
    assert_eq!(std::fs::read(alternates).unwrap(), before);
}

#[test]
fn post_merge_layout_recipe_comparison_accepts_only_platform_line_endings() {
    assert!(super::analysis_recipe_source_matches(
        b"same recipe\n",
        b"same recipe\r\n"
    ));
    assert!(!super::analysis_recipe_source_matches(
        b"same recipe\n",
        b"changed recipe\r\n"
    ));
    assert!(!super::analysis_recipe_source_matches(
        b"same recipe\n",
        b"same recipe\r"
    ));
}

#[test]
fn post_merge_layout_recipe_projection_keeps_the_writer_boundary_narrow() {
    let baseline = br#"
fn implementation_digest_from_sources() { let _ = "domain-v1"; }
fn analysis_implementation_digest() {}
pub fn record_work_item_material_review() { let _ = format!("old writer"); }
#[cfg(test)]
fn helper_fixture_only() {}
"#;
    assert!(super::analysis_recipe_source_matches(baseline, baseline));
    let writer_body_change = String::from_utf8(baseline.to_vec())
        .unwrap()
        .replace("format!(\"old writer\")", "format!(\"new writer\")");
    assert!(super::analysis_recipe_source_matches(
        baseline,
        writer_body_change.as_bytes()
    ));

    let test_helper_change = String::from_utf8(baseline.to_vec())
        .unwrap()
        .replace("fn helper_fixture_only()", "fn renamed_fixture_helper()");
    assert!(super::analysis_recipe_source_matches(
        baseline,
        test_helper_change.as_bytes()
    ));

    let recipe_change = String::from_utf8(baseline.to_vec())
        .unwrap()
        .replace("domain-v1", "domain-v2");
    assert!(!super::analysis_recipe_source_matches(
        baseline,
        recipe_change.as_bytes()
    ));

    let missing_writer = String::from_utf8(baseline.to_vec())
        .unwrap()
        .replace("record_work_item_material_review", "renamed_writer");
    assert!(!super::analysis_recipe_source_matches(
        baseline,
        missing_writer.as_bytes()
    ));

    let duplicate_writer = format!(
        "{}\npub fn record_work_item_material_review() {{}}\n",
        String::from_utf8(baseline.to_vec()).unwrap()
    );
    assert!(!super::analysis_recipe_source_matches(
        baseline,
        duplicate_writer.as_bytes()
    ));

    let injected_writer_macro = String::from_utf8(baseline.to_vec())
        .unwrap()
        .replace("format!(\"old writer\")", "include!(\"foreign.rs\")");
    assert!(!super::analysis_recipe_source_matches(
        baseline,
        injected_writer_macro.as_bytes()
    ));

    let widened_test_cfg = String::from_utf8(baseline.to_vec()).unwrap().replace(
        "#[cfg(test)]",
        "#[cfg(any(test, feature = \"fixture-test\"))]",
    );
    assert!(!super::analysis_recipe_source_matches(
        baseline,
        widened_test_cfg.as_bytes()
    ));
}

#[test]
fn recipe_projection_rejects_unsupported_production_and_writer_syntax() {
    let baseline = r#"
use crate::require_current_action_admission;
fn implementation_digest_from_sources() { let _ = "domain-v1"; let _ = 1_u32.to_le_bytes(); let _ = "Cargo.lock"; }
fn analysis_implementation_digest() { Digest::sha256_bytes(&hasher.finalize()); }
fn valid_digest() { fields.remove("reviewDiagnostic"); }
pub fn record_work_item_material_review() { let root = fs::canonicalize(root); }
#[cfg(test)]
mod tests { fn fixture() {} }
"#;
    for (before, after) in [
        (".to_le_bytes()", ".to_be_bytes()"),
        ("Cargo.lock", "foreign.lock"),
        (
            "Digest::sha256_bytes(&hasher.finalize())",
            "Digest::sha256_bytes(b\"foreign\")",
        ),
        ("reviewDiagnostic", "foreignDiagnostic"),
        ("fn valid_digest", "fn foreign_valid_digest"),
        (
            "require_current_action_admission;",
            "require_current_action_admission as foreign_admission;",
        ),
        (
            "pub fn record_work_item_material_review",
            "#[foreign_writer_macro]\npub fn record_work_item_material_review",
        ),
        (
            "let root =",
            "#[macro_export] macro_rules! foreign_writer { () => {} } let root =",
        ),
        ("let root =", "include!(\"foreign.rs\"); let root ="),
        ("let root =", "let _ = foreign_writer!(); let root ="),
        (
            "let root =",
            "let _ = format!(\"{}\", { #[macro_export] macro_rules! foreign_writer { () => {} } 0 }); let root =",
        ),
    ] {
        let changed = baseline.replacen(before, after, 1);
        assert_ne!(baseline, changed);
        assert!(
            !super::analysis_recipe_source_matches(baseline.as_bytes(), changed.as_bytes()),
            "unsupported mutation accepted: {after}"
        );
    }
    assert!(!super::analysis_recipe_source_matches(
        baseline.as_bytes(),
        format!("{baseline}\n{{").as_bytes()
    ));
    for ending in ["\n", "\r\n"] {
        let source = baseline.replace('\n', ending);
        let changed = source.replace(
            "#[cfg(test)]",
            "#[cfg(any(test, feature = \"fixture-test\"))]",
        );
        assert!(!super::analysis_recipe_source_matches(
            source.as_bytes(),
            changed.as_bytes()
        ));
    }
    let actual = include_str!("../../material_review.rs");
    let changed = actual.replacen(
        "comparison_snapshot.head.as_deref() != Some(proof.source_head.as_str())",
        "comparison_snapshot.head.as_deref() == Some(proof.source_head.as_str())",
        1,
    );
    assert_ne!(actual, changed, "current comparison proof must exist");
    assert!(!super::analysis_recipe_source_matches(
        actual.as_bytes(),
        changed.as_bytes()
    ));
}

#[path = "post_merge_sync_tests/terminal_evidence.rs"]
mod terminal_evidence;
use terminal_evidence::{
    commit, deleted_receipt, github_deleted_ref_body, github_present_ref_body,
    post_merge_history_fixture,
};

#[path = "post_merge_sync_tests/archive_manifest_origin_tests.rs"]
mod archive_manifest_origin_tests;
