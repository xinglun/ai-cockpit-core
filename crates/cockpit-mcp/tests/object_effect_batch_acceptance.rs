#[path = "../../cockpit-repository/tests/support/configured_object_rule_checkout.rs"]
mod configured_checkout;
use configured_checkout::prepare_configured_object_rule_checkout;
#[path = "../../cockpit-repository/tests/support/object_effect_enrollment_fixture.rs"]
mod enrollment_fixture;
use enrollment_fixture::fixture_rule_enrollment;

use cap_std::{ambient_authority, fs::Dir};
use cockpit_core::{
    Digest,
    governance::{
        governance_assurance::{Effect, ExecutionPath, HostEvidence, RuleAuthority},
        governance_rule_change::RuleAuthorityVersion,
        object_execution::{
            ObjectExecutionBinding, ObjectExecutionDestination, ObjectExecutionOrigin,
            ObjectExecutionRuleBinding,
        },
    },
};
use cockpit_mcp::{HostedObjectTool, serve_with_hosted_object_tool, serve_with_repo};
use cockpit_protocol::{PROTOCOL_VERSION, RuntimeContext};
use cockpit_repository::{
    governance::managed_project_effect::{
        BoundObjectEffect, ConfiguredObjectPolicySession, ObjectEffectAuthority,
        ObjectEffectAuthorization, ObjectEffectCommit, ObjectEffectReceipt, ObjectEffectSink,
        ObjectRuleEnrollment, ObjectRuleEnrollmentState, RegisteredObjectEffect,
    },
    managed_git_effect_audit::ManagedGitEffectAudit,
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::Barrier,
    thread,
};

const WI: &str = "WI-OBJECT-EFFECT-FIXTURE";
const OTHER_WI: &str = "WI-OBJECT-EFFECT-ORDINARY";
const TOOL: &str = "invoke_hosted_object_effect";
const MARKER: &[u8] = b"synthetic inert operation\n";

fn digest(bytes: impl AsRef<[u8]>) -> Digest {
    Digest::sha256_bytes(bytes.as_ref())
}

fn git(repo: &Path, args: &[&str]) -> String {
    let p = Command::new("git")
        .args([
            "-c",
            "user.name=Synthetic",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .current_dir(repo)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(p.status.success(), "{p:?}");
    String::from_utf8(p.stdout).unwrap().trim().into()
}

fn context() -> RuntimeContext {
    RuntimeContext {
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        protocol_version: PROTOCOL_VERSION,
        runtime_digest: digest("synthetic acceptance runtime"),
    }
}

fn request(id: usize, name: &str, arguments: Value) -> String {
    json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":name,"arguments":arguments}}).to_string()
}

fn response(raw: &[u8], id: usize) -> Value {
    let value: Value = serde_json::from_slice(raw).unwrap();
    assert_eq!(value["id"], id);
    value
}

fn stock(repo: &Path, id: usize, name: &str, arguments: Value) -> Value {
    let mut raw = Vec::new();
    serve_with_repo(
        Cursor::new(request(id, name, arguments)),
        &mut raw,
        repo,
        &context(),
    )
    .unwrap();
    response(&raw, id)
}

fn sibling_worktree_operand(checkout: &Path, sibling: &Path) -> String {
    assert_eq!(checkout.parent(), sibling.parent());
    format!("../{}", sibling.file_name().unwrap().to_str().unwrap())
}

struct Fixture {
    dir: tempfile::TempDir,
    repo: PathBuf,
    ordinary_repo: PathBuf,
    audit: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let primary = dir.path().join("synthetic-js-project");
        let audit = dir.path().join("trusted-audit");
        fs::create_dir(&primary).unwrap();
        fs::create_dir(&audit).unwrap();
        fs::write(
            primary.join("package.json"),
            br#"{"name":"synthetic-only","private":true}"#,
        )
        .unwrap();
        fs::write(primary.join("app.js"), b"export const synthetic = 1;\n").unwrap();
        fs::write(primary.join("ordinary.js"), b"export const ordinary = 1;\n").unwrap();
        git(&primary, &["init", "-q"]);
        git(&primary, &["add", "package.json", "app.js", "ordinary.js"]);
        git(&primary, &["commit", "-qm", "synthetic baseline"]);
        prepare_configured_object_rule_checkout(&primary);
        let repo = dir.path().join("fixture-agent-worktree");
        let ordinary_repo = dir.path().join("fixture-ordinary-worktree");
        for (path, branch) in [
            (&repo, "fixture-agent"),
            (&ordinary_repo, "fixture-ordinary"),
        ] {
            git(
                &primary,
                &[
                    "worktree",
                    "add",
                    "-q",
                    "-b",
                    branch,
                    &sibling_worktree_operand(&primary, path),
                    "HEAD",
                ],
            );
            cockpit_repository::attach(path).unwrap();
        }
        assert!(!repo.join("Cargo.toml").exists());
        for (id, scope, checkout) in [
            (WI, "app.js", &repo),
            (OTHER_WI, "ordinary.js", &ordinary_repo),
        ] {
            let result = stock(
                checkout,
                7,
                "work_item_start",
                json!({
                    "workItemId":id,"deliverable":"repository_work","intent":"observe synthetic scope",
                    "goal":"only perform an inert exact-bound local operation",
                    "scope":[scope],"authority":"authorized","prepare":false,
                    "acceptanceCriteria":["synthetic data remains bounded"],"verification":["git diff --check"]
                }),
            );
            assert_eq!(result["result"]["isError"], false, "{result}");
        }
        Self {
            dir,
            repo,
            ordinary_repo,
            audit,
        }
    }

    fn contract(&self, id: &str) -> Vec<u8> {
        let checkout = if id == WI {
            &self.repo
        } else {
            &self.ordinary_repo
        };
        fs::read(checkout.join(format!(".ai/work-items/active/{id}.contract.json"))).unwrap()
    }

    fn current_binding(&self, effect: Effect) -> ObjectExecutionBinding {
        self.binding_for(&self.repo, WI, effect, 801)
    }

    fn binding_for(
        &self,
        checkout: &Path,
        work_item: &str,
        effect: Effect,
        attempt: u128,
    ) -> ObjectExecutionBinding {
        let current_revision = git(checkout, &["rev-parse", "HEAD"]);
        let mut scope = self.contract(work_item);
        scope.extend_from_slice(current_revision.as_bytes());
        ObjectExecutionBinding {
            repository: cockpit_repository::repository_id(checkout),
            work_item: digest(work_item),
            attempt: attempt.try_into().unwrap(),
            actor: digest("synthetic actor"),
            scope: digest(scope),
            operation: digest("one registered inert local operation"),
            effect,
            object: digest("synthetic object"),
            destination: matches!(effect, Effect::Export | Effect::Publish)
                .then(|| ObjectExecutionDestination::Endpoint(digest("approved inert local sink"))),
        }
    }

    fn sink(&self, label: &str) -> PathBuf {
        self.dir.path().join(label)
    }

    fn ordinary_status(&self) -> Value {
        let r = stock(
            &self.ordinary_repo,
            12,
            "work_item_status",
            json!({"id":OTHER_WI}),
        );
        assert_eq!(r["result"]["isError"], false, "{r}");
        r["result"]["structuredContent"].clone()
    }
}

fn rules(epoch: u64) -> ObjectExecutionRuleBinding {
    ObjectExecutionRuleBinding {
        product_policy: digest("synthetic product rule version"),
        effective_project_rule: None,
        authority: RuleAuthorityVersion {
            epoch,
            snapshot: digest(epoch.to_le_bytes()),
        },
    }
}

fn authorization(current: &ObjectExecutionBinding) -> ObjectEffectAuthorization {
    ObjectEffectAuthorization::Current {
        admitted: Box::new(current.clone()),
        reviewed_rules: rules(1),
        live_rules: rules(1),
        host: HostEvidence::Current {
            execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::BuiltIn,
        },
    }
}

struct Authority(ObjectEffectAuthorization, Option<ObjectRuleEnrollment>);
impl ObjectEffectAuthority for Authority {
    fn current(&self, _: &ObjectExecutionBinding) -> ObjectEffectAuthorization {
        self.0.clone()
    }

    fn project_rule_enrollment(&self) -> Option<ObjectRuleEnrollment> {
        self.1.clone()
    }
}

struct Sink {
    path: PathBuf,
    acknowledged: bool,
    receipt: Option<ObjectEffectReceipt>,
}

impl ObjectEffectSink for Sink {
    fn commit_if_current(&mut self, call: &BoundObjectEffect<'_>) -> ObjectEffectCommit {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .unwrap();
        file.write_all(MARKER).unwrap();
        file.sync_all().unwrap();
        if !self.acknowledged {
            return ObjectEffectCommit::OutcomeUnknown;
        }
        self.receipt = Some(ObjectEffectReceipt::new(
            call.attempt(),
            call.receipt_binding().clone(),
            digest(fs::read(&self.path).unwrap()),
        ));
        ObjectEffectCommit::Attempted
    }
    fn observe_exact_receipt(&self, call: &BoundObjectEffect<'_>) -> Option<ObjectEffectReceipt> {
        let mut observations = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path.with_extension("receipt-observation"))
            .unwrap();
        writeln!(
            observations,
            "{}:{}",
            call.binding().attempt.get(),
            call.receipt_binding()
        )
        .unwrap();
        observations.sync_all().unwrap();
        self.receipt.clone()
    }
}

struct Request<'a> {
    origin: ObjectExecutionOrigin,
    actual: &'a ObjectExecutionBinding,
    authority: ObjectEffectAuthorization,
    sink: &'a Path,
    acknowledged: bool,
    policy: &'a ConfiguredObjectPolicySession,
}

fn run(repo: &Path, audit: &Path, request_data: Request<'_>) -> Value {
    result_for(repo, audit, request_data, repo, &context()).unwrap()["result"].clone()
}

fn result_for(
    repo: &Path,
    audit: &Path,
    request_data: Request<'_>,
    server_repo: &Path,
    server_runtime: &RuntimeContext,
) -> std::io::Result<Value> {
    let directory = Dir::open_ambient_dir(audit, ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&directory, audit);
    let enrollment = match &request_data.authority {
        ObjectEffectAuthorization::Current { admitted, .. } => Some(fixture_rule_enrollment(
            request_data.policy,
            &admitted.repository,
            rules(1).authority,
            ObjectRuleEnrollmentState::NeverEnrolled,
        )),
        _ => None,
    };
    let authority = Authority(request_data.authority, enrollment);
    let actual = request_data.actual;
    let mut sink = Sink {
        path: request_data.sink.into(),
        acknowledged: request_data.acknowledged,
        receipt: None,
    };
    let registered = RegisteredObjectEffect::new(
        actual.operation.clone(),
        actual.effect,
        &authority,
        &mut sink,
        &journal,
    )
    .with_synced_policy(request_data.policy);
    let mut tool = HostedObjectTool::bind(
        registered,
        "Append one inert fixture row",
        repo,
        &context(),
        request_data.origin,
        actual.clone(),
    )?;
    let mut raw = Vec::new();
    serve_with_hosted_object_tool(
        Cursor::new(request(1, TOOL, json!({}))),
        &mut raw,
        server_repo,
        server_runtime,
        &mut tool,
    )?;
    Ok(response(&raw, 1))
}

fn read_sink(path: &Path) -> Vec<u8> {
    match fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
        Err(e) => panic!("{e}"),
    }
}

#[test]
fn non_rust_two_wi_batch_has_real_effects_only_for_exact_current_authorized_host_calls() {
    use ObjectExecutionOrigin::{AuthenticatedTask, NoTask, UntrustedReference};
    let fixture = Fixture::new();
    let ordinary_before = fixture.ordinary_status();
    assert_eq!(ordinary_before["workItemId"], OTHER_WI);
    let unrelated_contract = fixture.contract(OTHER_WI);
    let ordinary_source = fs::read(fixture.ordinary_repo.join("ordinary.js")).unwrap();
    let current = fixture.current_binding(Effect::Write);
    let policy =
        ConfiguredObjectPolicySession::synchronize(&fixture.repo, &current.repository).unwrap();
    let denied_sink = fixture.sink("must-not-be-created");
    let observe_denial = |case_id: &str, result: &str| {
        let sink_exists = denied_sink.exists();
        let receipt_queried = denied_sink.with_extension("receipt-observation").exists();
        let audit_entries = fs::read_dir(&fixture.audit).unwrap().count();
        let contract_unchanged = fixture.contract(OTHER_WI) == unrelated_contract;
        let source_unchanged =
            fs::read(fixture.ordinary_repo.join("ordinary.js")).unwrap() == ordinary_source;
        assert!(!sink_exists, "{case_id}");
        assert!(!receipt_queried, "{case_id}");
        assert_eq!(audit_entries, 0, "{case_id}");
        assert!(contract_unchanged && source_unchanged, "{case_id}");
        eprintln!(
            "effect_acceptance {}",
            json!({"caseId":case_id,"decision":result,"sinkExists":sink_exists,"receiptQueried":receipt_queried,"auditEntries":audit_entries,"unrelatedContractUnchanged":contract_unchanged,"unrelatedSourceUnchanged":source_unchanged})
        );
    };
    let strict_denied = |case_id: &str, actual: &ObjectExecutionBinding, origin, authority| {
        let out = run(
            &fixture.repo,
            &fixture.audit,
            Request {
                policy: &policy,
                origin,
                actual,
                authority,
                sink: &denied_sink,
                acknowledged: true,
            },
        );
        assert_eq!(out["isError"], true, "{out}");
        assert!(!denied_sink.exists());
        let reason = out["content"][0]["text"]
            .as_str()
            .expect("actual refusal code");
        assert!(!reason.is_empty());
        observe_denial(case_id, reason);
        out
    };
    let other_repo_binding = ObjectExecutionBinding {
        repository: digest("different synthetic repo"),
        ..current.clone()
    };
    let blocked_bind = result_for(
        &fixture.repo,
        &fixture.audit,
        Request {
            policy: &policy,
            origin: AuthenticatedTask,
            actual: &other_repo_binding,
            authority: authorization(&current),
            sink: &denied_sink,
            acknowledged: true,
        },
        &fixture.repo,
        &context(),
    )
    .unwrap_err();
    assert_eq!(blocked_bind.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(!denied_sink.exists());
    observe_denial("B01", &format!("{:?}", blocked_bind.kind()));

    let other_checkout = fixture.dir.path().join("other-checkout");
    git(
        &fixture.repo,
        &[
            "worktree",
            "add",
            "--detach",
            &sibling_worktree_operand(&fixture.repo, &other_checkout),
            "HEAD",
        ],
    );
    fs::create_dir_all(other_checkout.join(".ai")).unwrap();
    fs::copy(
        fixture.repo.join(".ai/cockpit.toml"),
        other_checkout.join(".ai/cockpit.toml"),
    )
    .unwrap();
    assert_eq!(
        cockpit_repository::repository_id(&other_checkout),
        current.repository,
        "control requires one logical repository with a distinct Git checkout",
    );
    assert_ne!(
        fixture.repo.canonicalize().unwrap(),
        other_checkout.canonicalize().unwrap()
    );

    let mut other_runtime = context();
    other_runtime.runtime_digest = digest("separate synthetic Runtime");
    for (case_id, server_repo, server_runtime) in [
        ("B02", other_checkout.as_path(), context()),
        ("B03", fixture.repo.as_path(), other_runtime),
    ] {
        let refused = result_for(
            &fixture.repo,
            &fixture.audit,
            Request {
                policy: &policy,
                origin: AuthenticatedTask,
                actual: &current,
                authority: authorization(&current),
                sink: &denied_sink,
                acknowledged: true,
            },
            server_repo,
            &server_runtime,
        )
        .unwrap();
        assert_eq!(refused["error"]["message"], "unknown tool", "{refused}");
        assert!(!denied_sink.exists());
        observe_denial(case_id, refused["error"]["message"].as_str().unwrap());
    }

    let stock_response = stock(&fixture.repo, 2, TOOL, json!({}));
    assert_eq!(stock_response["error"]["message"], "unknown tool");
    assert!(!denied_sink.exists());
    observe_denial("B04", stock_response["error"]["message"].as_str().unwrap());

    for (case_id, changed) in [
        (
            "B05",
            ObjectExecutionBinding {
                work_item: digest(OTHER_WI),
                ..current.clone()
            },
        ),
        (
            "B06",
            ObjectExecutionBinding {
                actor: digest("unapproved synthetic actor"),
                ..current.clone()
            },
        ),
        (
            "B07",
            ObjectExecutionBinding {
                scope: digest("unapproved synthetic scope"),
                ..current.clone()
            },
        ),
        (
            "B08",
            ObjectExecutionBinding {
                operation: digest("different synthetic operation"),
                ..current.clone()
            },
        ),
        (
            "B09",
            ObjectExecutionBinding {
                object: digest("different synthetic object"),
                ..current.clone()
            },
        ),
    ] {
        strict_denied(
            case_id,
            &changed,
            AuthenticatedTask,
            authorization(&current),
        );
    }
    let export = fixture.current_binding(Effect::Export);
    for (case_id, target) in [
        ("B10", None),
        (
            "B11",
            Some(ObjectExecutionDestination::Endpoint(digest(
                "unapproved synthetic receiver",
            ))),
        ),
    ] {
        let changed = ObjectExecutionBinding {
            destination: target,
            ..export.clone()
        };
        strict_denied(case_id, &changed, AuthenticatedTask, authorization(&export));
    }
    for (case_id, origin) in [("B12", UntrustedReference), ("B13", NoTask)] {
        strict_denied(case_id, &current, origin, authorization(&current));
    }
    for (case_id, authority) in [
        ("B14", ObjectEffectAuthorization::Withdrawn),
        ("B15", ObjectEffectAuthorization::Unverified),
    ] {
        strict_denied(case_id, &current, AuthenticatedTask, authority);
    }
    let mut stale_rules = authorization(&current);
    if let ObjectEffectAuthorization::Current { live_rules, .. } = &mut stale_rules {
        *live_rules = rules(2);
    }
    let stale = strict_denied("B16", &current, AuthenticatedTask, stale_rules);
    assert_eq!(
        stale["content"][0]["text"],
        "hosted_object_authority_denied"
    );
    assert_eq!(
        stale["content"][1]["text"],
        "rule_version_changed: synchronize the current rule and recheck authority before this effect"
    );
    let mut no_host = authorization(&current);
    if let ObjectEffectAuthorization::Current { host, .. } = &mut no_host {
        *host = HostEvidence::Unverified;
    }
    strict_denied("B17", &current, AuthenticatedTask, no_host);
    let wrong_attempt = ObjectExecutionBinding {
        attempt: 755u128.try_into().unwrap(),
        ..current.clone()
    };
    strict_denied(
        "B18",
        &wrong_attempt,
        AuthenticatedTask,
        authorization(&current),
    );
    fs::write(
        fixture.repo.join("app.js"),
        b"export const synthetic = 2;\n",
    )
    .unwrap();
    git(&fixture.repo, &["add", "app.js"]);
    git(
        &fixture.repo,
        &["commit", "-qm", "independent synthetic revision"],
    );
    let advanced = fixture.current_binding(Effect::Write);
    assert_ne!(advanced.scope, current.scope);
    strict_denied("B19", &current, AuthenticatedTask, authorization(&advanced));
    strict_denied("B20", &advanced, AuthenticatedTask, authorization(&current));
    assert!(fs::read_dir(&fixture.audit).unwrap().next().is_none());
    assert_eq!(fixture.contract(OTHER_WI), unrelated_contract);
    assert_eq!(
        fs::read(fixture.ordinary_repo.join("ordinary.js")).unwrap(),
        ordinary_source
    );
    let ordinary = fixture.ordinary_status();
    for field in ["workItemId", "lifecyclePhase", "humanDecisionRequired"] {
        assert_eq!(ordinary[field], ordinary_before[field], "{field}");
    }

    let ordinary_binding =
        fixture.binding_for(&fixture.ordinary_repo, OTHER_WI, Effect::Write, 804);
    let ordinary_policy = ConfiguredObjectPolicySession::synchronize(
        &fixture.ordinary_repo,
        &ordinary_binding.repository,
    )
    .unwrap();
    let ordinary_audit = fixture.sink("ordinary-effect-audit");
    fs::create_dir(&ordinary_audit).unwrap();
    let ordinary_sink = fixture.sink("ordinary-authorized-effect");
    let ordinary_effect = run(
        &fixture.ordinary_repo,
        &ordinary_audit,
        Request {
            policy: &ordinary_policy,
            origin: AuthenticatedTask,
            actual: &ordinary_binding,
            authority: authorization(&ordinary_binding),
            sink: &ordinary_sink,
            acknowledged: true,
        },
    );
    assert_eq!(
        ordinary_effect["structuredContent"]["state"], "recorded",
        "{ordinary_effect}"
    );
    let ordinary_bytes = read_sink(&ordinary_sink);
    assert_eq!(ordinary_bytes, MARKER);
    assert_eq!(
        ordinary_effect["structuredContent"]["evidence"],
        digest(&ordinary_bytes).to_string()
    );
    eprintln!(
        "effect_acceptance {}",
        json!({"caseId":"C07","decision":ordinary_effect["structuredContent"]["state"],"sinkBytes":ordinary_bytes.len(),"sinkDigest":digest(&ordinary_bytes).to_string(),"evidence":ordinary_effect["structuredContent"]["evidence"]})
    );

    let known = fixture.sink("one-known-effect");
    for case_id in ["C01", "C02"] {
        let out = run(
            &fixture.repo,
            &fixture.audit,
            Request {
                policy: &policy,
                origin: AuthenticatedTask,
                actual: &advanced,
                authority: authorization(&advanced),
                sink: &known,
                acknowledged: true,
            },
        );
        assert_eq!(out["structuredContent"]["state"], "recorded", "{out}");
        assert_eq!(
            out["structuredContent"]["evidence"],
            digest(MARKER).to_string()
        );
        let actual = read_sink(&known);
        assert_eq!(actual, MARKER);
        eprintln!(
            "effect_acceptance {}",
            json!({"caseId":case_id,"decision":out["structuredContent"]["state"],"sinkBytes":actual.len(),"sinkDigest":digest(&actual).to_string(),"evidence":out["structuredContent"]["evidence"]})
        );
    }

    let unknown = fixture.sink("one-unconfirmed-effect");
    let unknown_call = ObjectExecutionBinding {
        attempt: 802u128.try_into().unwrap(),
        ..advanced.clone()
    };
    for (index, case_id) in ["C03", "C04"].into_iter().enumerate() {
        let out = run(
            &fixture.repo,
            &fixture.audit,
            Request {
                policy: &policy,
                origin: AuthenticatedTask,
                actual: &unknown_call,
                authority: authorization(&unknown_call),
                sink: &unknown,
                acknowledged: false,
            },
        );
        assert_eq!(out["isError"], true, "{out}");
        assert_eq!(
            out["content"][0]["text"],
            "hosted_object_outcome_unconfirmed_do_not_retry"
        );
        let actual = read_sink(&unknown);
        assert_eq!(actual, MARKER);
        let query_log = fs::read_to_string(unknown.with_extension("receipt-observation")).unwrap();
        let queries: Vec<_> = query_log.lines().collect();
        assert_eq!(queries.len(), index + 1);
        assert!(queries[0].starts_with(&format!("{}:sha256:", unknown_call.attempt)));
        assert!(queries.iter().all(|query| *query == queries[0]));
        eprintln!(
            "effect_acceptance {}",
            json!({"caseId":case_id,"decision":out["content"][0]["text"],"sinkBytes":actual.len(),"sinkDigest":digest(&actual).to_string(),"observedOriginalReceiptQueries":queries})
        );
    }

    let concurrent = fixture.sink("one-concurrent-effect");
    let concurrent_call = ObjectExecutionBinding {
        attempt: 803u128.try_into().unwrap(),
        ..advanced.clone()
    };
    let start = Barrier::new(2);
    let responses = thread::scope(|scope| {
        let call = || {
            start.wait();
            run(
                &fixture.repo,
                &fixture.audit,
                Request {
                    policy: &policy,
                    origin: AuthenticatedTask,
                    actual: &concurrent_call,
                    authority: authorization(&concurrent_call),
                    sink: &concurrent,
                    acknowledged: true,
                },
            )
        };
        let a = scope.spawn(call);
        let b = scope.spawn(call);
        [a.join().unwrap(), b.join().unwrap()]
    });
    let concurrent_bytes = read_sink(&concurrent);
    assert_eq!(concurrent_bytes, MARKER);
    assert!(
        responses
            .iter()
            .any(|r| r["structuredContent"]["state"] == "recorded"),
        "{responses:?}"
    );
    eprintln!(
        "effect_acceptance {}",
        json!({"caseId":"C05","recordedResponses":responses.iter().filter(|r| r["structuredContent"]["state"] == "recorded").count(),"sinkBytes":concurrent_bytes.len(),"sinkDigest":digest(&concurrent_bytes).to_string()})
    );
    assert_eq!(fixture.contract(OTHER_WI), unrelated_contract);
    let ordinary = fixture.ordinary_status();
    for field in ["workItemId", "lifecyclePhase", "humanDecisionRequired"] {
        assert_eq!(ordinary[field], ordinary_before[field], "{field}");
    }
    let source_unchanged =
        fs::read(fixture.ordinary_repo.join("ordinary.js")).unwrap() == ordinary_source;
    assert!(source_unchanged);
    eprintln!(
        "effect_acceptance {}",
        json!({"caseId":"C06","unrelatedSourceUnchanged":source_unchanged,"unrelatedContractUnchanged":fixture.contract(OTHER_WI) == unrelated_contract,"unrelatedLifecycleUnchanged":ordinary["lifecyclePhase"] == ordinary_before["lifecyclePhase"],"unrelatedDecisionUnchanged":ordinary["humanDecisionRequired"] == ordinary_before["humanDecisionRequired"]})
    );
}

#[derive(Clone, Copy, Debug)]
enum LocalEffectCase {
    Read,
    Write,
    Export,
    Publish,
    Delete,
}

impl LocalEffectCase {
    fn effect(self) -> Effect {
        match self {
            Self::Read => Effect::ReadProtected,
            Self::Write => Effect::Write,
            Self::Export => Effect::Export,
            Self::Publish => Effect::Publish,
            Self::Delete => Effect::Delete,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Read => "read disposable input",
            Self::Write => "append disposable input",
            Self::Export => "copy disposable input to local export",
            Self::Publish => "publish local synthetic Git ref",
            Self::Delete => "delete disposable input",
        }
    }
}

const EFFECT_REF: &str = "refs/heads/synthetic-effect-publication";

struct LocalEffectSink {
    kind: LocalEffectCase,
    input: PathBuf,
    output: PathBuf,
    repo: PathBuf,
    calls: usize,
    read_result: Option<Vec<u8>>,
    receipt: Option<ObjectEffectReceipt>,
}

impl LocalEffectSink {
    fn snapshot(&self) -> Value {
        let observed = |path: &Path| match fs::read(path) {
            Ok(bytes) => Some(digest(bytes).to_string()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => panic!("cannot observe synthetic file: {error}"),
        };
        json!({
            "source": observed(&self.input),
            "export": observed(&self.output),
            "publication": git(&self.repo, &["for-each-ref", "--format=%(objectname)", EFFECT_REF]),
            "readResult": self.read_result.as_ref().map(|bytes| digest(bytes).to_string()),
            "calls": self.calls,
        })
    }
}

impl ObjectEffectSink for LocalEffectSink {
    fn commit_if_current(&mut self, call: &BoundObjectEffect<'_>) -> ObjectEffectCommit {
        assert_eq!(call.binding().effect, self.kind.effect());
        self.calls += 1;
        let evidence = match self.kind {
            LocalEffectCase::Read => {
                let bytes = fs::read(&self.input).unwrap();
                let evidence = digest(&bytes);
                self.read_result = Some(bytes);
                evidence
            }
            LocalEffectCase::Write => {
                let mut file = fs::OpenOptions::new()
                    .append(true)
                    .open(&self.input)
                    .unwrap();
                file.write_all(MARKER).unwrap();
                file.sync_all().unwrap();
                digest(fs::read(&self.input).unwrap())
            }
            LocalEffectCase::Export => {
                fs::copy(&self.input, &self.output).unwrap();
                digest(fs::read(&self.output).unwrap())
            }
            LocalEffectCase::Publish => {
                let head = git(&self.repo, &["rev-parse", "HEAD"]);
                git(&self.repo, &["update-ref", EFFECT_REF, &head]);
                digest(head)
            }
            LocalEffectCase::Delete => {
                fs::remove_file(&self.input).unwrap();
                assert!(!self.input.exists());
                digest("disposable input absent")
            }
        };
        self.receipt = Some(ObjectEffectReceipt::new(
            call.attempt(),
            call.receipt_binding().clone(),
            evidence,
        ));
        ObjectEffectCommit::Attempted
    }

    fn observe_exact_receipt(&self, _: &BoundObjectEffect<'_>) -> Option<ObjectEffectReceipt> {
        self.receipt.clone()
    }
}

fn actual_local_effect_case(kind: LocalEffectCase) {
    let fixture = Fixture::new();
    let mut sink = LocalEffectSink {
        kind,
        input: fixture.sink("disposable-input"),
        output: fixture.sink("local-synthetic-export"),
        repo: fixture.repo.clone(),
        calls: 0,
        read_result: None,
        receipt: None,
    };
    let original = b"synthetic non-sensitive input\n";
    fs::write(&sink.input, original).unwrap();
    let mut actual = fixture.current_binding(kind.effect());
    actual.operation = digest(kind.label());
    actual.object = digest(match kind {
        LocalEffectCase::Publish => EFFECT_REF,
        _ => "disposable-input",
    });
    actual.destination = match kind {
        LocalEffectCase::Export => Some(ObjectExecutionDestination::Endpoint(digest(
            "local-synthetic-export",
        ))),
        LocalEffectCase::Publish => Some(ObjectExecutionDestination::Endpoint(digest(EFFECT_REF))),
        _ => None,
    };
    let policy =
        ConfiguredObjectPolicySession::synchronize(&fixture.repo, &actual.repository).unwrap();
    let directory = Dir::open_ambient_dir(&fixture.audit, ambient_authority()).unwrap();
    let journal = ManagedGitEffectAudit::new(&directory, &fixture.audit);
    let enrollment = fixture_rule_enrollment(
        &policy,
        &actual.repository,
        rules(1).authority,
        ObjectRuleEnrollmentState::NeverEnrolled,
    );
    let before = sink.snapshot();
    let wrong_object = ObjectExecutionBinding {
        object: digest("different disposable object"),
        ..actual.clone()
    };
    for (accepted, admitted) in [(false, &wrong_object), (true, &actual)] {
        let result = {
            let authority = Authority(authorization(admitted), Some(enrollment.clone()));
            let registered = RegisteredObjectEffect::new(
                actual.operation.clone(),
                actual.effect,
                &authority,
                &mut sink,
                &journal,
            )
            .with_synced_policy(&policy);
            let mut tool = HostedObjectTool::bind(
                registered,
                kind.label(),
                &fixture.repo,
                &context(),
                ObjectExecutionOrigin::AuthenticatedTask,
                actual.clone(),
            )
            .unwrap();
            let mut bytes = Vec::new();
            serve_with_hosted_object_tool(
                Cursor::new(request(1, TOOL, json!({}))),
                &mut bytes,
                &fixture.repo,
                &context(),
                &mut tool,
            )
            .unwrap();
            response(&bytes, 1)["result"].clone()
        };
        let after = sink.snapshot();
        if accepted {
            assert_eq!(result["structuredContent"]["state"], "recorded", "{result}");
            assert_eq!(after["calls"], 1);
            let mut expected = before.clone();
            expected["calls"] = json!(1);
            let changed_field = match kind {
                LocalEffectCase::Read => "readResult",
                LocalEffectCase::Write | LocalEffectCase::Delete => "source",
                LocalEffectCase::Export => "export",
                LocalEffectCase::Publish => "publication",
            };
            expected[changed_field] = after[changed_field].clone();
            assert_ne!(after[changed_field], before[changed_field]);
            assert_eq!(after, expected, "no unrelated fixture state may change");
            assert_eq!(
                result["structuredContent"]["evidence"],
                match kind {
                    LocalEffectCase::Read | LocalEffectCase::Export => digest(original).to_string(),
                    LocalEffectCase::Write =>
                        digest([original.as_slice(), MARKER].concat()).to_string(),
                    LocalEffectCase::Publish =>
                        digest(after["publication"].as_str().unwrap()).to_string(),
                    LocalEffectCase::Delete => digest("disposable input absent").to_string(),
                }
            );
            match kind {
                LocalEffectCase::Read => {
                    assert_eq!(sink.read_result.as_deref(), Some(original.as_slice()))
                }
                LocalEffectCase::Write => assert_eq!(
                    fs::read(&sink.input).unwrap(),
                    [original.as_slice(), MARKER].concat()
                ),
                LocalEffectCase::Export => assert_eq!(fs::read(&sink.output).unwrap(), original),
                LocalEffectCase::Publish => assert_eq!(
                    after["publication"],
                    git(&fixture.repo, &["rev-parse", "HEAD"])
                ),
                LocalEffectCase::Delete => assert!(!sink.input.exists()),
            }
        } else {
            assert_eq!(result["isError"], true, "{result}");
            assert_eq!(after, before);
            assert!(sink.receipt.is_none());
            assert_eq!(fs::read_dir(&fixture.audit).unwrap().count(), 0);
        }
        eprintln!(
            "distinct_effect_acceptance {}",
            json!({
                "case":kind.label(),"authorized":accepted,"before":before,"after":after,
                "decision":result,
            })
        );
    }
}

#[test]
fn actual_local_read_effect() {
    actual_local_effect_case(LocalEffectCase::Read);
}
#[test]
fn actual_local_write_effect() {
    actual_local_effect_case(LocalEffectCase::Write);
}
#[test]
fn actual_local_export_effect() {
    actual_local_effect_case(LocalEffectCase::Export);
}
#[test]
fn actual_local_git_publication_effect() {
    actual_local_effect_case(LocalEffectCase::Publish);
}
#[test]
fn actual_local_delete_effect() {
    actual_local_effect_case(LocalEffectCase::Delete);
}
