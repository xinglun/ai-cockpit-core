use super::{
    handle_repo_stdio_request, handle_request, require_compatible, serve_repo_requests,
    tool_error_response,
};
use cockpit_core::{
    Digest,
    governance::object_execution::{
        ObjectExecutionBinding, ObjectExecutionOrigin, ObjectExecutionRefusal,
    },
};
use cockpit_git::with_observation_deadline;
use cockpit_protocol::RuntimeContext;
use cockpit_repository::governance::managed_project_effect::{
    ManagedObjectEffectJournalPort, ManagedObjectEffectResult, ObjectEffectAuthority,
    ObjectEffectSink, RegisteredObjectEffect,
};
use cockpit_repository::{AttachedCheckoutIdentity, observe_attached_checkout_identity};
use serde::{Deserialize, de::IgnoredAny};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    io::{self, BufRead, Write},
    path::Path,
    time::{Duration, Instant},
};

const TOOL: &str = "invoke_hosted_object_effect";

fn hosted_authority_denied(id: Value, refusal: ObjectExecutionRefusal) -> Value {
    let detail = match refusal {
        ObjectExecutionRefusal::RuleVersionChanged => Some(
            "rule_version_changed: synchronize the current rule and recheck authority before this effect",
        ),
        ObjectExecutionRefusal::PolicyUnverified => Some(
            "policy_unverified: verify current project enrollment and authority before this effect",
        ),
        _ => None,
    };
    let mut response = tool_error_response(id, "hosted_object_authority_denied");
    if let Some(detail) = detail
        && let Some(content) = response["result"]["content"].as_array_mut()
    {
        content.push(json!({"type":"text","text":detail}));
    }
    response
}

fn tool_definition(title: &str) -> Value {
    json!({
        "name": TOOL,
        "title": title,
        "description": "Invoke the exact object effect prebound by this trusted host session. This tool does not supply or request authority.",
        "inputSchema": {"type":"object","properties":{},"additionalProperties":false}
    })
}

pub(super) fn is_invocation(request: &Value) -> bool {
    request["method"] == "tools/call" && request["params"]["name"] == TOOL
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InvokeRequest {
    jsonrpc: String,
    id: Value,
    method: String,
    params: InvokeParameters,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InvokeParameters {
    name: String,
    #[serde(default)]
    arguments: BTreeMap<String, IgnoredAny>,
}

pub(super) fn valid_invocation(line: &str) -> bool {
    if line.len() > 4096 {
        return false;
    }
    serde_json::from_str::<InvokeRequest>(line).is_ok_and(|request| {
        request.jsonrpc == "2.0"
            && request.method == "tools/call"
            && request.params.name == TOOL
            && request.params.arguments.is_empty()
            && (request.id.is_string() || request.id.is_i64() || request.id.is_u64())
    })
}

fn observe_hosted_repository(repo: &Path, identity: &Digest) -> Option<AttachedCheckoutIdentity> {
    with_observation_deadline(Instant::now() + Duration::from_secs(5), || {
        observe_attached_checkout_identity(repo, identity).ok()
    })
}

pub struct HostedObjectTool<'a, A, S, J> {
    executor: RegisteredObjectEffect<'a, A, S, J>,
    title: &'static str,
    repository: AttachedCheckoutIdentity,
    runtime: RuntimeContext,
    origin: ObjectExecutionOrigin,
    binding: ObjectExecutionBinding,
}

impl<'a, A, S, J> HostedObjectTool<'a, A, S, J>
where
    A: ObjectEffectAuthority,
    S: ObjectEffectSink,
    J: ManagedObjectEffectJournalPort,
{
    pub fn bind(
        executor: RegisteredObjectEffect<'a, A, S, J>,
        title: &'static str,
        repo: &Path,
        runtime: &RuntimeContext,
        origin: ObjectExecutionOrigin,
        binding: ObjectExecutionBinding,
    ) -> io::Result<Self> {
        let unavailable = || {
            io::Error::new(
                io::ErrorKind::PermissionDenied,
                "hosted_object_repository_binding_unavailable",
            )
        };
        let repository =
            observe_hosted_repository(repo, &binding.repository).ok_or_else(unavailable)?;
        if !executor.is_policy_bound_to(&repository) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "hosted_object_synchronized_policy_unavailable",
            ));
        }
        require_compatible(repository.checkout(), runtime).map_err(|_| unavailable())?;
        Ok(Self {
            executor,
            title,
            repository,
            runtime: runtime.clone(),
            origin,
            binding,
        })
    }

    fn matches_server(&self, repo: &Path, runtime: &RuntimeContext) -> bool {
        runtime == &self.runtime
            && observe_hosted_repository(repo, self.repository.repository()).as_ref()
                == Some(&self.repository)
            && require_compatible(self.repository.checkout(), runtime).is_ok()
    }

    fn handle(
        &mut self,
        request: &Value,
        raw: &str,
        repo: &Path,
        runtime: &cockpit_protocol::RuntimeContext,
    ) -> Option<Value> {
        let list = request["method"] == "tools/list";
        if (!list && !is_invocation(request)) || !self.matches_server(repo, runtime) {
            return None;
        }
        if list {
            let mut response = handle_request(request, runtime);
            response["result"]["tools"]
                .as_array_mut()?
                .push(tool_definition(self.title));
            return Some(response);
        }
        let Some(id) = request.get("id").cloned() else {
            return Some(Value::Null);
        };
        if !valid_invocation(raw) {
            return Some(tool_error_response(id, "invalid_hosted_object_invocation"));
        }
        Some(
            match self.executor.execute(repo, self.origin, &self.binding) {
                ManagedObjectEffectResult::Recorded { evidence } => json!({
                    "jsonrpc":"2.0","id":id,"result":{
                        "content":[{"type":"text","text":"The registered effect has an independently observed receipt."}],
                        "structuredContent":{"state":"recorded","evidence":evidence},
                        "isError":false,
                    }
                }),
                ManagedObjectEffectResult::EnforcementUnavailable
                | ManagedObjectEffectResult::ContinueIndependent => {
                    tool_error_response(id, "hosted_object_enforcement_unavailable")
                }
                ManagedObjectEffectResult::Blocked(refusal) => hosted_authority_denied(id, refusal),
                ManagedObjectEffectResult::AttemptConflict => {
                    tool_error_response(id, "hosted_object_attempt_conflict")
                }
                ManagedObjectEffectResult::AuditUnavailableBeforeEffect => {
                    tool_error_response(id, "hosted_object_audit_unavailable_before_effect")
                }
                ManagedObjectEffectResult::RejectedAtCommit => {
                    tool_error_response(id, "hosted_object_authority_changed_before_effect")
                }
                ManagedObjectEffectResult::AwaitingIndependentReceipt => {
                    tool_error_response(id, "hosted_object_outcome_unconfirmed_do_not_retry")
                }
            },
        )
    }
}

pub fn serve_with_hosted_object_tool<R, W, A, S, J>(
    reader: R,
    writer: W,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    hosted: &mut HostedObjectTool<'_, A, S, J>,
) -> io::Result<()>
where
    R: BufRead,
    W: Write,
    A: ObjectEffectAuthority,
    S: ObjectEffectSink,
    J: ManagedObjectEffectJournalPort,
{
    serve_repo_requests(reader, writer, |request, raw| {
        hosted
            .handle(request, raw, repo, runtime)
            .unwrap_or_else(|| {
                handle_repo_stdio_request(request, raw, repo, runtime, None, None, &|_, _, _| {})
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosted_object_invocation_uses_exact_raw_wire_without_authority_selectors() {
        assert!(valid_invocation(
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"invoke_hosted_object_effect","arguments":{}}}"#
        ));
        assert!(valid_invocation(
            r#"{"jsonrpc":"2.0","id":"one","method":"tools/call","params":{"name":"invoke_hosted_object_effect"}}"#
        ));
        for request in [
            r#"{"jsonrpc":"2.0","method":"tools/call","params":{"name":"invoke_hosted_object_effect"}}"#,
            r#"{"jsonrpc":"2.0","id":null,"method":"tools/call","params":{"name":"invoke_hosted_object_effect"}}"#,
            r#"{"jsonrpc":"2.0","id":1.5,"method":"tools/call","params":{"name":"invoke_hosted_object_effect"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"invoke_hosted_object_effect","arguments":null}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"invoke_hosted_object_effect","arguments":[]}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"invoke_hosted_object_effect","arguments":{"effect":"write"}}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"other","name":"invoke_hosted_object_effect"}}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"invoke_hosted_object_effect","arguments":{},"arguments":{}}}"#,
        ] {
            assert!(!valid_invocation(request), "{request}");
        }
    }
}
