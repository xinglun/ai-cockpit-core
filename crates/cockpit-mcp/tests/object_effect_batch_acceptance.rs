use cap_std::{ambient_authority, fs::Dir};
use cockpit_core::{
    Digest,
    governance::{
        governance_assurance::{Effect, ExecutionPath, HostEvidence, RuleAuthority},
        governance_rule_change::RuleAuthorityVersion,
        object_execution::{
            ObjectExecutionBinding, ObjectExecutionDestination, ObjectExecutionOrigin,
            ObjectExecutionRuleBinding, ObjectRuleDecision,
        },
    },
};
use cockpit_mcp::{HostedObjectTool, serve_with_hosted_object_tool, serve_with_repo};
use cockpit_protocol::{PROTOCOL_VERSION, RuntimeContext};
use cockpit_repository::{
    governance::{
        audit::OperationId,
        managed_project_effect::{
            BoundObjectEffect, ObjectEffectAuthority, ObjectEffectAuthorization,
            ObjectEffectCommit, ObjectEffectReceipt, ObjectEffectSink, RegisteredObjectEffect,
        },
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

fn gid(number: u128) -> OperationId {
    OperationId::new(number.try_into().unwrap())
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

struct Fixture {
    dir: tempfile::TempDir,
    repo: PathBuf,
    audit: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("synthetic-js-project");
        let audit = dir.path().join("trusted-audit");
        fs::create_dir(&repo).unwrap();
        fs::create_dir(&audit).unwrap();
        fs::write(
            repo.join("package.json"),
            br#"{"name":"synthetic-only","private":true}"#,
        )
        .unwrap();
        fs::write(repo.join("app.js"), b"export const synthetic = 1;\n").unwrap();
        fs::write(repo.join("ordinary.js"), b"export const ordinary = 1;\n").unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["add", "package.json", "app.js", "ordinary.js"]);
        git(&repo, &["commit", "-qm", "synthetic baseline"]);
        cockpit_repository::attach(&repo).unwrap();
        assert!(!repo.join("Cargo.toml").exists());
        for (id, scope) in [(WI, "app.js"), (OTHER_WI, "ordinary.js")] {
            let result = stock(
                &repo,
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
        Self { dir, repo, audit }
    }

    fn contract(&self, id: &str) -> Vec<u8> {
        fs::read(
            self.repo
                .join(format!(".ai/work-items/active/{id}.contract.json")),
        )
        .unwrap()
    }

    fn current_binding(&self, effect: Effect) -> ObjectExecutionBinding {
        let current_revision = git(&self.repo, &["rev-parse", "HEAD"]);
        let mut scope = self.contract(WI);
        scope.extend_from_slice(current_revision.as_bytes());
        ObjectExecutionBinding {
            repository: cockpit_repository::repository_id(&self.repo),
            work_item: digest(WI),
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
        let r = stock(&self.repo, 12, "work_item_status", json!({"id":OTHER_WI}));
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

fn authorization(
    attempt: OperationId,
    current: &ObjectExecutionBinding,
) -> ObjectEffectAuthorization {
    ObjectEffectAuthorization::Current {
        attempt,
        admitted: Box::new(current.clone()),
        reviewed_rules: rules(1),
        live_rules: rules(1),
        effect: ObjectRuleDecision::Permit,
        host: HostEvidence::Current {
            execution: ExecutionPath::Enforced,
            rule_authority: RuleAuthority::BuiltIn,
        },
    }
}

struct Authority(ObjectEffectAuthorization);
impl ObjectEffectAuthority for Authority {
    fn current(&self, _: &ObjectExecutionBinding) -> ObjectEffectAuthorization {
        self.0.clone()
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
    fn observe_exact_receipt(&self, _: &BoundObjectEffect<'_>) -> Option<ObjectEffectReceipt> {
        self.receipt.clone()
    }
}

struct Request<'a> {
    origin: ObjectExecutionOrigin,
    actual: &'a ObjectExecutionBinding,
    authority: ObjectEffectAuthorization,
    sink: &'a Path,
    acknowledged: bool,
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
    let authority = Authority(request_data.authority);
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
    );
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
    let ordinary_source = fs::read(fixture.repo.join("ordinary.js")).unwrap();
    let current = fixture.current_binding(Effect::Write);
    let denied_sink = fixture.sink("must-not-be-created");
    let attempt = gid(801);
    let strict_denied = |actual: &ObjectExecutionBinding, origin, authority| {
        let out = run(
            &fixture.repo,
            &fixture.audit,
            Request {
                origin,
                actual,
                authority,
                sink: &denied_sink,
                acknowledged: true,
            },
        );
        assert_eq!(out["isError"], true, "{out}");
        assert!(!denied_sink.exists());
    };
    let other_repo_binding = ObjectExecutionBinding {
        repository: digest("different synthetic repo"),
        ..current.clone()
    };
    let blocked_bind = result_for(
        &fixture.repo,
        &fixture.audit,
        Request {
            origin: AuthenticatedTask,
            actual: &other_repo_binding,
            authority: authorization(attempt, &current),
            sink: &denied_sink,
            acknowledged: true,
        },
        &fixture.repo,
        &context(),
    )
    .unwrap_err();
    assert_eq!(blocked_bind.kind(), std::io::ErrorKind::PermissionDenied);
    assert!(!denied_sink.exists());

    let other_checkout = fixture.dir.path().join("other-checkout");
    git(
        &fixture.repo,
        &[
            "worktree",
            "add",
            "--detach",
            other_checkout.to_str().unwrap(),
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
    for (server_repo, server_runtime) in [
        (other_checkout.as_path(), context()),
        (fixture.repo.as_path(), other_runtime),
    ] {
        let refused = result_for(
            &fixture.repo,
            &fixture.audit,
            Request {
                origin: AuthenticatedTask,
                actual: &current,
                authority: authorization(attempt, &current),
                sink: &denied_sink,
                acknowledged: true,
            },
            server_repo,
            &server_runtime,
        )
        .unwrap();
        assert_eq!(refused["error"]["message"], "unknown tool", "{refused}");
        assert!(!denied_sink.exists());
    }

    let stock_response = stock(&fixture.repo, 2, TOOL, json!({}));
    assert_eq!(stock_response["error"]["message"], "unknown tool");
    assert!(!denied_sink.exists());

    for changed in [
        ObjectExecutionBinding {
            work_item: digest(OTHER_WI),
            ..current.clone()
        },
        ObjectExecutionBinding {
            actor: digest("unapproved synthetic actor"),
            ..current.clone()
        },
        ObjectExecutionBinding {
            scope: digest("unapproved synthetic scope"),
            ..current.clone()
        },
        ObjectExecutionBinding {
            operation: digest("different synthetic operation"),
            ..current.clone()
        },
        ObjectExecutionBinding {
            object: digest("different synthetic object"),
            ..current.clone()
        },
    ] {
        strict_denied(
            &changed,
            AuthenticatedTask,
            authorization(attempt, &current),
        );
    }
    let export = fixture.current_binding(Effect::Export);
    for target in [
        None,
        Some(ObjectExecutionDestination::Endpoint(digest(
            "unapproved synthetic receiver",
        ))),
    ] {
        let changed = ObjectExecutionBinding {
            destination: target,
            ..export.clone()
        };
        strict_denied(&changed, AuthenticatedTask, authorization(attempt, &export));
    }
    for origin in [UntrustedReference, NoTask] {
        strict_denied(&current, origin, authorization(attempt, &current));
    }
    for authority in [
        ObjectEffectAuthorization::Withdrawn,
        ObjectEffectAuthorization::Unverified,
    ] {
        strict_denied(&current, AuthenticatedTask, authority);
    }
    let mut stale_rules = authorization(attempt, &current);
    if let ObjectEffectAuthorization::Current { live_rules, .. } = &mut stale_rules {
        *live_rules = rules(2);
    }
    strict_denied(&current, AuthenticatedTask, stale_rules);
    let mut no_host = authorization(attempt, &current);
    if let ObjectEffectAuthorization::Current { host, .. } = &mut no_host {
        *host = HostEvidence::Unverified;
    }
    strict_denied(&current, AuthenticatedTask, no_host);
    let mut no_policy = authorization(attempt, &current);
    if let ObjectEffectAuthorization::Current { effect, .. } = &mut no_policy {
        *effect = ObjectRuleDecision::Deny;
    }
    strict_denied(&current, AuthenticatedTask, no_policy);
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
    strict_denied(
        &current,
        AuthenticatedTask,
        authorization(attempt, &advanced),
    );
    assert!(fs::read_dir(&fixture.audit).unwrap().next().is_none());
    assert_eq!(fixture.contract(OTHER_WI), unrelated_contract);
    assert_eq!(
        fs::read(fixture.repo.join("ordinary.js")).unwrap(),
        ordinary_source
    );
    let ordinary = fixture.ordinary_status();
    for field in ["workItemId", "lifecyclePhase", "humanDecisionRequired"] {
        assert_eq!(ordinary[field], ordinary_before[field], "{field}");
    }

    let known = fixture.sink("one-known-effect");
    for _ in 0..2 {
        let out = run(
            &fixture.repo,
            &fixture.audit,
            Request {
                origin: AuthenticatedTask,
                actual: &advanced,
                authority: authorization(attempt, &advanced),
                sink: &known,
                acknowledged: true,
            },
        );
        assert_eq!(out["structuredContent"]["state"], "recorded", "{out}");
        assert_eq!(
            out["structuredContent"]["evidence"],
            digest(MARKER).to_string()
        );
        assert_eq!(read_sink(&known), MARKER);
    }

    let unknown = fixture.sink("one-unconfirmed-effect");
    for _ in 0..2 {
        let out = run(
            &fixture.repo,
            &fixture.audit,
            Request {
                origin: AuthenticatedTask,
                actual: &advanced,
                authority: authorization(gid(802), &advanced),
                sink: &unknown,
                acknowledged: false,
            },
        );
        assert_eq!(out["isError"], true, "{out}");
        assert_eq!(
            out["content"][0]["text"],
            "hosted_object_outcome_unconfirmed_do_not_retry"
        );
        assert_eq!(read_sink(&unknown), MARKER);
    }

    let concurrent = fixture.sink("one-concurrent-effect");
    let start = Barrier::new(2);
    let responses = thread::scope(|scope| {
        let call = || {
            start.wait();
            run(
                &fixture.repo,
                &fixture.audit,
                Request {
                    origin: AuthenticatedTask,
                    actual: &advanced,
                    authority: authorization(gid(803), &advanced),
                    sink: &concurrent,
                    acknowledged: true,
                },
            )
        };
        let a = scope.spawn(call);
        let b = scope.spawn(call);
        [a.join().unwrap(), b.join().unwrap()]
    });
    assert_eq!(read_sink(&concurrent), MARKER);
    assert!(
        responses
            .iter()
            .any(|r| r["structuredContent"]["state"] == "recorded"),
        "{responses:?}"
    );
    assert_eq!(fixture.contract(OTHER_WI), unrelated_contract);
    let ordinary = fixture.ordinary_status();
    for field in ["workItemId", "lifecyclePhase", "humanDecisionRequired"] {
        assert_eq!(ordinary[field], ordinary_before[field], "{field}");
    }
}
