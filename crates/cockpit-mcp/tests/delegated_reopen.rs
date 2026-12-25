#[allow(dead_code)]
#[path = "../../cockpit-repository/tests/support/declared_verification_fixture.rs"]
mod declared_verification_fixture;
use cockpit_repository as repository;
#[path = "../../cockpit-repository/tests/common/synthetic_delegated_reopen.rs"]
mod synthetic;

use cockpit_mcp::serve_with_repo_and_observers;
use cockpit_repository::DelegatedReopenObservationPort;
use serde_json::{Value, json};
use std::{fs, io::Cursor, path::Path};
use synthetic::{ArchiveFixture, ID, git, runtime};

fn rpc(
    repo: &Path,
    observer: Option<&dyn DelegatedReopenObservationPort>,
    request: Value,
) -> Value {
    let mut line = serde_json::to_vec(&request).unwrap();
    line.push(b'\n');
    let mut response = Vec::new();
    serve_with_repo_and_observers(
        Cursor::new(line),
        &mut response,
        repo,
        &runtime(),
        None,
        observer,
        |_| panic!("reopen must not schedule unrelated cleanup"),
    )
    .unwrap();
    serde_json::from_slice(&response).unwrap()
}

fn invoke(
    repo: &Path,
    observer: Option<&dyn DelegatedReopenObservationPort>,
    arguments: Value,
) -> Value {
    rpc(
        repo,
        observer,
        json!({
            "jsonrpc":"2.0","id":2,"method":"tools/call",
            "params":{"name":"work_item_reopen","arguments":arguments}
        }),
    )["result"]
        .clone()
}

fn rejection(result: &Value, why: &str) {
    assert_eq!(result["isError"], true, "{result}");
    assert!(
        result["content"][0]["text"].as_str().unwrap().contains(why),
        "{result}"
    );
}

#[test]
fn delegated_reopen_mcp_uses_only_the_host_observer_and_exact_decision_bytes() {
    let fixture = ArchiveFixture::new();
    let repo = fixture.directory.path();
    let listed = rpc(
        repo,
        None,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}),
    );
    let tools = listed["result"]["tools"].as_array().unwrap();
    let entries = tools
        .iter()
        .filter(|tool| tool["name"] == "work_item_reopen")
        .collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    let schema = &entries[0]["inputSchema"];
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(
        schema["properties"]["targetIntent"]["additionalProperties"],
        false
    );
    assert_eq!(
        schema["oneOf"][0]["not"]["required"],
        json!(["decisionBytes"])
    );
    assert_eq!(schema["oneOf"][1]["required"], json!(["decisionBytes"]));
    assert!(
        schema["required"]
            .as_array()
            .unwrap()
            .contains(&json!("taskCaller"))
    );

    let arguments = json!({
        "action":"prepare","workItemId":ID,"targetIntent":fixture.target,
        "taskCaller":fixture.caller,
    });
    for (field, value, reason) in [
        ("action", json!("run"), "action must be prepare or resume"),
        (
            "decisionBytes",
            Value::Null,
            "prepare cannot include decisionBytes",
        ),
        ("action", json!("resume"), "resume requires decisionBytes"),
        (
            "endpoint",
            json!("https://untrusted.example.invalid"),
            "unknown field endpoint",
        ),
        ("taskCaller", Value::Null, "invalid taskCaller"),
    ] {
        let mut invalid = arguments.clone();
        invalid[field] = value;
        rejection(&invoke(repo, Some(&fixture.observer), invalid), reason);
    }
    let mut wrong_target = arguments.clone();
    wrong_target["targetIntent"]["workItemId"] = json!("WI-NOT-THE-SAME");
    rejection(
        &invoke(repo, Some(&fixture.observer), wrong_target),
        "targetIntent Work Item does not match",
    );
    let mut extra_nested = arguments.clone();
    extra_nested["targetIntent"]["connection"] = json!({"user":"fixture"});
    rejection(
        &invoke(repo, Some(&fixture.observer), extra_nested),
        "unknown field",
    );
    let mut oversized = arguments.clone();
    oversized["action"] = json!("resume");
    oversized["decisionBytes"] = json!("é".repeat(65_537));
    rejection(&invoke(repo, Some(&fixture.observer), oversized), "128 KiB");
    assert_eq!(fixture.observer.identity_calls.get(), 0);
    assert_eq!(fixture.observer.observation_calls.get(), 0);

    rejection(
        &invoke(repo, None, arguments.clone()),
        "provider unavailable",
    );
    let mismatched_host = fixture.observer.same_slug_other_project();
    rejection(
        &invoke(repo, Some(&mismatched_host), arguments.clone()),
        "provider target mismatch",
    );
    assert_eq!(mismatched_host.identity_calls.get(), 0);
    assert_eq!(mismatched_host.observation_calls.get(), 0);

    let refs_before = git(repo, &["show-ref", "--head"]);
    let archive = repo.join(format!(".ai/work-items/archive/{ID}.archive.json"));
    let archive_before = fs::read(&archive).unwrap();
    let prepared = invoke(repo, Some(&fixture.observer), arguments.clone());
    assert_eq!(prepared["isError"], false, "{prepared}");
    let prepared = &prepared["structuredContent"];
    assert_eq!(prepared["state"], "prepared");
    assert_eq!(fs::read(&archive).unwrap(), archive_before);
    assert_eq!(fixture.observer.identity_calls.get(), 1);
    assert_eq!(fixture.observer.observation_calls.get(), 1);
    let bytes = prepared["decisionBytes"].as_str().unwrap();
    let decision: Value = serde_json::from_str(bytes).unwrap();
    assert_eq!(decision, prepared["approvalPlan"]["request"]["input"]);
    assert_eq!(
        decision["delegation"]["ciEvidence"]["provider"],
        "synthetic_gitlab"
    );
    assert_eq!(decision["delegation"]["ciEvidence"]["attempt"], 2);

    let mut resume = arguments;
    resume["action"] = json!("resume");
    resume["decisionBytes"] = json!(bytes);
    rejection(
        &invoke(repo, Some(&fixture.observer), resume.clone()),
        "no current approval",
    );
    assert_eq!(fixture.observer.observation_calls.get(), 1);
    fixture.approve(&prepared["approvalPlan"]);
    let mut noncanonical = resume.clone();
    noncanonical["decisionBytes"] = json!(format!("{bytes}\n"));
    rejection(
        &invoke(repo, Some(&fixture.observer), noncanonical),
        "must be canonical",
    );
    assert_eq!(fixture.observer.observation_calls.get(), 1);
    rejection(&invoke(repo, None, resume.clone()), "provider unavailable");
    let reopened = invoke(repo, Some(&fixture.observer), resume);
    assert_eq!(reopened["isError"], false, "{reopened}");
    assert_eq!(
        reopened["structuredContent"]["state"], "reopened",
        "{reopened}"
    );
    assert_eq!(fixture.observer.observation_calls.get(), 2);
    assert_eq!(git(repo, &["show-ref", "--head"]), refs_before);
}

#[test]
fn mcp_archived_recovery_decision_records_and_revokes_only_exact_approval() {
    let fixture = ArchiveFixture::new();
    let repo = fixture.directory.path();
    let observer = Some(&fixture.observer as &dyn DelegatedReopenObservationPort);
    let refs_before = git(repo, &["show-ref", "--head"]);
    let archive = repo.join(format!(".ai/work-items/archive/{ID}.archive.json"));
    let archive_before = fs::read(&archive).unwrap();
    let arguments = json!({
        "action":"prepare","workItemId":ID,"targetIntent":fixture.target,"taskCaller":fixture.caller
    });
    let prepared = invoke(repo, observer, arguments.clone());
    assert_eq!(prepared["isError"], false, "{prepared}");
    let prepared = &prepared["structuredContent"];
    let plan = &prepared["approvalPlan"];
    assert_eq!(plan["recordedApprovalExists"], false, "{plan}");
    assert_eq!(plan["recordedWithdrawalExists"], false, "{plan}");
    let decision = fixture.approval_input(plan);
    let key = plan["bindingDigest"]
        .as_str()
        .unwrap()
        .strip_prefix("sha256:")
        .unwrap();
    let approved_path = repo.join(format!(
        ".ai/decisions/{ID}.archived-recovery-authorization.{key}.json"
    ));
    let revoked_path = repo.join(format!(
        ".ai/decisions/{ID}.archived-recovery-authorization.{key}.revoked.json"
    ));
    let decision_files = || {
        fs::read_dir(repo.join(".ai/decisions"))
            .unwrap()
            .map(|entry| {
                let entry = entry.unwrap();
                (entry.file_name(), fs::read(entry.path()).unwrap())
            })
            .collect::<std::collections::BTreeMap<_, _>>()
    };

    let control = |controls: Value, with_caller: bool| {
        let mut args = json!({"workItemId":ID,"controls":controls});
        if with_caller {
            args["taskCaller"] = json!(fixture.caller);
        }
        rpc(
            repo,
            None,
            json!({"jsonrpc":"2.0","id":3,"method":"tools/call","params":{
                "name":"work_item_controls","arguments":args
            }}),
        )["result"]
            .clone()
    };
    let write =
        |payload: &Value, caller| control(json!({"archivedRecoveryDecision":payload}), caller);
    let read = || control(json!({"archivedRecoveryPlan":plan["request"]}), false);
    let mut resume = arguments;
    resume["action"] = json!("resume");
    resume["decisionBytes"] = prepared["decisionBytes"].clone();

    let before = decision_files();
    rejection(
        &invoke(repo, observer, resume.clone()),
        "no current approval",
    );
    rejection(
        &write(&decision, false),
        "task_authorization_caller_required",
    );
    let mut stale = decision.clone();
    stale["bindingDigest"] = json!(cockpit_core::Digest::sha256_bytes(b"not the exact binding"));
    rejection(
        &write(&stale, true),
        "archived_recovery_authorization_binding_invalid_or_stale",
    );
    let mut revoke = decision.clone();
    revoke["decision"] = json!("revoke");
    revoke.as_object_mut().unwrap().remove("expiresAt");
    rejection(
        &write(&revoke, true),
        "archived_recovery_withdrawal_requires_an_exact_recorded_approval",
    );
    assert_eq!(decision_files(), before);

    let approved = write(&decision, true);
    assert_eq!(approved["isError"], false, "{approved}");
    let approval = &approved["structuredContent"];
    assert_eq!(approval["binding"], plan["binding"]);
    assert_eq!(approval["bindingDigest"], plan["bindingDigest"]);
    assert_eq!(approval["decision"], "approve");
    assert_eq!(approval["provenance"], "local_self_declared");
    assert_eq!(approval["ownerIdentityVerified"], false);
    let approved_bytes = fs::read(&approved_path).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&approved_bytes).unwrap(),
        *approval
    );
    assert!(!revoked_path.exists());
    let after_approval = decision_files();
    assert_eq!(after_approval.len(), before.len() + 1);
    assert_eq!(write(&decision, true), approved);
    assert_eq!(decision_files(), after_approval);
    let after_approval_plan = read();
    assert_eq!(
        after_approval_plan["isError"], false,
        "{after_approval_plan}"
    );
    assert_eq!(
        after_approval_plan["structuredContent"]["recordedApprovalExists"],
        true
    );
    assert_eq!(
        after_approval_plan["structuredContent"]["recordedWithdrawalExists"],
        false
    );

    let revoked = write(&revoke, true);
    assert_eq!(revoked["isError"], false, "{revoked}");
    let withdrawal = &revoked["structuredContent"];
    let revoked_bytes = fs::read(&revoked_path).unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&revoked_bytes).unwrap(),
        *withdrawal
    );
    assert_eq!(withdrawal["decision"], "revoke");
    assert_eq!(withdrawal["binding"], plan["binding"]);
    assert!(withdrawal["expiresAt"].is_null());
    assert_eq!(fs::read(approved_path).unwrap(), approved_bytes);
    let after_revocation = decision_files();
    assert_eq!(after_revocation.len(), after_approval.len() + 1);
    assert_eq!(write(&revoke, true), revoked);
    let after_revocation_plan = read();
    assert_eq!(
        after_revocation_plan["isError"], false,
        "{after_revocation_plan}"
    );
    assert_eq!(
        after_revocation_plan["structuredContent"]["recordedApprovalExists"],
        true
    );
    assert_eq!(
        after_revocation_plan["structuredContent"]["recordedWithdrawalExists"],
        true
    );
    rejection(
        &write(&decision, true),
        "archived_recovery_authorization_revoked",
    );
    rejection(
        &invoke(repo, observer, resume),
        "archived_recovery_authorization_revoked",
    );
    assert_eq!(
        fixture.observer.observation_calls.get(),
        1,
        "denied resume must not query again"
    );
    assert_eq!(decision_files(), after_revocation);
    assert_eq!(fs::read(archive).unwrap(), archive_before);
    assert_eq!(git(repo, &["show-ref", "--head"]), refs_before);
}
