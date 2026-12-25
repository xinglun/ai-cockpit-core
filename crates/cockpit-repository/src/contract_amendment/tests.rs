use super::{AmendmentFailpoint, set_amendment_failpoint};
use crate::{
    ContractAmendmentReceipt, WorkItemStartOptions, amend_work_item_contract,
    amend_work_item_contract_with_runtime, attach, checkpoint_work_item,
    plan_work_item_material_review, preflight_work_item, preflight_work_item_with_runtime,
    read_work_item_contract_amendments, record_work_item_material_review,
    start_work_item_with_options,
};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

mod real_retry_fixture {
    use crate::{
        WorkItemStartOptions, amend_work_item_contract, attach, checkpoint_work_item,
        plan_resource_finalization, preflight_work_item, record_recovery_decision,
        record_work_item_governance_controls, repository_id, start_work_item_with_options,
    };
    use cockpit_core::Digest;
    use cockpit_protocol::{ResourceFinalizationContext, RuntimeContext};
    use serde_json::{Value, json};
    use std::{fs, path::Path, process::Command};
    fn commit_empty_baseline(path: &std::path::Path) {
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=AI Cockpit test fixture",
                    "-c",
                    "user.email=ai-cockpit-test@example.invalid",
                    "commit",
                    "--allow-empty",
                    "-qm",
                    "test fixture baseline",
                ])
                .current_dir(path)
                .status()
                .expect("git baseline commit")
                .success()
        );
    }

    fn repository() -> tempfile::TempDir {
        let directory = tempfile::tempdir_in(super::canonical_fixture_parent()).expect("tempdir");
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(directory.path())
                .status()
                .expect("git init")
                .success()
        );
        assert!(
            Command::new("git")
                .args(["config", "--local", "core.autocrlf", "false"])
                .current_dir(directory.path())
                .status()
                .expect("configure fixture Git line endings")
                .success()
        );
        commit_empty_baseline(directory.path());
        attach(directory.path()).expect("attach");
        start_work_item_with_options(
            directory.path(),
            "WI-BLOCKED",
            "recover a blocked item",
            "record an explicit recovery decision",
            &["src/**".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["predecessor remains immutable".into()],
                ..WorkItemStartOptions::default()
            },
        )
        .expect("start");
        let contract = directory
            .path()
            .join(".ai/work-items/active/WI-BLOCKED.contract.json");
        preflight_work_item(directory.path(), &contract).expect("preflight");
        checkpoint_work_item(directory.path(), "WI-BLOCKED").expect("checkpoint");
        fs::write(
            directory
                .path()
                .join(".ai/work-items/active/WI-BLOCKED.outcome.json"),
            br#"{"state":"blocked","workItemId":"WI-BLOCKED"}"#,
        )
        .unwrap();
        fs::write(
    directory
        .path()
        .join(".ai/work-items/active/WI-BLOCKED.events.jsonl"),
    br#"{"schemaVersion":1,"eventId":"blocked-1","repositoryId":"REPOSITORY_ID","workItemId":"WI-BLOCKED","eventType":"blocked","timestamp":"2026-08-23T00:00:00Z","detail":"blocked for recovery"}
"#,
)
.unwrap();
        let events_path = directory
            .path()
            .join(".ai/work-items/active/WI-BLOCKED.events.jsonl");
        let mut events = fs::read_to_string(&events_path).unwrap();
        events = events.replace(
            "REPOSITORY_ID",
            &repository_id(directory.path()).to_string(),
        );
        fs::write(events_path, events).unwrap();
        directory
    }

    fn receipt(directory: &tempfile::TempDir, reason: &str) -> serde_json::Value {
        let root = directory.path();
        let contract_path = root.join(".ai/work-items/active/WI-BLOCKED.contract.json");
        let summary_path = root.join(".ai/work-items/active/WI-BLOCKED.summary.json");
        let outcome_path = root.join(".ai/work-items/active/WI-BLOCKED.outcome.json");
        let events_path = root.join(".ai/work-items/active/WI-BLOCKED.events.jsonl");
        let contract: serde_json::Value =
            serde_json::from_slice(&fs::read(&contract_path).unwrap()).unwrap();
        let summary: serde_json::Value =
            serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
        json!({
            "schemaVersion": 1,
            "decisionId": "work-item-recovery",
            "decision": "successor",
            "workItemId": "WI-BLOCKED",
            "repositoryId": repository_id(root),
            "predecessorWorkItemId": "WI-BLOCKED",
            "predecessorContractDigest": cockpit_protocol::digest_json(&contract).unwrap(),
            "predecessorSummaryDigest": cockpit_protocol::digest_json(&summary).unwrap(),
            "predecessorOutcomeDigest": cockpit_protocol::digest_json(&serde_json::from_slice::<serde_json::Value>(&fs::read(&outcome_path).unwrap()).unwrap()).unwrap(),
            "predecessorEventsDigest": Digest::sha256_bytes(&fs::read(events_path).unwrap()),
            "successorWorkItemId": "WI-SUCCESSOR",
            "runtimeVersion": "0.2.12",
            "runtimeDigest": Digest::sha256_bytes(b"runtime"),
            "actor": "human:owner",
            "authoritySource": "repository-local",
            "reason": reason,
            "evidenceRefs": [".ai/work-items/active/WI-BLOCKED.outcome.json"],
            "policyRefs": [],
            "decidedAt": "2026-08-23T00:00:00Z",
            "resumeCondition": "fresh verification evidence for the successor"
        })
    }

    fn current_runtime() -> RuntimeContext {
        RuntimeContext {
            runtime_version: "0.2.31".into(),
            protocol_version: 1,
            runtime_digest: Digest::sha256_bytes(b"runtime-0.2.31"),
        }
    }

    fn record_human_preflight_review(root: &Path, work_item_id: &str) {
        let active = root.join(".ai/work-items/active");
        let contract: Value = serde_json::from_slice(
            &fs::read(active.join(format!("{work_item_id}.contract.json"))).expect("Contract"),
        )
        .expect("Contract JSON");
        let summary: Value = serde_json::from_slice(
            &fs::read(active.join(format!("{work_item_id}.summary.json"))).expect("Summary"),
        )
        .expect("Summary JSON");
        let decision_evidence = json!({
            "schemaVersion": 1,
            "decisionId": "contract-preflight-review",
            "decision": "confirm_review",
            "workItemId": work_item_id,
            "repositoryId": repository_id(root).to_string(),
            "contractDigest": cockpit_protocol::digest_json(&contract).expect("Contract digest"),
            "preflightDecisionDigest": summary["preflightDecisionDigest"],
            "repositorySnapshotDigest": summary["preflightRepositorySnapshotDigest"],
            "recordedAt": "2026-09-30T00:00:00Z",
            "recordedBy": "human:test-fixture",
            "reason": "explicitly review the amended Contract before retry execution"
        });
        record_work_item_governance_controls(
            root,
            work_item_id,
            &json!({"decisionEvidence": decision_evidence}),
        )
        .expect("record identity-bound human review");
    }

    #[test]
    fn resource_retry_recovers_after_contract_write() {
        let directory = repository();
        let root = directory.path();
        let id = "WI-BLOCKED";
        amend_work_item_contract(
            root,
            id,
            &json!({"scopeAppend":["extra/**"]}),
            "prior bounded change",
        )
        .expect("amend");
        let contract = root.join(".ai/work-items/active/WI-BLOCKED.contract.json");
        preflight_work_item(root, &contract).expect("preflight amended");
        record_human_preflight_review(root, id);
        assert!(
            Command::new("git")
                .args(["add", "-f", "--", ".ai/decisions"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "--quiet",
                    "--allow-empty",
                    "-m",
                    "anchor real retry fixture review"
                ])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        let runtime = current_runtime();
        let mut retry = receipt(&directory, "retry before resource binding");
        retry["decision"] = json!("retry");
        retry.as_object_mut().unwrap().remove("successorWorkItemId");
        retry["runtimeVersion"] = json!(runtime.runtime_version);
        retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
        retry["decidedAt"] = json!("2026-08-28T05:03:00Z");
        record_recovery_decision(root, id, &retry, &runtime).expect("genuine synthetic retry");
        let context = ResourceFinalizationContext {
            branch: "feature/recovery-binding".into(),
            worktree: root.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/repo/pull/123".into(),
        };
        super::set_amendment_failpoint(super::AmendmentFailpoint::ContractReplaced);
        plan_resource_finalization(root, id, &context).expect_err("injected interruption");
        plan_resource_finalization(root, id, &context).expect("recover exact resource transaction");
    }
    #[test]
    fn resource_retry_rejects_unrelated_predecessor_even_with_marker() {
        let directory = repository();
        let root = directory.path();
        let id = "WI-BLOCKED";
        amend_work_item_contract(
            root,
            id,
            &json!({"scopeAppend":["extra/**"]}),
            "prior bounded change",
        )
        .expect("amend");
        let contract = root.join(".ai/work-items/active/WI-BLOCKED.contract.json");
        preflight_work_item(root, &contract).expect("preflight amended");
        record_human_preflight_review(root, id);
        assert!(
            Command::new("git")
                .args(["add", "-f", "--", ".ai/decisions"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "--quiet",
                    "--allow-empty",
                    "-m",
                    "anchor real retry fixture review"
                ])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        let runtime = current_runtime();
        let mut retry = receipt(&directory, "retry before resource binding");
        retry["decision"] = json!("retry");
        retry.as_object_mut().unwrap().remove("successorWorkItemId");
        retry["runtimeVersion"] = json!(runtime.runtime_version);
        retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
        retry["decidedAt"] = json!("2026-08-28T05:03:00Z");
        record_recovery_decision(root, id, &retry, &runtime).expect("genuine synthetic retry");
        let context = ResourceFinalizationContext {
            branch: "feature/recovery-binding".into(),
            worktree: root.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/repo/pull/123".into(),
        };
        super::set_amendment_failpoint(super::AmendmentFailpoint::ContractReplaced);
        plan_resource_finalization(root, id, &context).expect_err("injected interruption");
        let summary_path = root.join(".ai/work-items/active/WI-BLOCKED.summary.json");
        let summary: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
        let current = crate::contract_digest(&contract).unwrap();
        let unrelated = Digest::sha256_bytes(b"unrelated recovery predecessor");
        assert!(
            !super::super::resource_transition_pending_retry_transition_matches(
                root, id, &summary, &unrelated, &current
            )
            .unwrap(),
            "unrelated predecessor must not be accepted solely from Summary marker"
        );
    }
    #[test]
    fn resource_retry_recovers_after_prepared() {
        let directory = repository();
        let root = directory.path();
        let id = "WI-BLOCKED";
        amend_work_item_contract(
            root,
            id,
            &json!({"scopeAppend":["extra/**"]}),
            "prior bounded change",
        )
        .expect("amend");
        let contract = root.join(".ai/work-items/active/WI-BLOCKED.contract.json");
        preflight_work_item(root, &contract).expect("preflight amended");
        record_human_preflight_review(root, id);
        assert!(
            Command::new("git")
                .args(["add", "-f", "--", ".ai/decisions"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "--quiet",
                    "--allow-empty",
                    "-m",
                    "anchor real retry fixture review"
                ])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        let runtime = current_runtime();
        let mut retry = receipt(&directory, "retry before resource binding");
        retry["decision"] = json!("retry");
        retry.as_object_mut().unwrap().remove("successorWorkItemId");
        retry["runtimeVersion"] = json!(runtime.runtime_version);
        retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
        retry["decidedAt"] = json!("2026-08-28T05:03:00Z");
        record_recovery_decision(root, id, &retry, &runtime).expect("genuine synthetic retry");
        let context = ResourceFinalizationContext {
            branch: "feature/recovery-binding".into(),
            worktree: root.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/repo/pull/123".into(),
        };
        super::set_amendment_failpoint(super::AmendmentFailpoint::Prepared);
        plan_resource_finalization(root, id, &context).expect_err("injected interruption");
        plan_resource_finalization(root, id, &context).expect("recover exact resource transaction");
    }
    #[test]
    fn resource_retry_recovers_after_summaryprojected() {
        let directory = repository();
        let root = directory.path();
        let id = "WI-BLOCKED";
        amend_work_item_contract(
            root,
            id,
            &json!({"scopeAppend":["extra/**"]}),
            "prior bounded change",
        )
        .expect("amend");
        let contract = root.join(".ai/work-items/active/WI-BLOCKED.contract.json");
        preflight_work_item(root, &contract).expect("preflight amended");
        record_human_preflight_review(root, id);
        assert!(
            Command::new("git")
                .args(["add", "-f", "--", ".ai/decisions"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "--quiet",
                    "--allow-empty",
                    "-m",
                    "anchor real retry fixture review"
                ])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        let runtime = current_runtime();
        let mut retry = receipt(&directory, "retry before resource binding");
        retry["decision"] = json!("retry");
        retry.as_object_mut().unwrap().remove("successorWorkItemId");
        retry["runtimeVersion"] = json!(runtime.runtime_version);
        retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
        retry["decidedAt"] = json!("2026-08-28T05:03:00Z");
        record_recovery_decision(root, id, &retry, &runtime).expect("genuine synthetic retry");
        let context = ResourceFinalizationContext {
            branch: "feature/recovery-binding".into(),
            worktree: root.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/repo/pull/123".into(),
        };
        super::set_amendment_failpoint(super::AmendmentFailpoint::SummaryProjected);
        plan_resource_finalization(root, id, &context).expect_err("injected interruption");
        plan_resource_finalization(root, id, &context).expect("recover exact resource transaction");
    }
    #[test]
    fn resource_retry_recovers_after_commitmarked() {
        let directory = repository();
        let root = directory.path();
        let id = "WI-BLOCKED";
        amend_work_item_contract(
            root,
            id,
            &json!({"scopeAppend":["extra/**"]}),
            "prior bounded change",
        )
        .expect("amend");
        let contract = root.join(".ai/work-items/active/WI-BLOCKED.contract.json");
        preflight_work_item(root, &contract).expect("preflight amended");
        record_human_preflight_review(root, id);
        assert!(
            Command::new("git")
                .args(["add", "-f", "--", ".ai/decisions"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "--quiet",
                    "--allow-empty",
                    "-m",
                    "anchor real retry fixture review"
                ])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        let runtime = current_runtime();
        let mut retry = receipt(&directory, "retry before resource binding");
        retry["decision"] = json!("retry");
        retry.as_object_mut().unwrap().remove("successorWorkItemId");
        retry["runtimeVersion"] = json!(runtime.runtime_version);
        retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
        retry["decidedAt"] = json!("2026-08-28T05:03:00Z");
        record_recovery_decision(root, id, &retry, &runtime).expect("genuine synthetic retry");
        let context = ResourceFinalizationContext {
            branch: "feature/recovery-binding".into(),
            worktree: root.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/repo/pull/123".into(),
        };
        super::set_amendment_failpoint(super::AmendmentFailpoint::CommitMarked);
        plan_resource_finalization(root, id, &context).expect_err("injected interruption");
        plan_resource_finalization(root, id, &context).expect("recover exact resource transaction");
    }
    #[test]
    fn resource_retry_rejects_tampered_retry_binding_after_interruption() {
        let directory = repository();
        let root = directory.path();
        let id = "WI-BLOCKED";
        amend_work_item_contract(
            root,
            id,
            &json!({"scopeAppend":["extra/**"]}),
            "prior bounded change",
        )
        .expect("amend");
        let contract = root.join(".ai/work-items/active/WI-BLOCKED.contract.json");
        preflight_work_item(root, &contract).expect("preflight amended");
        record_human_preflight_review(root, id);
        assert!(
            Command::new("git")
                .args(["add", "-f", "--", ".ai/decisions"])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args([
                    "-c",
                    "user.name=fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "commit",
                    "--quiet",
                    "--allow-empty",
                    "-m",
                    "anchor real retry fixture review"
                ])
                .current_dir(root)
                .status()
                .unwrap()
                .success()
        );
        let runtime = current_runtime();
        let mut retry = receipt(&directory, "retry before resource binding");
        retry["decision"] = json!("retry");
        retry.as_object_mut().unwrap().remove("successorWorkItemId");
        retry["runtimeVersion"] = json!(runtime.runtime_version);
        retry["runtimeDigest"] = json!(runtime.runtime_digest.to_string());
        retry["decidedAt"] = json!("2026-08-28T05:03:00Z");
        record_recovery_decision(root, id, &retry, &runtime).expect("genuine synthetic retry");
        let context = ResourceFinalizationContext {
            branch: "feature/recovery-binding".into(),
            worktree: root.display().to_string(),
            base_branch: "main".into(),
            base_remote: "origin".into(),
            provider: "github".into(),
            pull_request: "https://github.com/example/repo/pull/123".into(),
        };
        super::set_amendment_failpoint(super::AmendmentFailpoint::ContractReplaced);
        plan_resource_finalization(root, id, &context).expect_err("injected interruption");
        let summary_path = root.join(".ai/work-items/active/WI-BLOCKED.summary.json");
        let mut summary: Value = serde_json::from_slice(&fs::read(&summary_path).unwrap()).unwrap();
        summary["recoveryRetryContractDigest"] = json!(format!("sha256:{}", "a".repeat(64)));
        fs::write(&summary_path, serde_json::to_vec_pretty(&summary).unwrap()).unwrap();
        let before = fs::read(&contract).unwrap();
        plan_resource_finalization(root, id, &context)
            .expect_err("tampered retry marker must fail closed");
        assert_eq!(fs::read(&contract).unwrap(), before);
    }
}

fn canonical_fixture_parent() -> std::path::PathBuf {
    let parent = std::env::temp_dir();
    if cfg!(unix) {
        parent.canonicalize().expect("canonical fixture parent")
    } else {
        parent
    }
}

fn repository() -> tempfile::TempDir {
    let directory = tempfile::Builder::new()
        .prefix("")
        .tempdir_in(canonical_fixture_parent())
        .expect("repository tempdir");
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(directory.path())
            .status()
            .expect("git init")
            .success()
    );
    git(
        directory.path(),
        &["config", "--local", "core.autocrlf", "false"],
    );
    attach(directory.path()).expect("attach repository");
    directory
}

fn checkpoint_repository() -> tempfile::TempDir {
    let directory = repository();
    git(
        directory.path(),
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--no-gpg-sign",
            "--allow-empty",
            "-qm",
            "fixture checkpoint baseline",
        ],
    );
    directory
}

#[track_caller]
fn git(root: &Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args(["-C"])
        .arg(root)
        .args(args)
        .output()
        .expect("run fixture git command");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("fixture git output is UTF-8")
}

fn fixture_clone_destination(source: &tempfile::TempDir) -> tempfile::TempDir {
    let parent = source.path().parent().expect("fixture source parent");
    tempfile::Builder::new()
        .prefix("")
        .tempdir_in(parent)
        .expect("empty sibling clone directory")
}

#[cfg(windows)]
fn assert_windows_fixture_path(owner: &str, path: &Path) {
    use std::os::windows::ffi::OsStrExt;

    let length = path.as_os_str().encode_wide().count().saturating_add(1);
    assert!(path.is_absolute(), "{owner}: owned path must be absolute");
    assert!(
        length <= 260,
        "{owner}: {length} UTF-16 units including NUL exceeds legacy Git path budget"
    );
}

#[test]
fn windows_native_git_path_preserves_staging_clone_and_spaced_worktree() {
    let source = checkpoint_repository();
    let root = source.path();
    let tracked = ".ai/evidence/WI-WINDOWS-NATIVE-GIT-PATH.resource-preflight";
    let contents = "fixture proof\n";
    #[cfg(windows)]
    {
        assert_windows_fixture_path("add", &root.join(tracked));
        assert_windows_fixture_path("add_index_lock", &root.join(".git/index.lock"));
    }
    fs::create_dir_all(root.join(".ai/evidence")).unwrap();
    fs::write(root.join(tracked), contents).unwrap();
    fs::write(root.join(".ai/evidence/unstaged-fixture"), "not staged").unwrap();
    git(root, &["add", "-f", "--", tracked]);
    assert_eq!(
        git(root, &["diff", "--cached", "--name-only"]).trim(),
        tracked
    );
    assert_eq!(git(root, &["show", &format!(":{tracked}")]), contents);
    git(
        root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--no-gpg-sign",
            "-qm",
            "stage fixture proof",
        ],
    );
    let head = git(root, &["rev-parse", "HEAD"]);

    let clone = fixture_clone_destination(&source);
    #[cfg(windows)]
    {
        assert_windows_fixture_path("clone_checkout", &clone.path().join(tracked));
        assert_windows_fixture_path("clone_index_lock", &clone.path().join(".git/index.lock"));
    }
    git(
        root,
        &[
            "clone",
            "--quiet",
            "--no-local",
            "--config",
            "core.autocrlf=false",
            root.to_str().expect("source path"),
            clone.path().to_str().expect("clone path"),
        ],
    );
    assert_eq!(git(clone.path(), &["rev-parse", "HEAD"]), head);
    assert_eq!(
        fs::read(clone.path().join(tracked)).unwrap(),
        contents.as_bytes()
    );
    assert!(!clone.path().join(".git/objects/info/alternates").exists());
    assert_eq!(
        git(
            clone.path(),
            &["config", "--local", "--get", "core.autocrlf"]
        )
        .trim(),
        "false"
    );

    let worktrees = fixture_clone_destination(&source);
    let parent = worktrees
        .path()
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap();
    let relative = format!("../{parent}/w t");
    let checkout = worktrees.path().join("w t");
    #[cfg(windows)]
    assert_windows_fixture_path("worktree_checkout", &checkout.join(tracked));
    git(
        root,
        &["worktree", "add", "--quiet", "--detach", &relative, "HEAD"],
    );
    assert_eq!(git(&checkout, &["rev-parse", "HEAD"]), head);
    assert!(checkout.join(".git").is_file());
    assert_eq!(
        git(
            &checkout,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"]
        ),
        git(
            root,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"]
        )
    );
    assert_eq!(
        fs::read(checkout.join(tracked)).unwrap(),
        contents.as_bytes()
    );
    let git_dir = git(&checkout, &["rev-parse", "--absolute-git-dir"]);
    let git_dir = Path::new(git_dir.trim());
    let admin_root = fs::canonicalize(root.join(".git/worktrees")).unwrap();
    let canonical_git_dir = fs::canonicalize(git_dir).unwrap();
    assert!(
        canonical_git_dir.parent() == Some(admin_root.as_path()),
        "linked admin directory must be a direct child of the source worktree metadata"
    );
    #[cfg(windows)]
    assert_windows_fixture_path("worktree_index_lock", &git_dir.join("index.lock"));

    git(root, &["worktree", "remove", &relative]);
    assert!(!checkout.exists());
    assert!(!canonical_git_dir.exists());
}

fn assert_portable_fixture_clone(source: &Path, destination: &Path) {
    assert_eq!(
        git(source, &["rev-parse", "--verify", "HEAD^{commit}"]),
        git(destination, &["rev-parse", "--verify", "HEAD^{commit}"])
    );
    assert_ne!(
        fs::canonicalize(source.join(".git")).unwrap(),
        fs::canonicalize(destination.join(".git")).unwrap()
    );
    assert!(!destination.join(".git/objects/info/alternates").exists());
    assert_eq!(
        fs::read(source.join("README.md")).unwrap(),
        fs::read(destination.join("README.md")).unwrap()
    );
}

fn native_before_activation_fixture()
-> (tempfile::TempDir, String, cockpit_protocol::RuntimeContext) {
    let directory = repository();
    let root = directory.path();
    git(root, &["config", "user.name", "AI Cockpit Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    fs::write(root.join(".gitattributes"), b"/.ai/** -text\n")
        .expect("preserve native evidence bytes in cloned fixture repositories");
    fs::write(root.join("README.md"), "portable activation fixture\n").expect("fixture README");
    git(root, &["add", "--all"]);
    git(root, &["commit", "--quiet", "--allow-empty", "-m", "base"]);
    git(root, &["branch", "-M", "main"]);
    let base = git(root, &["rev-parse", "HEAD"]).trim().to_owned();
    git(
        root,
        &[
            "remote",
            "add",
            "origin",
            "https://example.invalid/activation-fixture.git",
        ],
    );
    git(root, &["update-ref", "refs/remotes/origin/main", &base]);
    git(
        root,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    git(root, &["checkout", "-qb", "activation-fixture"]);

    let id = "WI-PORTABLE-ACTIVATION".to_owned();
    crate::scaffold_work_item(root, &id, "implementation").expect("create not_ready scaffold");
    let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let initial_contract = read_json(&contract_path);
    crate::amend_work_item_contract(
        root,
        &id,
        &json!({
            "schemaVersion":1,
            "changeId":"declare-before-portable-activation",
            "expectedContractDigest":cockpit_protocol::digest_json(&initial_contract).unwrap(),
            "reason":"isolated historical transition fixture",
            "changes":[
                {"path":"/intent","operation":"set","value":"Bound native activation"},
                {"path":"/goal","operation":"set","value":"Preserve exact activation evidence"},
                {"path":"/scope","operation":"replace","value":["README.md"]},
                {"path":"/risk","operation":"set","value":"normal"},
                {"path":"/authority","operation":"set","value":"authorized"},
                {"path":"/acceptanceCriteria","operation":"replace","value":["only a committed transition is evidence"]},
                {"path":"/verification","operation":"replace","value":["git diff --check"]}
            ]
        }),
        "",
    )
    .expect("record pre-activation Contract amendment");
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: "1.0.1-test".into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"portable activation fixture"),
    };
    (directory, id, runtime)
}

fn portable_activation_transition_fixture() -> (tempfile::TempDir, String) {
    let (directory, id, runtime) = native_before_activation_fixture();
    let root = directory.path();
    crate::start_work_item_with_options_and_runtime(
        root,
        &id,
        "Bound native activation",
        "Preserve exact activation evidence",
        &["README.md".into()],
        &crate::WorkItemStartOptions {
            risk: "normal".into(),
            authority: "authorized".into(),
            acceptance_criteria: vec!["only a committed transition is evidence".into()],
            verification_commands: vec!["git diff --check".into()],
            ..Default::default()
        },
        &runtime,
    )
    .expect("perform native activation");
    git(root, &["add", "--all"]);
    git(
        root,
        &["commit", "--quiet", "-m", "commit activation evidence"],
    );
    let history = crate::read_work_item_contract_amendments(root, &id)
        .expect("read committed amendment history");
    super::validate_transition_chain(root, &id, &history, None)
        .expect("source checkout validates its own activation");
    (directory, id)
}

#[test]
fn trusted_activation_custody_recovers_each_exact_durable_prefix() {
    let (fixture, id, runtime) = native_before_activation_fixture();
    let root = fixture.path();
    let repository = cockpit_git::GitRepository::discover(root).unwrap();
    let topology = repository.topology().unwrap();
    let witness = topology
        .common_dir
        .join(format!("cockpit-activation-{id}.json"));
    let active = root.join(".ai/work-items/active");
    let contract = active.join(format!("{id}.contract.json"));
    let summary = active.join(format!("{id}.summary.json"));
    let transition = super::activation_directory(root, &id);
    let prepared = transition.join("prepared.json");
    let committed = transition.join("committed.json");
    let before_contract = fs::read(&contract).unwrap();
    let before_summary = fs::read(&summary).unwrap();
    assert!(!witness.exists() && !prepared.exists() && !committed.exists());

    let options = WorkItemStartOptions {
        risk: "normal".into(),
        authority: "authorized".into(),
        acceptance_criteria: vec!["only a committed transition is evidence".into()],
        verification_commands: vec!["git diff --check".into()],
        ..Default::default()
    };
    let request = crate::WorkItemStartDeclaration {
        work_item_id: &id,
        intent: "Bound native activation",
        goal: "Preserve exact activation evidence",
        scope: &["README.md".into()],
        options: &options,
        sources: &[],
        prepare: false,
    };
    let observed = std::rc::Rc::new(std::cell::Cell::new(false));
    crate::evidence_store::BEFORE_IMMUTABLE_DIRECTORY_SYNC.with_borrow_mut(|hook| {
        let witness = witness.clone();
        let prepared = prepared.clone();
        let contract = contract.clone();
        let summary = summary.clone();
        let before_contract = before_contract.clone();
        let before_summary = before_summary.clone();
        let observed = observed.clone();
        *hook = Some(Box::new(move || {
            assert!(
                witness.is_file(),
                "first native publication must be private custody"
            );
            assert!(
                !prepared.exists(),
                "public mirror cannot precede directory sync"
            );
            assert_eq!(fs::read(&contract).unwrap(), before_contract);
            assert_eq!(fs::read(&summary).unwrap(), before_summary);
            observed.set(true);
            panic!("test interruption between private link and directory sync");
        }));
    });
    let interrupted = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        crate::start_work_item_with_preparation(root, &request, &runtime)
    }));
    crate::evidence_store::BEFORE_IMMUTABLE_DIRECTORY_SYNC.with_borrow_mut(|hook| {
        let _ = hook.take();
    });
    assert!(
        interrupted.is_err() && observed.get(),
        "private publication did not reach its first native boundary"
    );
    assert!(!prepared.exists() && !committed.exists());
    assert_eq!(fs::read(&contract).unwrap(), before_contract);
    assert_eq!(fs::read(&summary).unwrap(), before_summary);
    let origin = fs::read(&witness).unwrap();
    let started = crate::start_work_item_with_preparation(root, &request, &runtime).expect(
        "the actual incomplete private publication must re-open and sync before continuing",
    );
    assert_eq!(fs::read(&witness).unwrap(), origin);
    let prepared_bytes = fs::read(&prepared).unwrap();
    let committed_bytes = fs::read(&committed).unwrap();
    let after_contract = fs::read(&contract).unwrap();
    let after_summary = fs::read(&summary).unwrap();
    let prepared_value: Value = serde_json::from_slice(&prepared_bytes).unwrap();
    assert_eq!(
        started["start"]["timestamp"],
        prepared_value["record"]["recordedAt"]
    );

    for (mirror, contract_after, summary_after) in [
        (false, false, false),
        (true, false, false),
        (true, true, false),
        (true, true, true),
    ] {
        if mirror {
            fs::write(&prepared, &prepared_bytes).unwrap();
        } else {
            fs::remove_file(&prepared).unwrap();
        }
        fs::remove_file(&committed).unwrap();
        fs::write(
            &contract,
            if contract_after {
                &after_contract
            } else {
                &before_contract
            },
        )
        .unwrap();
        fs::write(
            &summary,
            if summary_after {
                &after_summary
            } else {
                &before_summary
            },
        )
        .unwrap();
        if mirror {
            let pending_contract = fs::read(&contract).unwrap();
            let pending_summary = fs::read(&summary).unwrap();
            fs::remove_file(&witness).unwrap();
            assert!(crate::start_work_item_with_preparation(root, &request, &runtime).is_err());
            assert!(!witness.exists() && !committed.exists());
            assert_eq!(fs::read(&prepared).unwrap(), prepared_bytes);
            assert_eq!(fs::read(&contract).unwrap(), pending_contract);
            assert_eq!(fs::read(&summary).unwrap(), pending_summary);
            fs::write(&witness, &origin).unwrap();
        }
        if contract_after && !summary_after {
            let old_source = fs::read(root.join("README.md")).unwrap();
            fs::write(root.join("README.md"), b"source moved after custody").unwrap();
            assert!(crate::start_work_item_with_preparation(root, &request, &runtime).is_err());
            assert_eq!(fs::read(&summary).unwrap(), before_summary);
            fs::write(root.join("README.md"), old_source).unwrap();
            let changed = WorkItemStartOptions {
                authority: "missing".into(),
                ..options.clone()
            };
            let unapproved = crate::WorkItemStartDeclaration {
                options: &changed,
                ..request
            };
            assert!(crate::start_work_item_with_preparation(root, &unapproved, &runtime).is_err());
            assert_eq!(fs::read(&summary).unwrap(), before_summary);
            assert_eq!(fs::read(&contract).unwrap(), after_contract);
            assert!(!committed.exists());
        }
        let before_observed_contract = fs::metadata(&contract).unwrap().modified().unwrap();
        let before_observed_summary = fs::metadata(&summary).unwrap().modified().unwrap();
        let resumed = crate::start_work_item_with_preparation(root, &request, &runtime)
            .expect("same custody may replay an exact native prefix");
        assert_eq!(resumed["start"]["workItemId"], id);
        assert_eq!(resumed["start"]["timestamp"], started["start"]["timestamp"]);
        assert_eq!(fs::read(&witness).unwrap(), origin);
        assert_eq!(fs::read(&prepared).unwrap(), prepared_bytes);
        assert_eq!(fs::read(&contract).unwrap(), after_contract);
        assert_eq!(fs::read(&summary).unwrap(), after_summary);
        if contract_after {
            assert_eq!(
                fs::metadata(&contract).unwrap().modified().unwrap(),
                before_observed_contract
            );
        }
        if summary_after {
            assert_eq!(
                fs::metadata(&summary).unwrap().modified().unwrap(),
                before_observed_summary
            );
        }
        let marker: Value = serde_json::from_slice(&fs::read(&committed).unwrap()).unwrap();
        let original_marker: Value = serde_json::from_slice(&committed_bytes).unwrap();
        assert_eq!(marker["preparedDigest"], original_marker["preparedDigest"]);
        let committed_now = fs::read(&committed).unwrap();
        assert!(crate::start_work_item_with_preparation(root, &request, &runtime).is_err());
        assert_eq!(fs::read(&committed).unwrap(), committed_now);
    }
    let good_marker = fs::read(&committed).unwrap();
    fs::remove_file(&committed).unwrap();
    fs::write(&contract, &before_contract).unwrap();
    assert!(crate::start_work_item_with_preparation(root, &request, &runtime).is_err());
    assert_eq!(fs::read(&contract).unwrap(), before_contract);
    assert_eq!(fs::read(&summary).unwrap(), after_summary);
    assert!(!committed.exists());
    fs::write(&contract, &after_contract).unwrap();
    fs::write(&committed, &good_marker).unwrap();
    fs::write(&witness, b"unreadable native custody").unwrap();
    let unreadable = crate::start_work_item_with_preparation(root, &request, &runtime)
        .expect_err("completion must not mask unreadable native custody");
    assert!(
        unreadable.to_string().contains("cockpit-activation-"),
        "{unreadable}"
    );
    assert_eq!(fs::read(&witness).unwrap(), b"unreadable native custody");
    assert_eq!(fs::read(&committed).unwrap(), good_marker);
    fs::write(&witness, &origin).unwrap();

    let peer_parent = tempfile::tempdir().unwrap();
    let peer = peer_parent.path().join("foreign");
    git(
        root,
        &[
            "worktree",
            "add",
            "-b",
            "foreign-activation",
            peer.to_str().unwrap(),
        ],
    );
    let wrong_owner = crate::start_work_item_with_preparation(&peer, &request, &runtime)
        .expect_err("a linked peer cannot consume the original owner's custody");
    assert!(
        wrong_owner.to_string().contains("another Git checkout"),
        "{wrong_owner}"
    );
    assert_eq!(fs::read(&witness).unwrap(), origin);
    assert_eq!(fs::read(&committed).unwrap(), good_marker);
    git(root, &["worktree", "remove", peer.to_str().unwrap()]);
}

#[test]
fn trusted_activation_custody_does_not_retrofit_no_history_or_task_policy() {
    for protected in [false, true] {
        let (fixture, id, runtime) = native_before_activation_fixture();
        let root = fixture.path();
        let common = cockpit_git::GitRepository::discover(root)
            .unwrap()
            .topology()
            .unwrap()
            .common_dir;
        let witness = common.join(format!("cockpit-activation-{id}.json"));
        let active = root.join(".ai/work-items/active");
        let contract = active.join(format!("{id}.contract.json"));
        let summary = active.join(format!("{id}.summary.json"));
        if protected {
            let prior = read_json(&contract);
            crate::amend_work_item_contract_with_runtime(
                root, &id,
                &json!({
                    "schemaVersion":1, "changeId":"fixture-protected-activation",
                    "expectedContractDigest":cockpit_protocol::digest_json(&prior).unwrap(),
                    "reason":"verify the existing Task policy boundary on a disposable planned Work Item",
                    "changes":[{"path":"/governanceProfile","operation":"set","value":{
                        "taskAuthorization":{
                            "schemaVersion":1,"agentActor":"agent:fixture",
                            "authoritySource":"synthetic:activation-test",
                            "allowedActions":["checkpoint","run_preflight","run_verification"],
                            "closeoutActions":[],"expiresAt":null,"publicTarget":null
                        }
                    }}]
                }), "", &runtime
            ).unwrap();
        } else {
            let native_scaffold =
                read_json(common.join(format!("cockpit-scaffold-finish-{id}.json")));
            fs::write(
                &contract,
                serde_json::to_vec_pretty(&native_scaffold["contract"]).unwrap(),
            )
            .unwrap();
            fs::write(
                &summary,
                serde_json::to_vec_pretty(&native_scaffold["summary"]).unwrap(),
            )
            .unwrap();
            fs::remove_dir_all(super::amendment_directory(root, &id)).unwrap();
        }
        let before_summary = fs::read(&summary).unwrap();
        let options = WorkItemStartOptions {
            risk: "normal".into(),
            authority: "authorized".into(),
            acceptance_criteria: vec!["only a committed transition is evidence".into()],
            verification_commands: vec!["git diff --check".into()],
            ..Default::default()
        };
        let request = crate::WorkItemStartDeclaration {
            work_item_id: &id,
            intent: "Bound native activation",
            goal: "Preserve exact activation evidence",
            scope: &["README.md".into()],
            options: &options,
            sources: &[],
            prepare: false,
        };
        crate::start_work_item_with_preparation(root, &request, &runtime)
            .expect("existing ordinary start behavior remains available");
        assert!(!witness.exists());
        let transition = super::activation_directory(root, &id);
        let committed = transition.join("committed.json");
        assert_eq!(committed.exists(), protected);
        if protected {
            fs::remove_file(&committed).unwrap();
        }
        let after_contract = fs::read(&contract).unwrap();
        fs::write(&summary, &before_summary).unwrap();
        assert!(crate::start_work_item_with_preparation(root, &request, &runtime).is_err());
        assert!(!witness.exists() && !committed.exists());
        assert_eq!(fs::read(&contract).unwrap(), after_contract);
        assert_eq!(fs::read(&summary).unwrap(), before_summary);
    }
}

#[test]
fn activation_owner_can_read_its_uncommitted_start_transaction() {
    let (source, id) = portable_activation_transition_fixture();
    let root = source.path();
    git(root, &["reset", "--mixed", "HEAD^"]);

    let history = crate::read_work_item_contract_amendments(root, &id)
        .expect("read the committed amendment history");
    super::validate_transition_chain(root, &id, &history, None)
        .expect("the recorded local owner can read its pending native start transaction");
}

#[cfg(unix)]
#[test]
fn activation_history_timeout_before_spawn_retains_prior_execution_facts() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    let (directory, id) = portable_activation_transition_fixture();
    struct PreserveOnFailure {
        repository: Option<tempfile::TempDir>,
        diagnostics: Option<tempfile::TempDir>,
    }
    impl Drop for PreserveOnFailure {
        fn drop(&mut self) {
            if std::thread::panicking() {
                let repository = self.repository.take().map(tempfile::TempDir::keep);
                let diagnostics = self.diagnostics.take().map(tempfile::TempDir::keep);
                eprintln!(
                    "HISTORY_FIXTURE_PRESERVED repository={repository:?} diagnostics={diagnostics:?}"
                );
            }
        }
    }
    fn save<T: serde::Serialize + ?Sized>(directory: &Path, name: &str, value: &T) {
        let bytes = serde_json::to_vec_pretty(value).expect("serialize actual fixture diagnostic");
        assert!(
            bytes.len() <= 2 * 1024 * 1024,
            "fixture diagnostic exceeds explicit byte budget"
        );
        fs::write(directory.join(name), bytes).expect("save private fixture diagnostic");
    }
    fn observe(
        root: &Path,
        diagnostics: &Path,
        id: &str,
        runtime: &cockpit_protocol::RuntimeContext,
        caller: &cockpit_protocol::TaskAuthorizationCaller,
        stage: &str,
    ) {
        let active = root.join(".ai/work-items/active");
        let pinned = crate::legacy_closeout_source::PinnedRoot::open(&active)
            .expect("pin fixture native record directory");
        let directory = pinned.directory().expect("clone fixture record capability");
        for kind in ["contract", "summary"] {
            let leaf = format!("{id}.{kind}.json");
            let bytes = crate::legacy_closeout_source::read_regular_cap_bounded(
                &directory,
                &leaf,
                &active.join(&leaf),
                128 * 1024,
            )
            .expect("read bounded no-follow actual fixture native record");
            pinned
                .require_current()
                .expect("fixture native directory stays current");
            fs::write(diagnostics.join(format!("{stage}.{kind}.json")), bytes)
                .expect("save exact fixture native record bytes");
        }
        match crate::work_item_status_snapshot_with_runtime(root, id, runtime) {
            Ok(status) => {
                save(
                    diagnostics,
                    &format!("{stage}.action-explanation.json"),
                    &status.action_explanation,
                );
                save(diagnostics, &format!("{stage}.status.json"), &status);
            }
            Err(error) => save(
                diagnostics,
                &format!("{stage}.status-error.json"),
                &error.to_string(),
            ),
        }
        let request = cockpit_protocol::TaskAuthorizationRequest {
            schema_version: 1,
            caller: caller.clone(),
            action: "run_verification".into(),
            paths: Vec::new(),
            public_target: None,
        };
        match crate::assess_task_authorization(root, id, &request, runtime) {
            Ok(assessment) => save(
                diagnostics,
                &format!("{stage}.authorization.json"),
                &assessment,
            ),
            Err(error) => save(
                diagnostics,
                &format!("{stage}.authorization-error.json"),
                &error.to_string(),
            ),
        }
    }
    let directory = PreserveOnFailure {
        repository: Some(directory),
        diagnostics: Some(
            tempfile::Builder::new()
                .prefix("history-fixture-diagnostic-")
                .tempdir()
                .expect("own private out-of-repository diagnostic directory"),
        ),
    };
    let root = directory
        .repository
        .as_ref()
        .expect("owned fixture repository")
        .path();
    let diagnostics = directory
        .diagnostics
        .as_ref()
        .expect("owned fixture diagnostics")
        .path();
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: "1.0.1-test".into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"portable activation fixture"),
    };
    let contract_path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let current = read_json(&contract_path);
    crate::amend_work_item_contract_with_runtime(
        root,
        &id,
        &json!({
            "schemaVersion":1, "changeId":"history-timeout-task-policy",
            "expectedContractDigest":cockpit_protocol::digest_json(&current).unwrap(),
            "reason":"isolated native authorization history failure regression",
            "changes":[{"path":"/governanceProfile","operation":"set","value":{
                "taskAuthorization":{
                    "schemaVersion":1,"agentActor":"agent:history-test",
                    "authoritySource":"synthetic:history-timeout-test",
                    "allowedActions":["checkpoint","run_preflight","run_verification"],
                    "closeoutActions":[],"expiresAt":"2099-01-01T00:00:00Z","publicTarget":null
                }
            }},{"path":"/verification","operation":"add","value":"git status --short"}]
        }),
        "",
        &runtime,
    )
    .unwrap();
    crate::preflight_work_item_with_runtime(root, &contract_path, &runtime).unwrap();
    let current = read_json(&contract_path);
    let summary = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls_with_runtime(
        root,
        &id,
        &json!({"decisionEvidence":{
            "schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review",
            "workItemId":id,"repositoryId":crate::repository_id(root),
            "contractDigest":cockpit_protocol::digest_json(&current).unwrap(),
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":chrono::Utc::now().to_rfc3339(),"recordedBy":"agent:test-recorder",
            "reason":"Synthetic isolated owner confirmation; no external human identity claim."
        }}),
        &runtime,
    )
    .unwrap();
    let caller = cockpit_protocol::TaskAuthorizationCaller {
        schema_version: 1,
        actor: "agent:history-test".into(),
        authority_source: "synthetic:history-timeout-test".into(),
        assurance: cockpit_protocol::AssuranceLevel::SelfDeclared,
    };
    observe(root, diagnostics, &id, &runtime, &caller, "before-refresh");
    let refreshed =
        crate::preflight_work_item_with_task_authorization(root, &contract_path, &runtime, &caller);
    match &refreshed {
        Ok(preflight) => save(diagnostics, "actual-preflight-result.json", preflight),
        Err(error) => save(
            diagnostics,
            "actual-preflight-error.json",
            &error.to_string(),
        ),
    }
    refreshed.expect("refresh native preflight with the active fixture caller");
    observe(
        root,
        diagnostics,
        &id,
        &runtime,
        &caller,
        "before-checkpoint",
    );
    let checkpoint = crate::checkpoint_work_item_with_caller(root, &id, &runtime, Some(&caller));
    match &checkpoint {
        Ok(receipt) => save(diagnostics, "actual-checkpoint-result.json", receipt),
        Err(error) => save(
            diagnostics,
            "actual-checkpoint-error.json",
            &error.to_string(),
        ),
    }
    let checkpoint = checkpoint.expect("native checkpoint before the first verification");
    observe(
        root,
        diagnostics,
        &id,
        &runtime,
        &caller,
        "after-checkpoint",
    );
    assert_eq!(checkpoint.state, "checkpointed");
    let admission = crate::work_item_status_snapshot_with_runtime(root, &id, &runtime)
        .expect("read the actual checkpointed action admission");
    assert!(
        admission
            .safe_actions
            .iter()
            .any(|action| action == "run_verification"),
        "fixture must enter normal verification admission: {admission:?}"
    );
    let command = crate::RepositoryVerificationRequest {
        node_id: "project-command-0".into(),
        program: "git".into(),
        args: vec!["diff".into(), "--check".into()],
        scope: vec!["**".into()],
        stage: "task".into(),
        runner: "local".into(),
        runtime_digest: runtime.runtime_digest.to_string(),
        base_commit: crate::declared_verification_fixture::declared_base_revision(root, &id),
        workers: 1,
        work_item_id: Some(id.clone()),
        timeout_seconds: None,
        policy: crate::RepositoryVerificationPolicy::NeverReuse,
    };
    let mut second = command.clone();
    second.node_id = "project-command-1".into();
    second.args = vec!["status".into(), "--short".into()];
    let snapshot = cockpit_git::GitRepository::discover(root)
        .unwrap()
        .snapshot()
        .unwrap();
    let requests = [command.clone(), second.clone()];
    let plans = requests
        .iter()
        .map(|request| {
            let plan = crate::plan_repository_verification_action(root, request, &snapshot, 1);
            match &plan {
                Ok(value) => save(
                    diagnostics,
                    &format!("actual-plan-{}.json", request.node_id),
                    value,
                ),
                Err(error) => save(
                    diagnostics,
                    &format!("actual-plan-{}-error.json", request.node_id),
                    &error.to_string(),
                ),
            }
            plan.unwrap()
        })
        .collect::<Vec<_>>();
    save(
        diagnostics,
        "actual-plan-route.json",
        &json!({
            "stage":command.stage, "runner":command.runner, "program":command.program,
            "args":command.args, "runtimeDigest":command.runtime_digest,
            "baseCommit":command.base_commit, "workItemId":command.work_item_id,
            "requestTimeoutSeconds":command.timeout_seconds, "workers":command.workers,
            "scope":command.scope, "plans":plans,
        }),
    );
    let run_checkpoint =
        crate::VerificationRunCheckpoint::prepare(root, &requests, &plans, &snapshot, &runtime)
            .unwrap();
    observe(
        root,
        diagnostics,
        &id,
        &runtime,
        &caller,
        "before-first-command",
    );
    let frozen_plan = crate::declared_verification_fixture::freeze_declared_plan(
        root,
        &requests,
        &runtime,
        Some(&caller),
    )
    .unwrap();
    let first = crate::declared_verification_fixture::run_in_declared_plan(
        root,
        &frozen_plan,
        &command,
        &runtime,
        Some(&caller),
        |_, _, _| Ok(()),
    );
    match &first {
        Ok(run) => save(diagnostics, "actual-first-receipt.json", &run.receipt),
        Err(error) => save(diagnostics, "actual-first-error.json", &error.to_string()),
    }
    observe(
        root,
        diagnostics,
        &id,
        &runtime,
        &caller,
        "after-first-command",
    );
    let first = first.expect("real authorized first child");
    assert!(
        first.receipt.passed,
        "actual first receipt: {}",
        serde_json::to_string(&first.receipt).expect("actual first receipt JSON")
    );
    assert_eq!(first.receipt.nodes_executed, 1);
    assert!(first.receipt.execution_records[0].spawned);
    assert_eq!(first.receipt.execution_records[0].exit_code, Some(0));
    let starts = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&starts);
    super::ACTIVATION_HISTORY_FAILURE.with_borrow_mut(|slot| {
        *slot = Some(cockpit_git::GitError::CommandTimeout { timeout_ms: 9981 })
    });
    let error = crate::declared_verification_fixture::run_in_declared_plan(
        root,
        &frozen_plan,
        &second,
        &runtime,
        Some(&caller),
        move |_, _, started| {
            if started {
                observed.fetch_add(1, Ordering::SeqCst);
            }
            Ok(())
        },
    )
    .expect_err("the real activation authorization path must reject a bounded-history timeout");
    assert!(
        super::ACTIVATION_HISTORY_FAILURE.with_borrow(|slot| slot.is_none()),
        "fault must be consumed at the intended history boundary"
    );
    let diagnostic = error.to_string();
    assert!(
        diagnostic.contains("activation-transition/prepared.json"),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("cannot prove committed activation history"),
        "{diagnostic}"
    );
    assert!(diagnostic.contains("9981ms"), "{diagnostic}");
    assert_eq!(
        starts.load(Ordering::SeqCst),
        0,
        "authorization failure must not start the second child"
    );
    let partial = run_checkpoint
        .record_interrupted(
            &[&first.receipt],
            &[(second.node_id, diagnostic)],
            &[],
            "worker",
            "bounded activation history lookup failed",
        )
        .unwrap();
    assert_eq!(partial["passed"], false);
    assert_eq!(partial["completedNodes"], json!(["project-command-0"]));
    assert_eq!(partial["unavailableNodes"][0]["executionState"], "unknown");
    let facts = fs::read_dir(root.join(".ai/evidence"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(&format!("{id}.verification-attempt."))
        })
        .map(|entry| read_json(entry.path()))
        .collect::<Vec<_>>();
    assert!(facts.iter().any(|fact| fact == &partial));
    assert!(
        facts
            .iter()
            .any(|fact| fact["state"] == "node_execution_completed"
                && fact["executionRecords"][0]["nodeId"] == "project-command-0")
    );
    assert!(
        !facts
            .iter()
            .any(|fact| fact["commands"][0]["nodeId"] == "project-command-1"
                && fact["kind"] == "verification_execution_checkpoint"),
        "second node never reached executor preparation"
    );
    assert!(
        !root
            .join(format!(".ai/evidence/{id}.verification.json"))
            .exists()
    );
}

#[test]
fn foreign_checkout_cannot_read_an_uncommitted_activation_transaction() {
    let (source, id) = portable_activation_transition_fixture();
    let source_root = source.path();
    git(source_root, &["reset", "--mixed", "HEAD^"]);

    let clone_temp = fixture_clone_destination(&source);
    let clone_root = clone_temp.path();
    git(
        source_root,
        &[
            "clone",
            "--quiet",
            "--no-local",
            "--config",
            "core.autocrlf=false",
            source_root.to_str().expect("source path"),
            clone_root.to_str().expect("clone path"),
        ],
    );
    assert_portable_fixture_clone(source_root, clone_root);
    let source_activation = source_root.join(format!(".ai/evidence/{id}.activation-transition"));
    let clone_activation = clone_root.join(format!(".ai/evidence/{id}.activation-transition"));
    fs::create_dir_all(&clone_activation).expect("create isolated activation directory");
    for file_name in ["prepared.json", "committed.json"] {
        fs::copy(
            source_activation.join(file_name),
            clone_activation.join(file_name),
        )
        .expect("copy the uncommitted activation bytes");
    }

    let history = crate::read_work_item_contract_amendments(clone_root, &id)
        .expect("read the clone's committed amendment history");
    let error = super::validate_transition_chain(clone_root, &id, &history, None)
        .expect_err("a foreign checkout must not accept another owner's uncommitted record");
    assert!(
        error.to_string().contains("no committed introduction"),
        "{error}"
    );
}

#[test]
fn local_owner_must_match_the_first_committed_activation_bytes() {
    let (source, id) = portable_activation_transition_fixture();
    let root = source.path();
    let directory = root.join(format!(".ai/evidence/{id}.activation-transition"));
    let prepared_path = directory.join("prepared.json");
    let committed_path = directory.join("committed.json");
    let mut prepared = read_json(&prepared_path);
    prepared["record"]["runtime"]["runtimeVersion"] = json!("resealed altered runtime");
    let prepared_digest =
        super::record_digest(&prepared["record"], &prepared_path).expect("digest altered record");
    prepared["recordDigest"] = serde_json::to_value(&prepared_digest).unwrap();
    let mut committed = read_json(&committed_path);
    committed["preparedDigest"] = serde_json::to_value(prepared_digest).unwrap();
    fs::write(
        &prepared_path,
        serde_json::to_vec(&prepared).expect("serialize altered prepared record"),
    )
    .expect("write resealed prepared record");
    fs::write(
        &committed_path,
        serde_json::to_vec(&committed).expect("serialize altered commit record"),
    )
    .expect("write resealed commit record");

    let history = crate::read_work_item_contract_amendments(root, &id)
        .expect("read committed amendment history");
    let error = super::validate_transition_chain(root, &id, &history, None)
        .expect_err("the local owner cannot rewrite records after their committed introduction");
    assert!(
        error
            .to_string()
            .contains("bytes differ from their first committed introduction"),
        "{error}"
    );
}

#[test]
fn knowledge_scope_advisory_failure_does_not_block_native_amendment() {
    assert_optional_scope_advisory_failure(false);
}

#[test]
fn knowledge_scope_advisory_failure_and_stale_review_do_not_rebase_scope() {
    assert_optional_scope_advisory_failure(true);
}

fn assert_optional_scope_advisory_failure(stale: bool) {
    let directory = repository();
    let root = directory.path();
    git(
        root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "--allow-empty",
            "-qm",
            "scope advice baseline",
        ],
    );
    let id = "WI-OPTIONAL-SCOPE-ADVICE";
    start_work_item_with_options(
        root,
        id,
        "scope advice fixture",
        "commit the native scope",
        &["src/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let summary = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"synthetic scope advice"),
    };
    let initial =
        crate::preflight_work_item_with_runtime_report(root, &contract, &runtime).unwrap();
    assert!(initial.decision.human_decision_request.is_none());
    assert!(
        initial.decision.blockers.is_empty(),
        "{:?}",
        initial.decision.blockers
    );
    assert_ne!(initial.decision.state, cockpit_core::DecisionState::Red);
    assert!(read_json(&summary)["knowledgeScopeRecommendationState"]["admittedScope"].is_string());
    let original_summary = fs::read(&summary).unwrap();
    let change = json!({"scopeAppend":["docs/design.md"]});
    set_amendment_failpoint(AmendmentFailpoint::SummaryProjected);
    let receipt =
        amend_work_item_contract_with_runtime(root, id, &change, "fixture scope", &runtime)
            .expect("optional advisory failure is not an amendment failure");
    let committed = read_work_item_contract_amendments(root, id).unwrap();
    assert_eq!(committed.len(), 1);
    assert_eq!(
        receipt["newContractDigest"],
        json!(committed[0].new_contract_digest)
    );
    assert_eq!(
        receipt["newContractDigest"],
        json!(crate::contract_digest(&contract).unwrap())
    );
    assert!(
        read_json(&contract)["scope"]
            .as_array()
            .unwrap()
            .contains(&json!("docs/design.md"))
    );
    assert_eq!(fs::read(&summary).unwrap(), original_summary);
    assert_eq!(
        amend_work_item_contract_with_runtime(root, id, &change, "fixture scope", &runtime)
            .unwrap(),
        receipt
    );
    let pending =
        crate::preflight_work_item_with_runtime_report(root, &contract, &runtime).unwrap();
    assert!(pending.decision.human_decision_request.is_some());
    assert!(
        serde_json::to_value(pending.execution_checklist)
            .unwrap()
            .get("knowledgeRecommendation")
            .is_none()
    );
    let approve_current = || {
        let value = read_json(&summary);
        crate::record_work_item_governance_controls_with_runtime(
            root, id, &json!({"decisionEvidence": {
                "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
                "workItemId": id, "repositoryId": crate::repository_id(root),
                "contractDigest": value["preflightContractDigest"],
                "preflightDecisionDigest": value["preflightDecisionDigest"],
                "repositorySnapshotDigest": value["preflightRepositorySnapshotDigest"],
                "recordedBy": "human:Fixture", "recordedAt": chrono::Utc::now().to_rfc3339(),
                "reason": "approve exact synthetic amendment"
            }}), &runtime,
        ).unwrap()
    };
    if stale {
        fs::create_dir(root.join("src")).unwrap();
        fs::write(
            root.join("src/actual.txt"),
            "changed source within both scopes\n",
        )
        .unwrap();
        git(root, &["add", "--", "src/actual.txt"]);
        git(
            root,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "new source snapshot",
            ],
        );
    }
    assert!(approve_current().get("knowledgeRecommendation").is_none());
    let original: Value = serde_json::from_slice(&original_summary).unwrap();
    assert_eq!(
        read_json(&summary)["knowledgeScopeRecommendationState"]["admittedScope"]
            == original["knowledgeScopeRecommendationState"]["admittedScope"],
        stale,
        "only a genuinely current review may move the baseline without an advisory"
    );
    amend_work_item_contract_with_runtime(
        root,
        id,
        &json!({"outOfScopeAppend":["docs/design.md"]}),
        "retain the original effective scope",
        &runtime,
    )
    .unwrap();
    let current =
        crate::preflight_work_item_with_runtime_report(root, &contract, &runtime).unwrap();
    assert!(current.decision.human_decision_request.is_some());
    let scoped = approve_current();
    if stale {
        assert!(
            scoped.get("knowledgeRecommendation").is_none(),
            "{scoped:#}"
        );
    } else {
        assert_eq!(
            scoped["knowledgeRecommendation"]["contextWorkItemId"], id,
            "{scoped:#}"
        );
        assert!(scoped["knowledgeRecommendation"]["scopeTransitionId"].is_string());
    }
    assert_eq!(
        read_work_item_contract_amendments(root, id).unwrap().len(),
        2
    );
}

fn start_amendment_fixture(root: &Path, work_item_id: &str) -> PathBuf {
    start_work_item_with_options(
        root,
        work_item_id,
        "exercise amendment interruption recovery",
        "preserve one auditable plan change across a process interruption",
        &["crates/cockpit-repository/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["the transaction recovers exactly once".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start Work Item");
    root.join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"))
}

fn start_checkpointed(root: &Path, work_item_id: &str) -> PathBuf {
    let contract = start_amendment_fixture(root, work_item_id);
    preflight_work_item(root, &contract).expect("preflight");
    checkpoint_work_item(root, work_item_id).expect("checkpoint");
    contract
}

#[test]
fn amendment_fixture_without_committed_head_keeps_checkpoint_blocked() {
    let directory = repository();
    let root = directory.path();
    let work_item_id = "WI-UNBORN-AMENDMENT";
    let contract = start_amendment_fixture(root, work_item_id);
    assert_eq!(read_json(&contract)["baseRevision"], "unborn");
    let decision = preflight_work_item(root, &contract).expect("observe unborn preflight");
    assert_eq!(decision.state, cockpit_core::DecisionState::Red);
    assert!(
        decision
            .blockers
            .iter()
            .any(|blocker| blocker == "scope_path_evidence_unavailable"),
        "{decision:?}"
    );
    let summary = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let before = fs::read(&summary).expect("read red Summary");
    let refusal = checkpoint_work_item(root, work_item_id).expect_err("unborn checkpoint");
    assert!(
        refusal
            .to_string()
            .contains("checkpoint requires a recorded non-red preflight")
    );
    assert_eq!(
        fs::read(summary).expect("read preserved red Summary"),
        before
    );
}

fn read_json(path: impl AsRef<Path>) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read JSON file")).expect("valid JSON")
}

#[test]
fn committed_activation_transition_is_readable_from_a_detached_clone_but_not_written_there() {
    let (source, id) = portable_activation_transition_fixture();
    let source_root = source.path();
    let clone_temp = fixture_clone_destination(&source);
    let clone_root = clone_temp.path();
    git(
        source_root,
        &[
            "clone",
            "--quiet",
            "--no-local",
            "--config",
            "core.autocrlf=false",
            source_root.to_str().expect("source path"),
            clone_root.to_str().expect("clone path"),
        ],
    );
    assert_portable_fixture_clone(source_root, clone_root);
    git(clone_root, &["checkout", "--detach", "--quiet", "HEAD"]);

    let history = crate::read_work_item_contract_amendments(clone_root, &id)
        .expect("read the clone's committed amendment history");
    super::validate_transition_chain(clone_root, &id, &history, None)
        .expect("committed historical owner should be readable from another detached checkout");

    let directory = clone_root.join(format!(".ai/evidence/{id}.activation-transition"));
    let prepared_path = directory.join("prepared.json");
    let committed_path = directory.join("committed.json");
    let prepared: super::PreparedActivationTransition =
        super::read_typed_record(&prepared_path).expect("read exact prepared record");
    let committed_before = fs::read(&committed_path).expect("committed bytes");
    let error = super::commit_activation_transition(clone_root, &id, &prepared)
        .expect_err("a clone may read history but cannot write as the recorded owner");
    assert!(
        error
            .to_string()
            .contains("activation owner requires a named branch"),
        "{error}"
    );
    assert_eq!(fs::read(&committed_path).unwrap(), committed_before);

    let original_prepared = fs::read(&prepared_path).unwrap();
    let original_committed = fs::read(&committed_path).unwrap();
    for field in ["owner", "repository", "work_item"] {
        let mut altered = read_json(&prepared_path);
        match field {
            "owner" => {
                altered["record"]["owner"]["worktreePath"] = json!("/spoofed/checkout");
            }
            "repository" => altered["record"]["repositoryId"] = json!("sha256:foreign"),
            "work_item" => altered["record"]["workItemId"] = json!("WI-FOREIGN"),
            _ => unreachable!(),
        }
        let altered_digest = super::record_digest(&altered["record"], &prepared_path)
            .expect("reseal altered prepared record");
        altered["recordDigest"] = serde_json::to_value(&altered_digest).unwrap();
        let mut altered_commit = read_json(&committed_path);
        altered_commit["preparedDigest"] = serde_json::to_value(altered_digest).unwrap();
        fs::write(&prepared_path, serde_json::to_vec(&altered).unwrap())
            .expect("write isolated tampered prepared fixture");
        fs::write(
            &committed_path,
            serde_json::to_vec(&altered_commit).unwrap(),
        )
        .expect("write internally consistent isolated commit fixture");
        let error = super::validate_transition_chain(clone_root, &id, &history, None)
            .expect_err("re-sealed foreign bindings must not replace committed blobs");
        assert!(
            error
                .to_string()
                .contains("bytes differ from their first committed introduction"),
            "field={field}: {error}"
        );
        fs::write(&prepared_path, &original_prepared).expect("restore exact prepared bytes");
        fs::write(&committed_path, &original_committed).expect("restore exact committed bytes");
    }
}

fn material_profile_amendment_fixture(
    work_item_id: &str,
) -> (
    tempfile::TempDir,
    cockpit_protocol::RuntimeContext,
    PathBuf,
    PathBuf,
    PathBuf,
    Vec<u8>,
    Value,
    Value,
) {
    let directory = tempfile::tempdir().expect("repository tempdir");
    let root = directory.path();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(root)
            .status()
            .expect("git init")
            .success()
    );
    git(root, &["config", "--local", "core.autocrlf", "false"]);
    fs::write(root.join("README.md"), "baseline\n").expect("README");
    assert!(
        Command::new("git")
            .args(["add", "README.md"])
            .current_dir(root)
            .status()
            .expect("git add baseline")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "baseline",
            ])
            .current_dir(root)
            .status()
            .expect("commit baseline")
            .success()
    );
    let base_revision = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(root)
        .output()
        .expect("read baseline revision");
    assert!(base_revision.status.success());
    let base_revision = String::from_utf8(base_revision.stdout)
        .expect("UTF-8 baseline revision")
        .trim()
        .to_owned();
    attach(root).expect("attach repository");
    fs::create_dir_all(root.join("src")).expect("source directory");
    fs::write(
        root.join("src/material.rs"),
        "fn material() -> String { let mut x = String::from(\"token\"); x.push_str(\"ization\"); x }\n",
    )
    .expect("committed reviewable Rust material");
    assert!(
        Command::new("git")
            .args(["add", "README.md", "src/material.rs"])
            .current_dir(root)
            .status()
            .expect("git add fixture source")
            .success()
    );
    assert!(
        Command::new("git")
            .args([
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "commit",
                "-qm",
                "material review fixture",
            ])
            .current_dir(root)
            .status()
            .expect("commit source")
            .success()
    );

    let mut contract: cockpit_protocol::Contract = serde_json::from_value(json!({
        "protocolVersion": 1,
        "repositoryId": crate::repository_id(root).to_string(),
        "workItemId": work_item_id,
        "intent": "review bounded committed material",
        "goal": "retain exact material evidence across an interrupted profile amendment",
        "scope": ["README.md", "src/material.rs"],
        "outOfScope": [],
        "risk": "high",
        "authority": "authorized",
        "acceptanceCriteria": ["preserve an exact profile transition during retry"],
        "requiredEvidenceClasses": [],
        "baseRevision": base_revision,
        "projectProfileDigest": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
        "repositorySnapshotDigest": "sha256:0000000000000000000000000000000000000000000000000000000000000000"
    }))
    .expect("fixture Contract");
    let project: Value = read_json(root.join(".ai/project.json"));
    contract.project_profile_digest = project["profileDigest"]
        .as_str()
        .expect("project profile digest")
        .parse()
        .expect("typed project profile digest");
    contract.governance_profile = Some(json!({
        "materialInspectionReview": {
            "schemaVersion": 1,
            "permittedUnknown": "repository_material_inspection_unavailable",
            "permittedCause": "readable_committed_rust_syntax_unknown",
            "assurance": "self_declared",
            "reviewerActor": "agent:fixture",
            "authoritySource": "user:synthetic profile transition fixture",
            "acceptResidualRisk": true
        }
    }));
    contract.required_runtime_capabilities =
        vec![cockpit_protocol::MATERIAL_INSPECTION_REVIEW_CAPABILITY.into()];
    let contract_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    let summary_path = root
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.summary.json"));
    let mut persisted_contract = serde_json::to_value(&contract).expect("Contract value");
    persisted_contract["predecessorWorkItemId"] = Value::Null;
    persisted_contract["predecessorContractDigest"] = Value::Null;
    persisted_contract["recoveryDecisionPath"] = Value::Null;
    fs::write(
        &contract_path,
        serde_json::to_vec_pretty(&persisted_contract).expect("Contract JSON"),
    )
    .expect("write active fixture Contract");
    fs::write(
        &summary_path,
        serde_json::to_vec_pretty(&json!({
            "workItemId": work_item_id,
            "state": "implementation_active",
            "checkpointCount": 0,
            "createdAt": "2026-10-07T00:00:00Z"
        }))
        .expect("Summary JSON"),
    )
    .expect("write active fixture Summary");

    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: "1.0.1-test".into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(
            b"profile-transition-amendment-failpoint",
        ),
    };
    preflight_work_item_with_runtime(root, &contract_path, &runtime)
        .expect("preflight current material profile");
    let request = plan_work_item_material_review(root, work_item_id)
        .expect("plan current reviewable syntax Unknown");
    let input: cockpit_protocol::MaterialInspectionReviewDecisionInput =
        serde_json::from_value(json!({
            "schemaVersion": 1,
            "decision": "accept_permitted_unknowns",
            "requestDigest": request.request_digest,
            "reviewerActor": "agent:fixture",
            "authoritySource": "user:synthetic profile transition fixture",
            "assurance": "self_declared",
            "evidenceRefs": [{
                "path": "docs/review-evidence.md",
                "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000000"
            }],
            "rationale": "Review only this isolated syntax Unknown.",
            "residualRisk": "The isolated scanner does not parse this Rust syntax."
        }))
        .expect("typed self-declared material review input");
    record_work_item_material_review(root, work_item_id, &input, &runtime)
        .expect("write the exact prior test receipt");
    let summary = read_json(&summary_path);
    let pointer = summary["materialReviewReceipt"].clone();
    let old_sidecar_path = root.join(pointer["path"].as_str().expect("sidecar path"));
    let old_sidecar_bytes = fs::read(&old_sidecar_path).expect("old receipt sidecar");
    let old_contract_digest =
        cockpit_protocol::digest_json(&read_json(&contract_path)).expect("Contract digest");
    let request = json!({
        "schemaVersion": 1,
        "changeId": format!("{work_item_id}-profile-transition-retry"),
        "expectedContractDigest": old_contract_digest,
        "reason": "preserve exact prior material review through a typed profile change",
        "changes": [{
            "path": "/governanceProfile/materialInspectionReview/reviewerActor",
            "operation": "replace",
            "value": "agent:fixture-updated"
        }]
    });
    (
        directory,
        runtime,
        contract_path,
        summary_path,
        old_sidecar_path,
        old_sidecar_bytes,
        pointer,
        request,
    )
}

#[test]
fn resource_binding_preserves_existing_capabilities_in_zero_history() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-CAPS";
    start_work_item_with_options(
        root,
        id,
        "capability fixture",
        "preserve capability bytes",
        &["crates/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["capabilities remain unchanged".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let path = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let mut contract = read_json(&path);
    contract["requiredRuntimeCapabilities"] = json!(["work-item-environment-drift"]);
    fs::write(&path, serde_json::to_vec_pretty(&contract).unwrap()).unwrap();
    preflight_work_item(root, &path).expect("preflight");
    crate::checkpoint_work_item(root, id).expect("checkpoint");
    let summary = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root,id,&json!({"decisionEvidence":{"schemaVersion":1,"decisionId":"contract-preflight-review","decision":"confirm_review","workItemId":id,"repositoryId":crate::repository_id(root),"contractDigest":crate::contract_digest(&path).unwrap(),"preflightDecisionDigest":summary["preflightDecisionDigest"],"repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],"recordedAt":chrono::Utc::now().to_rfc3339(),"recordedBy":"human:fixture","reason":"synthetic owner review"}})).expect("review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor synthetic review",
        ],
    );
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    crate::plan_resource_finalization(root, id, &context).expect("resource binding");
    super::read_work_item_contract_amendments(root, id).expect("replay journal");
    assert_eq!(
        read_json(&path)["requiredRuntimeCapabilities"],
        json!(["work-item-environment-drift"])
    );
}

#[test]
fn resource_preflight_proof_identity_includes_snapshot_when_raw_decision_matches() {
    let source = repository();
    let root = source.path();
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["commit", "--quiet", "--allow-empty", "-m", "base"]);
    let contract = cockpit_core::Digest::sha256_bytes(b"contract");
    let first = cockpit_core::Digest::sha256_bytes(b"source one");
    let second = cockpit_core::Digest::sha256_bytes(b"source two");
    let value = json!({"governanceDecision":{"state":"green"},"resourceTransition":{"contractDigest":contract,"resourceJournalDigest":cockpit_core::Digest::sha256_bytes(b"journal")}});
    super::resource_transition_record_preflight_proof(root, "WI-PROOF", &contract, &first, &value)
        .unwrap();
    super::resource_transition_record_preflight_proof(root, "WI-PROOF", &contract, &second, &value)
        .expect("different snapshots must create distinct immutable proofs");
}

#[test]
fn resource_preflight_proof_reuses_committed_bytes_in_another_checkout() {
    let source = repository();
    let root = source.path();
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    std::fs::write(root.join(".gitattributes"), b"/.ai/** -text\n").unwrap();
    git(root, &["add", "--", ".gitattributes"]);
    git(root, &["add", "-f", "--", ".ai"]);
    git(
        root,
        &["commit", "--quiet", "--allow-empty", "-m", "fixture base"],
    );
    let contract = cockpit_core::Digest::sha256_bytes(b"contract");
    let snapshot = cockpit_core::Digest::sha256_bytes(b"snapshot");
    let value = json!({"governanceDecision":{"state":"green"},"resourceTransition":{"contractDigest":contract,"resourceJournalDigest":cockpit_core::Digest::sha256_bytes(b"journal")}});
    super::resource_transition_record_preflight_proof(
        root, "WI-PROOF", &contract, &snapshot, &value,
    )
    .unwrap();
    git(
        root,
        &[
            "add",
            "-f",
            "--",
            ".ai/evidence/WI-PROOF.resource-preflight",
        ],
    );
    git(root, &["commit", "--quiet", "-m", "anchor proof"]);
    let dest = fixture_clone_destination(&source);
    let clone = dest.path();
    git(
        root,
        &[
            "-c",
            "core.autocrlf=true",
            "clone",
            "--quiet",
            "--no-local",
            root.to_str().unwrap(),
            clone.to_str().unwrap(),
        ],
    );
    super::resource_transition_record_preflight_proof(
        clone, "WI-PROOF", &contract, &snapshot, &value,
    )
    .expect("committed proof is portable and idempotent");
}

#[test]
fn resource_binding_uncheckpointed_same_context_replay_preserves_history() {
    let directory = repository();
    let root = directory.path();
    let id = "WI-RESOURCE-REPLAY";
    start_work_item_with_options(
        root,
        id,
        "replay",
        "prove same resource replay",
        &["crates/**".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["same resource remains bound".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    crate::plan_resource_finalization(root, id, &context).expect("first binding");
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["extra/**"]}),
        "bounded plan change",
    )
    .expect("amend");
    let contract = root.join(format!(".ai/work-items/active/{id}.contract.json"));
    let before = fs::read(&contract).unwrap();
    crate::plan_resource_finalization(root, id, &context).expect("same context replay");
    assert_eq!(fs::read(&contract).unwrap(), before);
}

#[test]
fn request_binding_accepts_native_resource_binding_before_first_amendment() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    crate::set_resource_context_on_active_contract(root, id, &context)
        .expect("construct a legacy unjournaled binding fixture");
    preflight_work_item(root, &contract_path).expect("bound preflight");
    let approved = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    let bound_digest = crate::contract_digest(&contract_path).unwrap();
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": approved["preflightDecisionDigest"],
        "repositorySnapshotDigest": approved["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval of exact PR binding"
    }})).expect("record bound human review");
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["extra/**"]}),
        "bounded fix",
    )
    .expect("native amendment");
    let summary = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    let digest = crate::contract_digest(&contract_path).expect("current Contract digest");
    assert!(
        super::current_amendment_review_request_available(
            root,
            id,
            &digest,
            &summary,
            "checkpointed"
        )
        .expect("check amended review request"),
        "legitimate PR binding must not block new review"
    );
    preflight_work_item(root, &contract_path).expect("first amended preflight");
    let approved = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": approved["preflightDecisionDigest"],
        "repositorySnapshotDigest": approved["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval of first amendment"
    }})).expect("record first amendment review");
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["later/**"]}),
        "second bounded fix",
    )
    .expect("second native amendment");
    let summary = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    let digest = crate::contract_digest(&contract_path).unwrap();
    assert!(
        super::current_amendment_review_request_available(
            root,
            id,
            &digest,
            &summary,
            "checkpointed"
        )
        .expect("check second amended review request"),
        "second legitimate amendment must not be blocked"
    );
    let reviewed_path = fs::read_dir(root.join(".ai/decisions"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            fs::read(path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .is_some_and(|value| value["contractDigest"] == json!(bound_digest))
        })
        .expect("bound review receipt");
    let mut tampered = read_json(&reviewed_path);
    tampered["reason"] = json!("modified after review");
    fs::write(&reviewed_path, serde_json::to_vec(&tampered).unwrap()).unwrap();
    assert_ne!(
        crate::governance_controls::preflight_decision_evidence_state(root, id, &digest),
        crate::governance_controls::PreflightDecisionEvidenceState::Valid,
        "old review cannot authorize the current Contract"
    );
    let forged_digest = super::record_digest(&tampered, &reviewed_path)
        .unwrap()
        .to_string();
    let forged_path = root.join(".ai/decisions").join(format!(
        "{id}.preflight-review.{}.json",
        forged_digest.trim_start_matches("sha256:")
    ));
    fs::write(forged_path, serde_json::to_vec(&tampered).unwrap()).unwrap();
    assert_ne!(
        crate::governance_controls::preflight_decision_evidence_state(root, id, &digest),
        crate::governance_controls::PreflightDecisionEvidenceState::Valid,
        "rehashing an old review must not authorize the current Contract"
    );
    let pending = preflight_work_item(root, &contract_path).expect("request current review");
    assert_eq!(
        pending.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
    let snapshot = cockpit_git::GitRepository::discover(root)
        .unwrap()
        .snapshot()
        .unwrap();
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: "1.0.1-test".into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"fresh-review-fixture"),
    };
    let error = crate::check_verification_preconditions(root, id, &runtime, &snapshot)
        .expect_err("verification requires current human review");
    assert!(
        error
            .to_string()
            .contains("contract_amendment_policy_review_required"),
        "{error}"
    );
    let guarded =
        crate::require_verification_preconditions_with_caller(root, id, &runtime, &snapshot, None);
    assert!(
        guarded.is_err(),
        "the CLI admission boundary must reject unreviewed verification"
    );
    assert!(
        crate::checkpoint_work_item(root, id).is_err(),
        "unreviewed checkpoint must not be accepted"
    );
    assert!(
        crate::finish_work_item_with_runtime(root, id, &runtime).is_err(),
        "unreviewed finish must not be accepted"
    );
}

#[test]
fn resource_binding_zero_history_requires_new_review() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "commit synthetic owner review",
        ],
    );
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let bound = preflight_work_item(root, &contract_path).expect("bound preflight");
    assert_eq!(
        bound.review_state.as_deref(),
        Some("needs_human_confirmation"),
        "binding after checkpoint must invalidate old review"
    );
}

#[test]
fn resource_binding_requires_committed_owner_review() {
    let directory = repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(
        root,
        &["commit", "--quiet", "--allow-empty", "-m", "fixture base"],
    );
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    assert!(
        crate::plan_resource_finalization(root, id, &context).is_err(),
        "uncommitted review must not authorize binding"
    );
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(root, &["commit", "--quiet", "-m", "anchor owner review"]);
    crate::plan_resource_finalization(root, id, &context)
        .expect("native PR binding after committed review");
    let bound = preflight_work_item(root, &contract_path).expect("bound preflight");
    assert_eq!(
        bound.review_state.as_deref(),
        Some("needs_human_confirmation"),
        "binding after checkpoint must invalidate old review"
    );
    git(
        root,
        &[
            "add",
            "-f",
            "--",
            &format!(".ai/evidence/{id}.resource-preflight"),
        ],
    );
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor native preflight",
        ],
    );
    let approved = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    let bound_digest = crate::contract_digest(&contract_path).unwrap();
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": approved["preflightDecisionDigest"],
        "repositorySnapshotDigest": approved["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval of exact PR binding"
    }})).expect("record bound human review");
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["extra/**"]}),
        "bounded fix",
    )
    .expect("native amendment");
    let summary = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    let digest = crate::contract_digest(&contract_path).expect("current Contract digest");
    assert!(
        super::current_amendment_review_request_available(
            root,
            id,
            &digest,
            &summary,
            "checkpointed"
        )
        .expect("check amended review request"),
        "legitimate PR binding must not block new review"
    );
    preflight_work_item(root, &contract_path).expect("first amended preflight");
    git(
        root,
        &[
            "add",
            "-f",
            "--",
            &format!(".ai/evidence/{id}.resource-preflight"),
        ],
    );
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor native preflight",
        ],
    );
    let approved = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": approved["preflightDecisionDigest"],
        "repositorySnapshotDigest": approved["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval of first amendment"
    }})).expect("record first amendment review");
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["later/**"]}),
        "second bounded fix",
    )
    .expect("second native amendment");
    let summary = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    let digest = crate::contract_digest(&contract_path).unwrap();
    assert!(
        super::current_amendment_review_request_available(
            root,
            id,
            &digest,
            &summary,
            "checkpointed"
        )
        .expect("check second amended review request"),
        "second legitimate amendment must not be blocked"
    );
    let reviewed_path = fs::read_dir(root.join(".ai/decisions"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            fs::read(path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .is_some_and(|value| value["contractDigest"] == json!(bound_digest))
        })
        .expect("bound review receipt");
    let mut tampered = read_json(&reviewed_path);
    tampered["reason"] = json!("modified after review");
    fs::write(&reviewed_path, serde_json::to_vec(&tampered).unwrap()).unwrap();
    assert_ne!(
        crate::governance_controls::preflight_decision_evidence_state(root, id, &digest),
        crate::governance_controls::PreflightDecisionEvidenceState::Valid,
        "old review cannot authorize the current Contract"
    );
    let forged_digest = super::record_digest(&tampered, &reviewed_path)
        .unwrap()
        .to_string();
    let forged_path = root.join(".ai/decisions").join(format!(
        "{id}.preflight-review.{}.json",
        forged_digest.trim_start_matches("sha256:")
    ));
    fs::write(forged_path, serde_json::to_vec(&tampered).unwrap()).unwrap();
    assert_ne!(
        crate::governance_controls::preflight_decision_evidence_state(root, id, &digest),
        crate::governance_controls::PreflightDecisionEvidenceState::Valid,
        "rehashing an old review must not authorize the current Contract"
    );
    let pending = preflight_work_item(root, &contract_path).expect("request current review");
    assert_eq!(
        pending.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
    let snapshot = cockpit_git::GitRepository::discover(root)
        .unwrap()
        .snapshot()
        .unwrap();
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: "1.0.1-test".into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"fresh-review-fixture"),
    };
    let error = crate::check_verification_preconditions(root, id, &runtime, &snapshot)
        .expect_err("verification requires current human review");
    assert!(
        error
            .to_string()
            .contains("contract_amendment_policy_review_required"),
        "{error}"
    );
    let guarded =
        crate::require_verification_preconditions_with_caller(root, id, &runtime, &snapshot, None);
    assert!(
        guarded.is_err(),
        "the CLI admission boundary must reject unreviewed verification"
    );
    assert!(
        crate::checkpoint_work_item(root, id).is_err(),
        "unreviewed checkpoint must not be accepted"
    );
    assert!(
        crate::finish_work_item_with_runtime(root, id, &runtime).is_err(),
        "unreviewed finish must not be accepted"
    );
}

#[test]
fn resource_preflight_new_source_gets_new_proof() {
    let directory = repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(
        root,
        &["commit", "--quiet", "--allow-empty", "-m", "fixture base"],
    );
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(root, &["commit", "--quiet", "-m", "anchor owner review"]);
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let bound = preflight_work_item(root, &contract_path).expect("bound preflight");
    assert_eq!(
        bound.review_state.as_deref(),
        Some("needs_human_confirmation"),
        "binding after checkpoint must invalidate old review"
    );
    git(
        root,
        &[
            "add",
            "-f",
            "--",
            &format!(".ai/evidence/{id}.resource-preflight"),
        ],
    );
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor native preflight",
        ],
    );
    let summary_path = root.join(format!(".ai/work-items/active/{id}.summary.json"));
    let first = read_json(&summary_path);
    fs::write(root.join("README.md"), "changed source content\n").unwrap();
    git(root, &["add", "--", "README.md"]);
    git(root, &["commit", "--quiet", "-m", "source changed"]);
    preflight_work_item(root, &contract_path).expect("fresh source preflight");
    let second = read_json(&summary_path);
    assert_ne!(
        first["preflightRepositorySnapshotDigest"],
        second["preflightRepositorySnapshotDigest"]
    );
    assert_ne!(
        first["preflightDecisionDigest"], second["preflightDecisionDigest"],
        "preflight proof must be bound to source snapshot"
    );
}

#[test]
fn resource_binding_after_checkpointed_amendment_keeps_chain_continuous() {
    let directory = checkpoint_repository();
    let root = directory.path();
    let id = "WI-RESOURCE-BIND-AMEND";
    let contract_path = start_checkpointed(root, id);
    let initial = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": initial["preflightDecisionDigest"],
        "repositorySnapshotDigest": initial["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval before resource binding"
    }})).expect("record initial review");
    let context = cockpit_protocol::ResourceFinalizationContext {
        branch: "codex/fixture".into(),
        worktree: root.display().to_string(),
        base_branch: "main".into(),
        base_remote: "origin".into(),
        provider: "github".into(),
        pull_request: "https://github.com/example/fixture/pull/1".into(),
    };
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["before-binding/**"]}),
        "fixture prior amendment",
    )
    .expect("prior amendment");
    preflight_work_item(root, &contract_path).expect("amended preflight");
    let amended = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": amended["preflightDecisionDigest"],
        "repositorySnapshotDigest": amended["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "synthetic approval of prior amendment"
    }})).expect("record prior amendment review");
    git(root, &["config", "user.name", "Fixture"]);
    git(root, &["config", "user.email", "fixture@example.invalid"]);
    git(root, &["add", "-f", "--", ".ai/decisions"]);
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "commit genuine synthetic review",
        ],
    );
    crate::plan_resource_finalization(root, id, &context).expect("native PR binding");
    let pending_review = preflight_work_item(root, &contract_path).expect("bound preflight");
    assert_eq!(
        pending_review.review_state.as_deref(),
        Some("needs_human_confirmation"),
        "prior review must not authorize changed resource binding"
    );
    git(
        root,
        &[
            "add",
            "-f",
            "--",
            &format!(".ai/evidence/{id}.contract-amendments"),
            ".ai/decisions",
        ],
    );
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor resource transaction",
        ],
    );
    git(
        root,
        &[
            "add",
            "-f",
            "--",
            &format!(".ai/evidence/{id}.resource-preflight"),
        ],
    );
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor native preflight",
        ],
    );
    let approved = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    let bound_digest = crate::contract_digest(&contract_path).unwrap();
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": approved["preflightDecisionDigest"],
        "repositorySnapshotDigest": approved["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval of exact PR binding"
    }})).expect("record bound human review");
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["extra/**"]}),
        "bounded fix",
    )
    .expect("native amendment");
    let summary = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    let digest = crate::contract_digest(&contract_path).expect("current Contract digest");
    assert!(
        super::current_amendment_review_request_available(
            root,
            id,
            &digest,
            &summary,
            "checkpointed"
        )
        .expect("check amended review request"),
        "legitimate PR binding must not block new review"
    );
    preflight_work_item(root, &contract_path).expect("first amended preflight");
    git(
        root,
        &[
            "add",
            "-f",
            "--",
            &format!(".ai/evidence/{id}.resource-preflight"),
        ],
    );
    git(
        root,
        &[
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "anchor native preflight",
        ],
    );
    let approved = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    crate::record_work_item_governance_controls(root, id, &json!({"decisionEvidence": {
        "schemaVersion": 1, "decisionId": "contract-preflight-review", "decision": "confirm_review",
        "workItemId": id, "repositoryId": crate::repository_id(root),
        "contractDigest": crate::contract_digest(&contract_path).unwrap(),
        "preflightDecisionDigest": approved["preflightDecisionDigest"],
        "repositorySnapshotDigest": approved["preflightRepositorySnapshotDigest"],
        "recordedAt": chrono::Utc::now().to_rfc3339(), "recordedBy": "human:fixture",
        "reason": "fixture approval of first amendment"
    }})).expect("record first amendment review");
    amend_work_item_contract(
        root,
        id,
        &json!({"scopeAppend":["later/**"]}),
        "second bounded fix",
    )
    .expect("second native amendment");
    let summary = read_json(root.join(format!(".ai/work-items/active/{id}.summary.json")));
    let digest = crate::contract_digest(&contract_path).unwrap();
    assert!(
        super::current_amendment_review_request_available(
            root,
            id,
            &digest,
            &summary,
            "checkpointed"
        )
        .expect("check second amended review request"),
        "second legitimate amendment must not be blocked"
    );
    let reviewed_path = fs::read_dir(root.join(".ai/decisions"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            fs::read(path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                .is_some_and(|value| value["contractDigest"] == json!(bound_digest))
        })
        .expect("bound review receipt");
    let mut tampered = read_json(&reviewed_path);
    tampered["reason"] = json!("modified after review");
    fs::write(&reviewed_path, serde_json::to_vec(&tampered).unwrap()).unwrap();
    assert_ne!(
        crate::governance_controls::preflight_decision_evidence_state(root, id, &digest),
        crate::governance_controls::PreflightDecisionEvidenceState::Valid,
        "old review cannot authorize the current Contract"
    );
    let forged_digest = super::record_digest(&tampered, &reviewed_path)
        .unwrap()
        .to_string();
    let forged_path = root.join(".ai/decisions").join(format!(
        "{id}.preflight-review.{}.json",
        forged_digest.trim_start_matches("sha256:")
    ));
    fs::write(forged_path, serde_json::to_vec(&tampered).unwrap()).unwrap();
    assert_ne!(
        crate::governance_controls::preflight_decision_evidence_state(root, id, &digest),
        crate::governance_controls::PreflightDecisionEvidenceState::Valid,
        "rehashing an old review must not authorize the current Contract"
    );
    let pending = preflight_work_item(root, &contract_path).expect("request current review");
    assert_eq!(
        pending.review_state.as_deref(),
        Some("needs_human_confirmation")
    );
    let snapshot = cockpit_git::GitRepository::discover(root)
        .unwrap()
        .snapshot()
        .unwrap();
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: "1.0.1-test".into(),
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: cockpit_core::Digest::sha256_bytes(b"fresh-review-fixture"),
    };
    let error = crate::check_verification_preconditions(root, id, &runtime, &snapshot)
        .expect_err("verification requires current human review");
    assert!(
        error
            .to_string()
            .contains("contract_amendment_policy_review_required"),
        "{error}"
    );
    let guarded =
        crate::require_verification_preconditions_with_caller(root, id, &runtime, &snapshot, None);
    assert!(
        guarded.is_err(),
        "the CLI admission boundary must reject unreviewed verification"
    );
    assert!(
        crate::checkpoint_work_item(root, id).is_err(),
        "unreviewed checkpoint must not be accepted"
    );
    assert!(
        crate::finish_work_item_with_runtime(root, id, &runtime).is_err(),
        "unreviewed finish must not be accepted"
    );
}

mod resource_transition_regressions;
