#[path = "../../cockpit-repository/tests/support/configured_object_rule_checkout.rs"]
mod configured_checkout;
use configured_checkout::prepare_configured_object_rule_checkout;
#[path = "../../cockpit-repository/tests/support/object_effect_enrollment_fixture.rs"]
mod enrollment_fixture;
use enrollment_fixture::fixture_rule_enrollment;

use cockpit_core::Digest;
use cockpit_core::governance::{
    governance_assurance::{Effect, ExecutionPath, HostEvidence, RuleAuthority},
    governance_rule_change::RuleAuthorityVersion,
    object_execution::{ObjectExecutionBinding, ObjectExecutionOrigin, ObjectExecutionRuleBinding},
};
use cockpit_mcp::{HostedObjectTool, serve_with_hosted_object_tool, serve_with_repo};
use cockpit_protocol::{PROTOCOL_VERSION, RuntimeContext};
use cockpit_repository::governance::{
    audit::{BoundGitEffectAuditPort, GitEffectAuditError, OperationId, RecordOutcome},
    managed_project_effect::{
        BoundObjectEffect, ConfiguredObjectPolicySession, ManagedObjectEffectJournalPort,
        ObjectEffectAuthority, ObjectEffectAuthorization, ObjectEffectCommit, ObjectEffectReceipt,
        ObjectEffectSink, ObjectEffectTerminal, ObjectRuleEnrollment, ObjectRuleEnrollmentState,
        RegisteredObjectEffect,
    },
};
use serde_json::{Value, json};
use std::{cell::Cell, fs, io::Cursor, path::PathBuf, sync::Mutex};

const LIST: &str = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
const CALL: &str = r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"invoke_hosted_object_effect","arguments":{}}}"#;
const UNRELATED: &str = r#"{"jsonrpc":"2.0","id":3,"method":"initialize","params":{}}"#;

fn digest(text: &str) -> Digest {
    Digest::sha256_bytes(text.as_bytes())
}

fn binding(root: &std::path::Path) -> ObjectExecutionBinding {
    ObjectExecutionBinding {
        repository: cockpit_repository::repository_id(&root.canonicalize().unwrap()),
        work_item: digest("fixture work item"),
        attempt: 418u128.try_into().unwrap(),
        actor: digest("fixture actor"),
        scope: digest("fixture scope"),
        effect: Effect::Write,
        operation: digest("inert marker"),
        object: digest("fixture receiver"),
        destination: None,
    }
}

struct Authority {
    reads: Cell<usize>,
    facts: ObjectEffectAuthorization,
    enrollment: Option<ObjectRuleEnrollment>,
}
impl ObjectEffectAuthority for Authority {
    fn current(&self, _: &ObjectExecutionBinding) -> ObjectEffectAuthorization {
        self.reads.set(self.reads.get() + 1);
        self.facts.clone()
    }

    fn project_rule_enrollment(&self) -> Option<ObjectRuleEnrollment> {
        self.enrollment.clone()
    }
}

struct Sink {
    output: PathBuf,
    acknowledge: bool,
    receipt: Option<ObjectEffectReceipt>,
}
impl ObjectEffectSink for Sink {
    fn commit_if_current(&mut self, call: &BoundObjectEffect<'_>) -> ObjectEffectCommit {
        assert_eq!(call.rules(), &rules());
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.output)
            .unwrap();
        writeln!(file, "inert").unwrap();
        if !self.acknowledge {
            return ObjectEffectCommit::OutcomeUnknown;
        }
        self.receipt = Some(ObjectEffectReceipt::new(
            call.attempt(),
            call.receipt_binding().clone(),
            digest("observed inert effect"),
        ));
        ObjectEffectCommit::Attempted
    }
    fn observe_exact_receipt(&self, _: &BoundObjectEffect<'_>) -> Option<ObjectEffectReceipt> {
        self.receipt.clone()
    }
}

#[derive(Default)]
struct Journal(Mutex<Option<(OperationId, Digest, Option<ObjectEffectTerminal>)>>);
impl BoundGitEffectAuditPort for Journal {
    fn claim_bound(
        &self,
        id: OperationId,
        binding: &Digest,
    ) -> Result<RecordOutcome, GitEffectAuditError> {
        let mut store = self.0.lock().unwrap();
        match store.as_ref() {
            None => {
                *store = Some((id, binding.clone(), None));
                Ok(RecordOutcome::Installed)
            }
            Some((old_id, old_binding, _)) if *old_id == id && old_binding == binding => {
                Ok(RecordOutcome::AlreadyRecorded)
            }
            _ => Err(GitEffectAuditError::ConflictingOrInvalidRecord),
        }
    }
    fn read_bound_receipt(
        &self,
        _id: OperationId,
        _binding: &Digest,
    ) -> Result<Option<Digest>, GitEffectAuditError> {
        panic!("object effect must use the typed terminal")
    }
    fn record_bound_receipt(
        &self,
        _id: OperationId,
        _binding: &Digest,
        _evidence: &Digest,
    ) -> Result<RecordOutcome, GitEffectAuditError> {
        panic!("object effect must use the typed terminal")
    }
}

impl ManagedObjectEffectJournalPort for Journal {
    fn read_object_effect_terminal(
        &self,
        id: OperationId,
        binding: &Digest,
    ) -> Result<Option<ObjectEffectTerminal>, GitEffectAuditError> {
        match self.0.lock().unwrap().as_ref() {
            Some((old_id, old_binding, evidence)) if *old_id == id && old_binding == binding => {
                Ok(evidence.clone())
            }
            _ => Err(GitEffectAuditError::ConflictingOrInvalidRecord),
        }
    }
    fn record_object_effect_terminal(
        &self,
        id: OperationId,
        binding: &Digest,
        evidence: &ObjectEffectTerminal,
    ) -> Result<RecordOutcome, GitEffectAuditError> {
        match self.0.lock().unwrap().as_mut() {
            Some((old_id, old_binding, slot)) if *old_id == id && old_binding == binding => {
                match slot.as_ref() {
                    None => {
                        *slot = Some(evidence.clone());
                        Ok(RecordOutcome::Installed)
                    }
                    Some(existing) if existing == evidence => Ok(RecordOutcome::AlreadyRecorded),
                    Some(_) => Err(GitEffectAuditError::ConflictingOrInvalidRecord),
                }
            }
            _ => Err(GitEffectAuditError::ConflictingOrInvalidRecord),
        }
    }
}

fn authority(bound: &ObjectExecutionBinding, policy: &ConfiguredObjectPolicySession) -> Authority {
    Authority {
        reads: Cell::new(0),
        enrollment: Some(fixture_rule_enrollment(
            policy,
            &bound.repository,
            rules().authority,
            ObjectRuleEnrollmentState::NeverEnrolled,
        )),
        facts: ObjectEffectAuthorization::Current {
            admitted: Box::new(bound.clone()),
            reviewed_rules: rules(),
            live_rules: rules(),
            host: HostEvidence::Current {
                execution: ExecutionPath::Enforced,
                rule_authority: RuleAuthority::BuiltIn,
            },
        },
    }
}

fn rules() -> ObjectExecutionRuleBinding {
    ObjectExecutionRuleBinding {
        product_policy: digest("fixture product policy"),
        effective_project_rule: None,
        authority: RuleAuthorityVersion {
            epoch: 1,
            snapshot: digest("fixture authority snapshot"),
        },
    }
}

fn responses(bytes: &[u8]) -> Vec<Value> {
    serde_json::Deserializer::from_slice(bytes)
        .into_iter::<Value>()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

fn init_unattached_repository() -> tempfile::TempDir {
    let repository = tempfile::tempdir().unwrap();
    assert!(
        std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(repository.path())
            .status()
            .unwrap()
            .success()
    );
    repository
}

fn init_repository() -> tempfile::TempDir {
    let repository = init_unattached_repository();
    assert!(
        std::process::Command::new("git")
            .args([
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-qm",
                "synthetic baseline",
            ])
            .current_dir(repository.path())
            .status()
            .unwrap()
            .success()
    );
    prepare_configured_object_rule_checkout(repository.path());
    repository
}

#[test]
fn actual_mcp_stdio_runs_only_the_host_bound_effect_with_current_authority() {
    let repository = init_repository();
    let output = repository.path().join("inert-marker");
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: PROTOCOL_VERSION,
        runtime_digest: digest("fixture runtime"),
    };
    let mut bytes = Vec::new();
    serve_with_repo(
        Cursor::new([LIST, UNRELATED, CALL].join("\n")),
        &mut bytes,
        repository.path(),
        &runtime,
    )
    .unwrap();
    let stock = responses(&bytes);
    assert_eq!(stock[2]["error"]["message"], "unknown tool");
    assert!(!output.exists());

    let bound = binding(repository.path());
    let policy =
        ConfiguredObjectPolicySession::synchronize(repository.path(), &bound.repository).unwrap();
    let auth = authority(&bound, &policy);
    let journal = Journal::default();
    let mut sink = Sink {
        output: output.clone(),
        acknowledge: true,
        receipt: None,
    };
    {
        let unattached = init_unattached_repository();
        let fallback = binding(unattached.path());
        let op = RegisteredObjectEffect::new(
            fallback.operation.clone(),
            fallback.effect,
            &auth,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&policy);
        assert!(
            HostedObjectTool::bind(
                op,
                "Append inert fixture marker",
                unattached.path(),
                &runtime,
                ObjectExecutionOrigin::AuthenticatedTask,
                fallback,
            )
            .is_err(),
            "a path-derived repository ID must not mount an Agent effect"
        );
        assert_eq!(auth.reads.get(), 0);
        assert!(!output.exists());
    }
    {
        let copied_configuration = init_unattached_repository();
        fs::create_dir(copied_configuration.path().join(".ai")).unwrap();
        fs::copy(
            repository.path().join(".ai/cockpit.toml"),
            copied_configuration.path().join(".ai/cockpit.toml"),
        )
        .unwrap();
        let copied = binding(copied_configuration.path());
        assert_eq!(copied.repository, bound.repository);
        let op = RegisteredObjectEffect::new(
            bound.operation.clone(),
            bound.effect,
            &auth,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&policy);
        assert!(
            HostedObjectTool::bind(
                op,
                "Append inert fixture marker",
                copied_configuration.path(),
                &runtime,
                ObjectExecutionOrigin::AuthenticatedTask,
                copied,
            )
            .is_err(),
            "an isolated copied configuration is not a verified attachment"
        );
        assert_eq!(auth.reads.get(), 0);
        assert!(journal.0.lock().unwrap().is_none());
        assert!(!output.exists());
    }
    let mut actual = bound.clone();
    actual.object = digest("different prebound object");
    {
        let op = RegisteredObjectEffect::new(
            bound.operation.clone(),
            bound.effect,
            &auth,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&policy);
        let mut hosted = HostedObjectTool::bind(
            op,
            "Append inert fixture marker",
            repository.path(),
            &runtime,
            ObjectExecutionOrigin::AuthenticatedTask,
            actual,
        )
        .unwrap();
        bytes.clear();
        serve_with_hosted_object_tool(
            Cursor::new(CALL),
            &mut bytes,
            repository.path(),
            &runtime,
            &mut hosted,
        )
        .unwrap();
        let denied = responses(&bytes);
        assert_eq!(denied[0]["result"]["isError"], true);
        assert!(
            denied[0]["result"]["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("hosted_object_authority_denied")
        );
        assert!(!output.exists());
        assert!(journal.0.lock().unwrap().is_none());
    }

    {
        let mut unattested = authority(&bound, &policy);
        unattested.enrollment = None;
        let op = RegisteredObjectEffect::new(
            bound.operation.clone(),
            bound.effect,
            &unattested,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&policy);
        let mut hosted = HostedObjectTool::bind(
            op,
            "Append inert fixture marker",
            repository.path(),
            &runtime,
            ObjectExecutionOrigin::AuthenticatedTask,
            bound.clone(),
        )
        .unwrap();
        bytes.clear();
        serve_with_hosted_object_tool(
            Cursor::new(CALL),
            &mut bytes,
            repository.path(),
            &runtime,
            &mut hosted,
        )
        .unwrap();
        let denied = responses(&bytes);
        assert_eq!(denied[0]["result"]["isError"], true);
        assert_eq!(
            denied[0]["result"]["content"][0]["text"],
            "hosted_object_authority_denied"
        );
        assert_eq!(
            denied[0]["result"]["content"][1]["text"],
            "policy_unverified: verify current project enrollment and authority before this effect"
        );
        assert!(!output.exists());
        assert!(journal.0.lock().unwrap().is_none());
    }

    let op = RegisteredObjectEffect::new(
        bound.operation.clone(),
        bound.effect,
        &auth,
        &mut sink,
        &journal,
    )
    .with_synced_policy(&policy);
    let mut hosted = HostedObjectTool::bind(
        op,
        "Append inert fixture marker",
        repository.path(),
        &runtime,
        ObjectExecutionOrigin::AuthenticatedTask,
        bound,
    )
    .unwrap();
    {
        let interface = repository.path().join(".ai/agent-interface.json");
        let hidden = repository.path().join("inert-fixture-interface");
        fs::rename(&interface, &hidden).unwrap();
        bytes.clear();
        serve_with_hosted_object_tool(
            Cursor::new([LIST, UNRELATED, CALL].join("\n")),
            &mut bytes,
            repository.path(),
            &runtime,
            &mut hosted,
        )
        .unwrap();
        let responses = responses(&bytes);
        assert_eq!(responses[0]["result"]["tools"], stock[0]["result"]["tools"]);
        assert_eq!(responses[1], stock[1]);
        assert_eq!(responses[2]["error"]["message"], "unknown tool");
        assert!(journal.0.lock().unwrap().is_none());
        assert!(!output.exists());
        fs::rename(&hidden, &interface).unwrap();
    }
    let other = init_repository();
    let mut other_runtime = runtime.clone();
    other_runtime.runtime_digest = digest("different live runtime");
    let before_mismatch = auth.reads.get();
    for (served_repo, served_runtime) in [
        (other.path(), &runtime),
        (repository.path(), &other_runtime),
    ] {
        bytes.clear();
        serve_with_hosted_object_tool(
            Cursor::new([LIST, UNRELATED, CALL].join("\n")),
            &mut bytes,
            served_repo,
            served_runtime,
            &mut hosted,
        )
        .unwrap();
        let mismatch = responses(&bytes);
        assert_eq!(mismatch[0]["result"]["tools"], stock[0]["result"]["tools"]);
        assert_eq!(
            mismatch[1]["result"]["serverInfo"]["runtimeDigest"],
            serde_json::to_value(&served_runtime.runtime_digest).unwrap()
        );
        assert_eq!(mismatch[2]["error"]["message"], "unknown tool");
    }
    assert_eq!(auth.reads.get(), before_mismatch);
    assert!(journal.0.lock().unwrap().is_none());
    assert!(!output.exists());

    let wrong = CALL.replace(
        r#""arguments":{}"#,
        r#""arguments":{"origin":"AuthenticatedTask"}"#,
    );
    let dupe = CALL.replace(r#""arguments":{}"#, r#""arguments":{},"arguments":{}"#);
    let notification = CALL.replace(r#""id":2,"#, "");
    bytes.clear();
    let before_malformed = auth.reads.get();
    serve_with_hosted_object_tool(
        Cursor::new([LIST, UNRELATED, &wrong, &dupe, &notification].join("\n")),
        &mut bytes,
        repository.path(),
        &runtime,
        &mut hosted,
    )
    .unwrap();
    let listed = responses(&bytes);
    assert_eq!(listed.len(), 4, "notifications cannot run the effect");
    let mut tools = listed[0]["result"]["tools"].as_array().unwrap().clone();
    let extension = tools.pop().unwrap();
    assert_eq!(extension["name"], "invoke_hosted_object_effect");
    assert_eq!(extension["title"], "Append inert fixture marker");
    assert_eq!(
        extension["inputSchema"],
        json!({"type":"object","properties":{},"additionalProperties":false})
    );
    assert_eq!(Value::Array(tools), stock[0]["result"]["tools"]);
    assert_eq!(listed[1], stock[1]);
    for response in &listed[2..] {
        assert_eq!(
            response["result"]["content"][0]["text"],
            "invalid_hosted_object_invocation"
        );
    }
    assert!(!output.exists());
    assert_eq!(auth.reads.get(), before_malformed);
    bytes.clear();
    serve_with_hosted_object_tool(
        Cursor::new([CALL, CALL].join("\n")),
        &mut bytes,
        repository.path(),
        &runtime,
        &mut hosted,
    )
    .unwrap();
    let applied = responses(&bytes);
    assert_eq!(
        applied[0]["result"]["structuredContent"]["state"],
        "recorded"
    );
    assert_eq!(applied[0]["result"]["isError"], false);
    assert_eq!(applied[0], applied[1]);
    assert_eq!(fs::read(output).unwrap(), b"inert\n");
}

#[test]
fn actual_mcp_stdio_preserves_unknown_result_and_does_not_repeat_after_reconnect() {
    let repository = init_repository();
    let output = repository.path().join("inert-unconfirmed-marker");
    let runtime = RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: PROTOCOL_VERSION,
        runtime_digest: digest("fixture runtime"),
    };
    let bound = binding(repository.path());
    let policy =
        ConfiguredObjectPolicySession::synchronize(repository.path(), &bound.repository).unwrap();
    let auth = authority(&bound, &policy);
    let journal = Journal::default();
    let mut sink = Sink {
        output: output.clone(),
        acknowledge: false,
        receipt: None,
    };

    for _ in 0..2 {
        let op = RegisteredObjectEffect::new(
            bound.operation.clone(),
            bound.effect,
            &auth,
            &mut sink,
            &journal,
        )
        .with_synced_policy(&policy);
        let mut hosted = HostedObjectTool::bind(
            op,
            "Append inert fixture marker",
            repository.path(),
            &runtime,
            ObjectExecutionOrigin::AuthenticatedTask,
            bound.clone(),
        )
        .unwrap();
        let mut bytes = Vec::new();
        serve_with_hosted_object_tool(
            Cursor::new([CALL, CALL].join("\n")),
            &mut bytes,
            repository.path(),
            &runtime,
            &mut hosted,
        )
        .unwrap();
        let replies = responses(&bytes);
        assert_eq!(replies.len(), 2);
        for reply in replies {
            assert_eq!(reply["result"]["isError"], true);
            assert_eq!(
                reply["result"]["content"][0]["text"],
                "hosted_object_outcome_unconfirmed_do_not_retry"
            );
            assert!(reply["result"].get("structuredContent").is_none());
        }
        assert_eq!(fs::read(&output).unwrap(), b"inert\n");
    }
}
