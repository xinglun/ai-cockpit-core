use cockpit_agent::gitlab_observation::{
    GitlabObservationHost, OBSERVE_ABOUT, OBSERVE_IID, OBSERVE_IID_HELP, OBSERVE_TOOL,
    observe_host_merge,
};
use serde_json::{Value, json};
use sha2::{Digest as ShaDigest, Sha256};
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

mod ci_admission;

fn legacy_source_payload_schema(plan: bool) -> Value {
    let directory_binding = object_schema(
        json!({
            "rootIdentity":{"type":"array","items":{"type":"integer","minimum":0},"minItems":2,"maxItems":2},
            "gitCommonDirectory":{"type":"string"},
            "gitCommonDirectoryIdentity":{"type":"array","items":{"type":"integer","minimum":0},"minItems":2,"maxItems":2}
        }),
        &[
            "rootIdentity",
            "gitCommonDirectory",
            "gitCommonDirectoryIdentity",
        ],
    );
    let properties = if plan {
        json!({
            "schemaVersion":{"type":"integer","const":1}, "kind":{"type":"string","const":"legacy_closeout_source_plan"},"state":{"type":"string","const":"prepared"},
            "operation":{"type":"string","enum":["register","resume","extend","resume_extension"]},
            "repositoryId":{"type":"string"},"workItemId":{"type":"string"},"destinationRoot":{"type":"string"},"destinationBinding":directory_binding,"sourceBinding":{"anyOf":[directory_binding,{"type":"null"}]},"registrationBytes":{"type":"string"},"requirementBytes":{"type":"string"},"registrationRawDigest":{"type":"string"},"requirementRawDigest":{"type":"string"},"observationDigest":{"type":"string"},"planDigest":{"type":"string"},"extensionBytes":{"type":["string","null"]},"extensionRawDigest":{"type":["string","null"]}
        })
    } else {
        json!({
            "schemaVersion":{"type":"integer","const":1}, "operation":{"type":"string","enum":["register","resume","extend","resume_extension"]},
            "sourceRevision":{"type":["string","null"]},"actor":{"type":["string","null"]},"authoritySource":{"type":["string","null"]},"reason":{"type":["string","null"]},"sourceAccepted":{"type":"boolean"},"originalRegistrationBytes":{"type":["string","null"]},"originalRequirementRawDigest":{"type":["string","null"]},"transitionBytes":{"type":["string","null"]},"originalExtensionBytes":{"type":["string","null"]},"originalExtensionRawDigest":{"type":["string","null"]}
        })
    };
    let required = if plan {
        vec![
            "schemaVersion",
            "kind",
            "state",
            "operation",
            "repositoryId",
            "workItemId",
            "destinationRoot",
            "destinationBinding",
            "sourceBinding",
            "registrationBytes",
            "requirementBytes",
            "registrationRawDigest",
            "requirementRawDigest",
            "observationDigest",
            "planDigest",
        ]
    } else {
        vec!["schemaVersion", "operation"]
    };
    object_schema(properties, &required)
}

fn string_property(description: &str) -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "description": description,
    })
}

fn object_schema(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({
        "type": "object",
        "properties": properties,
        "additionalProperties": false,
    });
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

fn one_of_aliases(names: &[&str]) -> Value {
    Value::Array(
        names
            .iter()
            .map(|name| json!({"required": [name]}))
            .collect(),
    )
}

fn parameter_schema(spec: &cockpit_protocol::InterfaceParameterSpec) -> Value {
    let wire_type = match spec.wire_type {
        "enum" => "string",
        other => other,
    };
    let mut schema = json!({
        "type": wire_type,
        "description": spec.description,
    });
    if !spec.enum_values.is_empty() {
        schema["enum"] = json!(spec.enum_values);
    }
    if let Some(default) = spec.default {
        schema["default"] = if spec.wire_type == "boolean" {
            json!(default == "true")
        } else {
            json!(default)
        };
    }
    schema
}

fn outcome_parameter_schema(spec: &cockpit_protocol::OutcomeInterfaceParameterSpec) -> Value {
    let wire_type = match spec.wire_type.as_str() {
        "enum" => "string",
        other => other,
    };
    let mut schema = json!({
        "type": wire_type,
        "description": spec.description,
    });
    if !spec.enum_values.is_empty() {
        schema["enum"] = json!(spec.enum_values);
    }
    if let Some(default) = &spec.default {
        schema["default"] = if spec.wire_type == "boolean" {
            json!(default == "true")
        } else {
            json!(default)
        };
    }
    schema
}

fn outcome_parameter_properties() -> serde_json::Map<String, Value> {
    let specs = cockpit_protocol::work_item_outcome_mcp_request_parameter_specs();
    let mut properties = serde_json::Map::new();
    for spec in specs {
        properties.insert(spec.name.clone(), outcome_parameter_schema(&spec));
        for alias in &spec.aliases {
            let mut alias_schema = outcome_parameter_schema(&spec);
            alias_schema["description"] = json!(format!("Deprecated alias for {}.", spec.name));
            properties.insert(alias.to_owned(), alias_schema);
        }
    }
    properties
}

fn string_array_schema() -> Value {
    json!({"type": "array", "items": {"type": "string"}})
}

fn digest_schema() -> Value {
    json!({"type": "string", "pattern": "^sha256:[0-9a-f]{64}$"})
}

fn task_authorization_batch_caller_schema() -> Value {
    object_schema(
        json!({
            "schemaVersion": {"type":"integer", "const":1},
            "actor": string_property("Explicit member agent actor; this self-declared value does not authenticate a person."),
            "authoritySource": string_property("Exact member authority source from its current owner-reviewed policy."),
            "assurance": {"type":"string", "const":"self_declared"}
        }),
        &["schemaVersion", "actor", "authoritySource", "assurance"],
    )
}

fn task_authorization_batch_budget_schema() -> Value {
    object_schema(
        json!({
            "startQuota": {"type":"integer", "minimum":1},
            "retryBudgetByCheck": {
                "type":"object",
                "additionalProperties":{"type":"integer", "minimum":0, "maximum":2}
            }
        }),
        &["startQuota"],
    )
}

fn task_authorization_batch_member_schema() -> Value {
    let target = object_schema(
        json!({
            "provider": string_property("Exact provider name."),
            "repository": string_property("Exact provider repository."),
            "baseBranch": string_property("Exact owner-reviewed destination branch.")
        }),
        &["provider", "repository", "baseBranch"],
    );
    object_schema(
        json!({
            "workItemId": string_property("One explicit active Work Item; no wildcard or future member."),
            "contractDigest": digest_schema(),
            "snapshotDigest": digest_schema(),
            "scopeDigest": digest_schema(),
            "parentGrantId": digest_schema(),
            "actor": string_property("Exact member agent actor."),
            "authoritySource": string_property("Exact member owner-reviewed authority source."),
            "expiresAt": {"type":"string", "format":"date-time"},
            "actions": {"type":"array", "minItems":1, "items":{"type":"string", "enum":cockpit_protocol::TASK_AUTHORIZATION_ACTIONS}},
            "publicTarget": {"anyOf":[target, {"type":"null"}]},
            "budget": task_authorization_batch_budget_schema()
        }),
        &[
            "workItemId",
            "contractDigest",
            "snapshotDigest",
            "scopeDigest",
            "parentGrantId",
            "actor",
            "authoritySource",
            "expiresAt",
            "actions",
            "publicTarget",
            "budget",
        ],
    )
}

fn task_authorization_batch_manifest_schema() -> Value {
    object_schema(
        json!({
            "schemaVersion":{"type":"integer", "const":cockpit_protocol::TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION},
            "repositoryId":string_property("Repository identity shared by every exact member."),
            "members":{"type":"array", "minItems":1, "items":task_authorization_batch_member_schema()},
            "manifestDigest":digest_schema()
        }),
        &["schemaVersion", "repositoryId", "members", "manifestDigest"],
    )
}

fn task_authorization_batch_review_schema() -> Value {
    object_schema(
        json!({
            "schemaVersion":{"type":"integer", "const":cockpit_protocol::TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION},
            "repositoryId":string_property("Repository identity of the reviewed manifest."),
            "manifestDigest":digest_schema(),
            "decision":{"type":"string", "enum":["confirm_review", "reject"]},
            "reviewerActor":string_property("Explicit reviewer claim; the value is not identity authentication."),
            "authoritySource":string_property("Source of the explicit review decision."),
            "recordedAt":{"type":"string", "format":"date-time"},
            "reason":string_property("Reason for this exact manifest decision.")
        }),
        &[
            "schemaVersion",
            "repositoryId",
            "manifestDigest",
            "decision",
            "reviewerActor",
            "authoritySource",
            "recordedAt",
            "reason",
        ],
    )
}

fn task_authorization_batch_request_schema(fields: Value, required: &[&str]) -> Value {
    let mut properties = serde_json::Map::new();
    properties.insert(
        "schemaVersion".into(),
        json!({"type":"integer", "const":cockpit_protocol::TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION}),
    );
    properties.insert("manifestDigest".into(), digest_schema());
    properties.insert(
        "workItemId".into(),
        string_property("Exact selected member Work Item."),
    );
    for (key, value) in fields.as_object().into_iter().flatten() {
        properties.insert(key.clone(), value.clone());
    }
    let mut needed = vec!["schemaVersion", "manifestDigest", "workItemId"];
    needed.extend_from_slice(required);
    object_schema(Value::Object(properties), &needed)
}

fn task_authorization_batch_start_schema() -> Value {
    task_authorization_batch_request_schema(
        json!({
            "operationId":string_property("Stable idempotency key for this member start."),
            "action":{"type":"string", "enum":cockpit_protocol::TASK_AUTHORIZATION_ACTIONS},
            "caller":task_authorization_batch_caller_schema()
        }),
        &["operationId", "action", "caller"],
    )
}

fn task_authorization_batch_check_schema() -> Value {
    task_authorization_batch_request_schema(
        json!({
            "operationId":string_property("Stable operation identity for this member run."),
            "checkId":string_property("Exact Contract-declared check command; no aliases or globs."),
            "caller":task_authorization_batch_caller_schema()
        }),
        &["operationId", "checkId", "caller"],
    )
}

fn task_authorization_batch_outcome_schema() -> Value {
    task_authorization_batch_request_schema(
        json!({
            "operationId":string_property("Exact reserved operation identity."),
            "checkId":string_property("Exact Contract-declared check command."),
            "attempt":{"type":"integer", "minimum":1},
            "outcome":{"type":"string", "enum":["passed", "failed", "unknown"]},
            "evidenceRef":string_property("Repository or execution evidence reference for this attempt."),
            "evidenceDigest":digest_schema(),
            "reason":string_property("Reason for recording this attempt result."),
            "caller":task_authorization_batch_caller_schema()
        }),
        &[
            "operationId",
            "checkId",
            "attempt",
            "outcome",
            "evidenceRef",
            "evidenceDigest",
            "reason",
            "caller",
        ],
    )
}

fn task_authorization_batch_inspection_schema() -> Value {
    task_authorization_batch_request_schema(
        json!({
            "operationId":string_property("Exact uncertain operation identity."),
            "checkId":string_property("Exact Contract-declared check command."),
            "attempt":{"type":"integer", "minimum":1},
            "inspectedOutcome":{"type":"string", "enum":["passed", "failed", "not_started"]},
            "evidenceRef":string_property("Evidence showing the exact uncertain attempt's result."),
            "evidenceDigest":digest_schema(),
            "reason":string_property("Reason for resolving the uncertainty."),
            "caller":task_authorization_batch_caller_schema()
        }),
        &[
            "operationId",
            "checkId",
            "attempt",
            "inspectedOutcome",
            "evidenceRef",
            "evidenceDigest",
            "reason",
            "caller",
        ],
    )
}

fn task_authorization_batch_termination_schema() -> Value {
    task_authorization_batch_request_schema(
        json!({
            "decision":{"type":"string", "enum":["withdrawn", "completed"]},
            "caller":task_authorization_batch_caller_schema(),
            "reason":string_property("Reason for terminating this exact child grant.")
        }),
        &["decision", "caller", "reason"],
    )
}

fn enum_schema(values: &[&str]) -> Value {
    json!({"type": "string", "enum": values})
}

fn runtime_binding_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "schemaVersion": {"type": "integer", "default": 1},
            "runtimeVersion": {"type": "string", "minLength": 1},
            "runtimeDigest": digest_schema(),
            "capability": {"type": "string", "const": "observed_environment_drift_v1"}
        },
        "required": ["runtimeVersion", "runtimeDigest", "capability"],
        "additionalProperties": false
    })
}

fn collaboration_declaration_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "providedOutcomes": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "outcomeId": {"type": "string", "minLength": 1},
                        "interfaceContract": {"type": "string", "minLength": 1},
                        "behaviorContract": {"type": "string", "minLength": 1},
                        "publishedHead": {"type": "string", "minLength": 1},
                        "stage": enum_schema(&["interface_stable", "composable_head", "merged_target"]),
                        "evidenceRefs": string_array_schema()
                    },
                    "required": ["outcomeId", "interfaceContract", "behaviorContract", "publishedHead", "stage"],
                    "additionalProperties": false
                }
            },
            "consumedOutcomes": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "providerWorkItemId": {"type": "string", "minLength": 1},
                        "outcomeId": {"type": "string", "minLength": 1},
                        "minimumStage": enum_schema(&["interface_stable", "composable_head", "merged_target"]),
                        "verificationRequired": {"type": "boolean"}
                    },
                    "required": ["providerWorkItemId", "outcomeId", "minimumStage", "verificationRequired"],
                    "additionalProperties": false
                }
            },
            "resourceClaims": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "resourceId": {"type": "string", "minLength": 1},
                        "mode": enum_schema(&["exclusive", "shared"]),
                        "serial": {"type": "boolean"}
                    },
                    "required": ["resourceId", "mode", "serial"],
                    "additionalProperties": false
                }
            },
            "integrationResponsibility": {
                "type": "object",
                "properties": {
                    "responsibleWorkItemId": {"type": "string", "minLength": 1},
                    "targetBranch": {"type": "string", "minLength": 1},
                    "compositionOrder": string_array_schema(),
                    "rationale": {"type": "string", "minLength": 1}
                },
                "required": ["responsibleWorkItemId", "targetBranch", "rationale"],
                "additionalProperties": false
            },
            "compositionVerification": {
                "type": "object",
                "properties": {
                    "compatibilityConstraints": string_array_schema(),
                    "requiredScenarios": string_array_schema(),
                    "reusableNodes": string_array_schema()
                },
                "additionalProperties": false
            }
        },
        "required": ["integrationResponsibility", "compositionVerification"],
        "additionalProperties": false
    })
}

fn worktree_registration_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "schemaVersion": {"type": "integer", "default": 1},
            "repositoryId": digest_schema(),
            "workItemId": {"type": "string", "minLength": 1},
            "contractDigest": digest_schema(),
            "worktreePath": {"type": "string", "minLength": 1},
            "branch": {"type": "string", "minLength": 1},
            "head": {"type": "string", "minLength": 1},
            "generation": {"type": "integer", "minimum": 1},
            "declaration": collaboration_declaration_schema(),
            "runtime": runtime_binding_schema()
        },
        "required": ["repositoryId", "workItemId", "contractDigest", "worktreePath", "branch", "head", "generation", "declaration", "runtime"],
        "additionalProperties": false
    })
}

fn coordination_event_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "schemaVersion": {"type": "integer", "default": 1},
            "eventId": {"type": "string", "minLength": 1},
            "repositoryId": digest_schema(),
            "workItemId": {"type": "string", "minLength": 1},
            "generation": {"type": "integer", "minimum": 1},
            "kind": {"type": "string", "const": cockpit_protocol::CoordinationEvent::REPORTED_IMPACT_KIND},
            "source": {"type": "string", "minLength": 1},
            "evidenceRefs": string_array_schema(),
            "evidenceDigests": {"type": "object", "additionalProperties": digest_schema()},
            "outcomeIds": string_array_schema()
        },
        "required": ["eventId", "repositoryId", "workItemId", "generation", "kind", "source"],
        "additionalProperties": false
    })
}

fn coordination_request_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "schemaVersion": {"type": "integer", "default": 1},
            "requestId": {"type": "string", "minLength": 1},
            "repositoryId": digest_schema(),
            "targetWorkItemId": {"type": "string", "minLength": 1},
            "targetGeneration": {"type": "integer", "minimum": 1},
            "intent": {"type": "string", "const": cockpit_protocol::CoordinationRequest::SAFE_PAUSE_INTENT},
            "state": {"type": "string", "const": cockpit_protocol::CoordinationRequest::INITIAL_STATE},
            "reason": {"type": "string", "minLength": 1}
        },
        "required": ["requestId", "repositoryId", "targetWorkItemId", "targetGeneration", "intent", "state", "reason"],
        "additionalProperties": false
    })
}

fn coordination_parameter_properties() -> serde_json::Map<String, Value> {
    let mut properties = serde_json::Map::new();
    for spec in cockpit_protocol::work_item_coordination_parameter_specs() {
        let mut property = json!({
            "type": spec.wire_type,
            "description": spec.description,
        });
        if !spec.enum_values.is_empty() {
            property["enum"] = json!(spec.enum_values);
        }
        if let Some(default) = spec.default {
            property["default"] = json!(default);
        }
        if let Some(minimum) = spec.minimum {
            property["minimum"] = json!(minimum);
        }
        if let Some(minimum_length) = spec.minimum_length {
            property["minLength"] = json!(minimum_length);
        }
        properties.insert(spec.name.into(), property);
    }
    let action = properties
        .get_mut("action")
        .expect("coordination action property spec");
    action["enum"] = json!(cockpit_protocol::work_item_coordination_action_values());
    properties.insert("registration".into(), worktree_registration_schema());
    properties.insert("event".into(), coordination_event_schema());
    properties.insert("request".into(), coordination_request_schema());
    properties
}

fn coordination_action_variant_schema(
    spec: &cockpit_protocol::WorkItemCoordinationActionSpec,
) -> Value {
    let parameter_names = cockpit_protocol::work_item_coordination_parameter_specs()
        .iter()
        .map(|parameter| parameter.name)
        .collect::<Vec<_>>();
    let mut required = spec.required_parameters.to_vec();
    let excluded = parameter_names
        .into_iter()
        .filter(|name| {
            if *name == "action" {
                !spec.action_required
            } else {
                !spec.allowed_parameters.contains(name)
            }
        })
        .map(|name| json!({"required": [name]}))
        .collect::<Vec<_>>();
    let mut properties = serde_json::Map::new();
    if spec.action_required {
        required.insert(0, "action");
        properties.insert("action".into(), json!({"const": spec.action}));
    }
    let mut variant = json!({"properties": properties});
    if !required.is_empty() {
        variant["required"] = json!(required);
    }
    if !excluded.is_empty() {
        variant["not"] = json!({"anyOf": excluded});
    }
    variant
}

fn work_item_coordination_schema() -> Value {
    let mut schema = object_schema(Value::Object(coordination_parameter_properties()), &[]);
    schema["oneOf"] = Value::Array(
        cockpit_protocol::work_item_coordination_action_specs()
            .iter()
            .map(coordination_action_variant_schema)
            .collect(),
    );
    schema
}

fn contract_amendment_request_schema() -> Value {
    let change = json!({
        "type": "object",
        "properties": {
            "path": string_property("Canonical Contract-relative JSON Pointer."),
            "operation": {"type":"string", "enum":["add", "set", "clear", "remove", "replace", "reorder"]},
            "value": {},
        },
        "required": ["path", "operation"],
        "additionalProperties": false,
    });
    json!({
        "type": "object",
        "properties": {
            "schemaVersion": {"type":"integer", "const": 1},
            "changeId": string_property("Stable idempotency key for this recorded plan change."),
            "expectedContractDigest": {"type":"string", "pattern":"^sha256:[0-9a-f]{64}$"},
            "reason": string_property("Human-readable rationale explaining why the implementation plan changed."),
            "changes": {"type":"array", "minItems":1, "items":change},
            "developmentReview": {"type":"object", "description":"Explicit agent AuthorityEvidence; never a human decision. Repository must validate the native owner baseline and finite policy."},
        },
        "required": ["schemaVersion", "changeId", "expectedContractDigest", "reason", "changes"],
        "additionalProperties": false,
    })
}

fn environment_drift_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {"type":"string", "enum":["check", "record"]},
            "workItemId": string_property("Registered provider Work Item whose environment is re-observed."),
            "generation": {"type":"integer", "minimum":1},
        },
        "required": ["action", "workItemId", "generation"],
        "additionalProperties": false,
        "oneOf": [
            {"properties":{"action":{"const":"check"}}},
            {"properties":{"action":{"const":"record"}}}
        ]
    })
}

fn outcome_parameter_names() -> Vec<String> {
    let specs = cockpit_protocol::work_item_outcome_mcp_request_parameter_specs();
    specs
        .iter()
        .flat_map(|spec| std::iter::once(spec.name.clone()).chain(spec.aliases.clone()))
        .collect()
}

fn outcome_parameter_spec(canonical_name: &str) -> cockpit_protocol::OutcomeInterfaceParameterSpec {
    cockpit_protocol::work_item_outcome_parameter_spec_by_canonical("mcp", canonical_name)
        .unwrap_or_else(|| panic!("missing MCP Outcome parameter spec: {canonical_name}"))
}

fn outcome_argument<'a>(arguments: &'a Value, canonical_name: &str) -> Option<&'a Value> {
    let spec = outcome_parameter_spec(canonical_name);
    arguments
        .get(&spec.name)
        .or_else(|| spec.aliases.iter().find_map(|alias| arguments.get(alias)))
}

fn outcome_identity_names() -> Vec<String> {
    let spec = outcome_parameter_spec(cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID);
    std::iter::once(spec.name).chain(spec.aliases).collect()
}

fn validate_outcome_interface_parameter(
    spec: &cockpit_protocol::OutcomeInterfaceParameterSpec,
    value: &Value,
    tool: &str,
) -> Result<(), String> {
    let type_matches = match spec.wire_type.as_str() {
        "boolean" => value.is_boolean(),
        "string" | "enum" => value.is_string(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        _ => true,
    };
    if !type_matches {
        let article = if matches!(spec.wire_type.as_str(), "object" | "array") {
            "an"
        } else {
            "a"
        };
        return Err(format!(
            "invalid arguments for {tool}: {} must be {article} {}",
            spec.name, spec.wire_type
        ));
    }
    if !spec.enum_values.is_empty() {
        let value = value.as_str().unwrap_or_default();
        if !spec.enum_values.iter().any(|allowed| allowed == value) {
            return Err(format!(
                "invalid arguments for {tool}: {} must be one of {}",
                spec.name,
                spec.enum_values.join(", ")
            ));
        }
    }
    Ok(())
}

fn capability_parameter_properties(specs: &[cockpit_protocol::InterfaceParameterSpec]) -> Value {
    let properties = specs
        .iter()
        .map(|spec| (spec.name.to_owned(), parameter_schema(spec)))
        .collect::<serde_json::Map<_, _>>();
    Value::Object(properties)
}

fn capability_parameter_names(
    specs: &[cockpit_protocol::InterfaceParameterSpec],
) -> Vec<&'static str> {
    specs.iter().map(|spec| spec.name).collect()
}

fn capability_parameter_required(
    specs: &[cockpit_protocol::InterfaceParameterSpec],
) -> Vec<&'static str> {
    specs
        .iter()
        .filter(|spec| spec.required)
        .map(|spec| spec.name)
        .collect()
}

fn audit_query_tool_schema() -> Value {
    let description =
        cockpit_protocol::interface_description_for_surface(cockpit_protocol::AUDIT_QUERY_SURFACE)
            .expect("protocol-owned audit query surface");
    let mcp = description
        .surfaces
        .iter()
        .find(|surface| surface.name == "mcp")
        .expect("MCP audit query parameters");
    let mut properties = serde_json::Map::new();
    for parameter in &mcp.parameters {
        let schema = if parameter.name == "limit" {
            json!({"type":"integer","minimum":1,"maximum":100,"default":50,
                "description": parameter.description})
        } else {
            string_property(&parameter.description)
        };
        properties.insert(parameter.name.clone(), schema);
    }
    object_schema(Value::Object(properties), &[])
}

fn mcp_tool_schema(name: &str) -> Value {
    let id_properties = json!({
        "workItemId": string_property("Canonical Work Item identifier."),
        "id": string_property("Deprecated alias for workItemId."),
    });
    let mut schema = match name {
        "status" | "work_item_list" | "repository_observe" => object_schema(json!({}), &[]),
        OBSERVE_TOOL => object_schema(
            json!({(OBSERVE_IID): {"type": "integer", "minimum": 1, "description": OBSERVE_IID_HELP}}),
            &[OBSERVE_IID],
        ),
        "capability_show" => {
            let specs = cockpit_protocol::capability_show_interface_specs();
            object_schema(
                capability_parameter_properties(specs),
                &capability_parameter_required(specs),
            )
        }
        "work_item_get" => {
            let mut schema = object_schema(id_properties, &[]);
            schema["oneOf"] = one_of_aliases(&["workItemId", "id"]);
            schema
        }
        "work_item_start" => object_schema(
            json!({
                "workItemId": string_property("Canonical Work Item identifier."),
                "intent": string_property("Human-supplied reason for the Work Item; do not infer missing intent."),
                "goal": string_property("Human-supplied bounded outcome."),
                "scope": {
                    "type": "array",
                    "minItems": 1,
                    "items": string_property("Repository-relative path or glob."),
                },
                "outOfScope": {"type":"array", "items":string_property("Explicit excluded path or behavior.")},
                "risk": string_property("Risk classification; defaults to normal."),
                "authority": string_property("Human-supplied authority; defaults to missing and never grants authority by inference."),
                "acceptanceCriteria": {"type":"array", "items":string_property("Human-supplied acceptance criterion.")},
                "requiredEvidenceClasses": {"type":"array", "items":string_property("Evidence class required by the Contract.")},
                "verification": {"type":"array", "items":string_property("Explicit verification command. When omitted, Runtime uses the repository-observed default.")},
                "sources": {"type":"array", "items":string_property("Human- or task-provided source reference appended before preflight.")},
                "prepare": {"type":"boolean", "description":"Defaults to true for compatibility. False saves complete initial declarations without preflight or checkpoint."},
                "taskAuthorization": {"type":"object", "description":"Explicit bounded local task policy. Native owner confirmation is still required; this object alone grants no authority."},
                "developmentReview": {"type":"object", "description":"Explicit opt-in policy; only formal native owner review establishes its local delegation."},
                "scenarioCoverage": {"type":"array", "items":{"type":"object"}, "description":"Typed unverified initial scenario plans, with empty evidence."},
            }),
            &["workItemId", "intent", "goal", "scope"],
        ),
        "work_item_outcome" => {
            let properties = outcome_parameter_properties();
            let identity =
                outcome_parameter_spec(cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID);
            let mut schema = object_schema(Value::Object(properties), &[]);
            let mut identities = Vec::with_capacity(identity.aliases.len() + 1);
            identities.push(identity.name.as_str());
            identities.extend(identity.aliases.iter().map(String::as_str));
            schema["oneOf"] = one_of_aliases(&identities);
            schema
        }
        "work_item_status" => {
            let mut properties = id_properties;
            properties["authorizationRequest"] = json!({"type":"object", "description":"Typed exact per-WI intent question; not a cached admission. Incompatible with all=true."});
            properties["all"] = json!({
                "type": "boolean",
                "description": "When true, return the stable repository-wide Work Item index.",
            });
            let mut schema = object_schema(properties, &[]);
            schema["oneOf"] = json!([
                {"properties": {"all": {"const": true}}, "required": ["all"]},
                {"required": ["workItemId"]},
                {"required": ["id"]}
            ]);
            schema
        }
        "work_item_validate" => {
            let mut schema = object_schema(id_properties, &[]);
            schema["oneOf"] = one_of_aliases(&["workItemId", "id"]);
            schema
        }
        "blockers" | "safe_actions" => object_schema(
            json!({
                "contract": string_property("Repository-relative Contract path."),
            }),
            &[],
        ),
        "knowledge_query" => object_schema(
            json!({
                "topic": string_property("Optional knowledge topic filter."),
                "component": string_property("Optional component filter."),
                "state": string_property("Optional knowledge state filter."),
                "workItemId": string_property("Optional Work Item filter."),
            }),
            &[],
        ),
        "evidence_get" => {
            let mut schema = object_schema(
                json!({
                    "path": string_property("Repository-relative evidence path."),
                    "evidencePath": string_property("Deprecated alias for path."),
                    "id": string_property("Evidence identifier or Work Item evidence stem."),
                }),
                &[],
            );
            schema["oneOf"] = one_of_aliases(&["path", "evidencePath", "id"]);
            schema
        }
        "evidence_bundle_plan" => object_schema(
            json!({
                "input": string_property("Local portable execution evidence file; supplied bytes do not authenticate their author."),
                "workItemId": string_property("Optional consumer Work Item; inspection does not require execution authority."),
            }),
            &["input"],
        ),
        "delegated_evidence_list" => object_schema(
            json!({
                "workItemId": string_property("Work Item whose provider evidence is listed."),
            }),
            &["workItemId"],
        ),
        "preflight" => {
            let mut schema = object_schema(
                json!({
                    "contract": string_property("Repository-relative Contract path."),
                    "workItemId": string_property("Use the bound Contract for an accepted activation recovery awaiting review."),
                }),
                &[],
            );
            schema["oneOf"] = json!([{"required":["contract"]},{"required":["workItemId"]}]);
            schema
        }
        "work_item_controls" => {
            let mut properties = id_properties;
            properties["controls"] = json!({
                "type": "object",
                "description": "Explicit governance-control projection object.",
            });
            properties["input"] = json!({
                "type": "object",
                "description": "Deprecated alias for controls.",
            });
            let mut schema = object_schema(properties, &[]);
            schema["oneOf"] = one_of_aliases(&["workItemId", "id"]);
            schema["allOf"] = json!([
                {"oneOf": [{"required": ["controls"]}, {"required": ["input"]}]}
            ]);
            schema
        }
        "work_item_usage_import" => object_schema(
            json!({"request": cockpit_protocol::usage::usage_import_request_schema()}),
            &["request"],
        ),
        "work_item_usage_record" => object_schema(
            json!({
                "request": cockpit_protocol::usage::usage_record_request_schema(),
            }),
            &["request"],
        ),
        "work_item_material_review_plan" => object_schema(
            json!({
                "workItemId": string_property("Active Work Item whose committed material is being planned for review."),
            }),
            &["workItemId"],
        ),
        "work_item_authorization_manifest_plan" => object_schema(
            json!({
                "request": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "schemaVersion": {"type":"integer", "const": cockpit_protocol::TASK_AUTHORIZATION_BATCH_SCHEMA_VERSION},
                        "repositoryId": string_property("Repository identity shared by every explicit member."),
                        "members": {
                            "type":"array", "minItems":1,
                            "items": {
                                "type":"object", "additionalProperties":false,
                                "properties": {
                                    "workItemId": string_property("One explicitly selected active Work Item; wildcards and future members are not supported."),
                                    "actions": {"type":"array", "minItems":1, "items":{"type":"string", "enum":cockpit_protocol::TASK_AUTHORIZATION_ACTIONS}},
                                    "expiresAt": {"type":"string", "format":"date-time"},
                                    "budget": {
                                        "type":"object", "additionalProperties":false,
                                        "properties": {
                                            "startQuota": {"type":"integer", "minimum":1},
                                            "retryBudgetByCheck": {"type":"object", "additionalProperties":{"type":"integer", "minimum":0, "maximum":2}}
                                        },
                                        "required":["startQuota"]
                                    }
                                },
                                "required":["workItemId","actions","expiresAt","budget"]
                            }
                        }
                    },
                    "required":["schemaVersion","repositoryId","members"]
                }
            }),
            &["request"],
        ),
        "work_item_authorization_manifest_review" => object_schema(
            json!({
                "manifest": task_authorization_batch_manifest_schema(),
                "review": task_authorization_batch_review_schema()
            }),
            &["manifest", "review"],
        ),
        "work_item_authorization_batch_start" => object_schema(
            json!({"request": task_authorization_batch_start_schema()}),
            &["request"],
        ),
        "work_item_authorization_batch_check" => object_schema(
            json!({"request": task_authorization_batch_check_schema()}),
            &["request"],
        ),
        "work_item_authorization_batch_outcome" => object_schema(
            json!({"request": task_authorization_batch_outcome_schema()}),
            &["request"],
        ),
        "work_item_authorization_batch_inspect" => object_schema(
            json!({"request": task_authorization_batch_inspection_schema()}),
            &["request"],
        ),
        "work_item_authorization_batch_terminate" => object_schema(
            json!({"request": task_authorization_batch_termination_schema()}),
            &["request"],
        ),
        "work_item_authorization_batch_ledger" => object_schema(
            json!({
                "manifestDigest": digest_schema(),
                "workItemId": string_property("Exact member Work Item whose ledger is requested.")
            }),
            &["manifestDigest", "workItemId"],
        ),
        "work_item_material_review_record" => object_schema(
            json!({
                "workItemId": string_property("Active Work Item whose material-review decision is being recorded."),
                "decision": cockpit_protocol::material_inspection_review_decision_input_schema(),
            }),
            &["workItemId", "decision"],
        ),
        "work_item_activation_recovery_plan" => object_schema(
            json!({"workItemId": string_property("Active Work Item with an eligible legacy activation gap.")}),
            &["workItemId"],
        ),
        "work_item_activation_recovery_record" => object_schema(
            json!({"workItemId": string_property("Active Work Item for exact present-baseline recovery."),
                "decision":cockpit_protocol::activation_recovery_record_input_schema()}),
            &["workItemId", "decision"],
        ),
        "audit_query" => audit_query_tool_schema(),
        "work_item_recover" => {
            let mut properties = id_properties;
            properties["receipt"] = json!({
                "type": "object",
                "description": "Identity-bound recovery decision receipt.",
            });
            properties["input"] = json!({
                "type": "object",
                "description": "Deprecated alias for receipt.",
            });
            let mut schema = object_schema(properties, &[]);
            schema["oneOf"] = one_of_aliases(&["workItemId", "id"]);
            schema["allOf"] = json!([
                {"oneOf": [{"required": ["receipt"]}, {"required": ["input"]}]}
            ]);
            schema
        }
        "work_item_legacy_closeout_source_plan" => object_schema(
            json!({"workItemId":string_property("Selected legacy Work Item identifier."),"sourceRepo":string_property("Optional independent pinned source checkout for first registration."),"request":legacy_source_payload_schema(false)}),
            &["workItemId", "request"],
        ),
        "work_item_legacy_closeout_source_record" => object_schema(
            json!({"workItemId":string_property("Selected legacy Work Item identifier."),"plan":legacy_source_payload_schema(true)}),
            &["workItemId", "plan"],
        ),
        "work_item_closeout_recovery_plan" | "work_item_closeout_recover" => object_schema(
            json!({
                "workItemId": string_property("Canonical closed Work Item identifier whose closeout is being inspected or recovered."),
                "sourceRepo": string_property("Absolute path to the source checkout containing the archived closeout evidence."),
            }),
            &["workItemId", "sourceRepo"],
        ),
        "work_item_recover_selected_lineage" => {
            let mut properties = id_properties;
            properties["receipt"] = json!({
                "type": "object",
                "description": "Identity-bound append-only multi-hop successor lineage recovery receipt.",
            });
            properties["input"] = json!({
                "type": "object",
                "description": "Deprecated alias for receipt.",
            });
            let mut schema = object_schema(properties, &[]);
            schema["oneOf"] = one_of_aliases(&["workItemId", "id"]);
            schema["allOf"] = json!([
                {"oneOf": [{"required": ["receipt"]}, {"required": ["input"]}]}
            ]);
            schema
        }
        "verify" => object_schema(
            ::serde_json::json!({
                "workItemId": string_property("Optional Work Item to bind the verification receipt."),
                "nodeId": string_property("Exact check name from the sole typed current Work Item Contract declaration. Requires workItemId and planOnly=true; cannot be combined with command, args, or timeoutSeconds."),
                "command": string_property("Allowlisted executable; omit to detect Cargo or npm."),
                "args": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": "Command arguments as a string array.",
                },
                "timeoutSeconds": {
                    "type": "integer",
                    "minimum": 1,
                    "maximum": 900,
                    "description": "Finite command timeout in seconds. Omission defaults to 600 seconds for Cargo package tests and 300 seconds for other commands; explicit values require Contract or repository policy authorization.",
                },
                "planOnly": {
                    "type": "boolean",
                    "description": "Return identity-bound execute/reuse/stale actions without starting project verification commands.",
                },
            }),
            &[],
        ),
        "work_item_parallel" => parallel_tool_schema(),
        "work_item_coordination" => work_item_coordination_schema(),
        "work_item_composition" => object_schema(
            json!({
                "workItemId": string_property("Integration-owner Work Item identifier."),
                "generation": {"type":"integer", "minimum":1},
                "input": {"type":"object", "description":"Strict CompositionInput with candidate verifier identity."},
                "retryAttempt": string_property("Explicit retry of this exact stopped attempt, subject to the current safe retry rules."),
            }),
            &["workItemId", "generation", "input"],
        ),
        "work_item_amend" => object_schema(
            json!({
                "workItemId": string_property("Active Work Item whose implementation Contract is being amended."),
                "request": contract_amendment_request_schema(),
            }),
            &["workItemId", "request"],
        ),
        "work_item_amendments" => object_schema(
            json!({"workItemId": string_property("Work Item whose append-only amendment history is read.")}),
            &["workItemId"],
        ),
        "work_item_environment_drift" => environment_drift_schema(),
        _ => object_schema(json!({}), &[]),
    };
    if task_caller_tool(name) {
        schema["properties"]["taskCaller"] = json!({
            "type":"object", "additionalProperties":false,
            "properties": {"schemaVersion":{"const":1},"actor":{"type":"string"},
                "authoritySource":{"type":"string"}, "assurance":{"const":"self_declared"}},
            "required":["schemaVersion","actor","authoritySource","assurance"],
            "description":"Explicit request-scoped metadata; does not authenticate a human or grant authority."
        });
    }
    schema
}

fn task_caller_tool(name: &str) -> bool {
    [
        "evidence_bundle_plan",
        "preflight",
        "verify",
        "work_item_controls",
        "work_item_material_review_record",
    ]
    .contains(&name)
}

fn task_caller(
    arguments: &Value,
) -> Result<Option<cockpit_protocol::TaskAuthorizationCaller>, String> {
    arguments
        .get("taskCaller")
        .cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|error| format!("invalid taskCaller: {error}"))
}

fn parallel_tool_schema() -> Value {
    let properties = json!({
        "action": {
            "type": "string",
            "enum": ["inspect", "acquire", "release", "list"],
            "default": "inspect",
            "description": "Slot action.",
        },
        "workItemId": string_property("Canonical Work Item identifier."),
        "id": string_property("Deprecated alias for workItemId."),
        "leaseId": string_property("Lease identifier required by release."),
    });
    let item_id = json!({
        "oneOf": [{"required": ["workItemId"]}, {"required": ["id"]}]
    });
    json!({
        "type": "object",
        "properties": properties,
        "additionalProperties": false,
        "oneOf": [
            {"allOf": [item_id.clone()], "not": {"required": ["action"]}},
            {"allOf": [item_id.clone(), {"required": ["action"]}], "properties": {"action": {"const": "inspect"}}},
            {"allOf": [item_id.clone(), {"required": ["action"]}], "properties": {"action": {"const": "acquire"}}},
            {"allOf": [item_id, {"required": ["action", "leaseId"]}], "properties": {"action": {"const": "release"}}},
            {"required": ["action"], "properties": {"action": {"const": "list"}}, "not": {"anyOf": [{"required": ["workItemId"]}, {"required": ["id"]}, {"required": ["leaseId"]}]}}
        ]
    })
}

fn tool_descriptions() -> &'static [(&'static str, &'static str)] {
    &[
        ("status", "Read current repository protocol status."),
        ("work_item_get", "Read raw records for one Work Item."),
        (
            "work_item_start",
            "Start a Work Item, append supplied sources, persist preflight, and create one before-edit checkpoint only when no blocker or human-confirmation boundary is present.",
        ),
        (
            "work_item_outcome",
            "Render a localized human handoff and structured OutcomeV2.",
        ),
        (
            "work_item_status",
            "Read one Work Item or the stable repository-wide status index.",
        ),
        (
            "work_item_validate",
            "Validate one Work Item's Contract and governance controls.",
        ),
        ("work_item_list", "List active and archived Work Items."),
        (
            "blockers",
            "Read blockers derived from an optional Contract.",
        ),
        (
            "safe_actions",
            "Read safe recovery actions derived from an optional Contract.",
        ),
        (
            "knowledge_query",
            "Query repository-local derived knowledge.",
        ),
        (
            "evidence_get",
            "Read one repository-bound evidence record and its digest.",
        ),
        (
            "evidence_bundle_plan",
            "Inspect portable execution evidence without execution, writes, or network; unverified source claims remain visible.",
        ),
        (
            "delegated_evidence_list",
            "List repository-bound provider evidence receipts.",
        ),
        (
            "repository_observe",
            "Observe repository facts and profile evolution without governance writes.",
        ),
        (OBSERVE_TOOL, OBSERVE_ABOUT),
        (
            "capability_show",
            "Show Runtime- and repository-bound capability truth, or a deterministic read-only interface description.",
        ),
        (
            "preflight",
            "Evaluate and explicitly persist preflight for a repository-relative Contract; repeated identical input is idempotent and the response lists changedPaths.",
        ),
        (
            "work_item_controls",
            "Record explicitly supplied Work Item governance controls only when a fresh Runtime status admits record_governance_controls.",
        ),
        (
            "work_item_usage_record",
            cockpit_protocol::WORK_ITEM_USAGE_RECORD_REQUEST_DESCRIPTION,
        ),
        (
            "work_item_usage_import",
            cockpit_protocol::WORK_ITEM_USAGE_IMPORT_REQUEST_DESCRIPTION,
        ),
        (
            "work_item_material_review_plan",
            "Build the canonical read-only committed-source material-review request for an active Work Item.",
        ),
        (
            "work_item_authorization_manifest_plan",
            "Prepare a deterministic read-only manifest for explicit same-repository Work Items; it records no owner decision and issues no durable grants.",
        ),
        (
            "work_item_authorization_manifest_review",
            "Persist the supplied decision over one exact, freshly re-planned same-repository manifest and bind independent child grant candidates; reviewer fields are claims, not identity authentication.",
        ),
        (
            "work_item_authorization_batch_start",
            "Reserve one idempotent start against one selected member's atomic start quota.",
        ),
        (
            "work_item_authorization_batch_check",
            "Reserve one attempt for an exact Contract-declared check, enforcing per-check retry budget and unresolved-outcome blocking.",
        ),
        (
            "work_item_authorization_batch_outcome",
            "Append one evidence-bound result for an already reserved member check attempt.",
        ),
        (
            "work_item_authorization_batch_inspect",
            "Append evidence-backed inspection of one uncertain attempt before any retry is admitted.",
        ),
        (
            "work_item_authorization_batch_terminate",
            "Append withdrawal or completion for only the selected member's child grant.",
        ),
        (
            "work_item_authorization_batch_ledger",
            "Read one member's independently bound grant, quota usage, immutable events, blockers, and next action.",
        ),
        (
            "work_item_material_review_record",
            "Record a typed self-declared material-review decision only when the exact Contract opt-in and current Runtime action admission allow it.",
        ),
        (
            "audit_query",
            "Read a filtered, source-bound audit page without writing evidence.",
        ),
        (
            "work_item_activation_recovery_plan",
            "Read an exact present-baseline recovery request for an eligible legacy activation gap; preserves historical authentication as unknown and grants no business actions.",
        ),
        (
            "work_item_activation_recovery_record",
            "Record only the actual newly supplied bound human response; enables fresh Contract preflight generation and never approves that Contract.",
        ),
        (
            "work_item_recover",
            "Record an identity-bound retry, successor, or supersede decision.",
        ),
        (
            "work_item_closeout_recovery_plan",
            "Read-only plan that validates an archived closeout in another checkout of the same logical repository; writes neither checkout.",
        ),
        (
            "work_item_closeout_recover",
            "Explicitly import exact validated closeout evidence from the source checkout into the current destination checkout; this is the write operation.",
        ),
        (
            "work_item_legacy_closeout_source_plan",
            "Read-only exact plan for explicit present-day legacy-v1 source registration, constrained resume or one Retained-to-Deleted extension; preserves historical producer bytes.",
        ),
        (
            "work_item_legacy_closeout_source_record",
            "Explicitly publish an independently retained exact legacy source or extension plan under the same Work Item lifecycle lock; never rewrites historical evidence.",
        ),
        (
            "work_item_recover_selected_lineage",
            "Record append-only recovery for an already selected multi-hop successor lineage without creating a competing successor.",
        ),
        (
            "verify",
            "Plan or run an allowlisted verification command and optionally bind its receipt.",
        ),
        (
            "work_item_parallel",
            "Inspect or manage repository-local parallel Work Item slots.",
        ),
        (
            "work_item_coordination",
            "Inspect or explicitly mutate candidate cross-Work-Item coordination state; reads do not write or consume records.",
        ),
        (
            "work_item_composition",
            "Refresh collaboration admission and verify an exact composition in an isolated temporary worktree.",
        ),
        (
            "work_item_amend",
            "Apply a strict, reasoned ContractAmendmentRequest and append its immutable receipt.",
        ),
        (
            "work_item_amendments",
            "Read append-only Contract amendment history without changing repository state.",
        ),
        (
            "work_item_environment_drift",
            "Check Runtime-observed environment drift read-only, or explicitly record a durable invalidation before dependent actions.",
        ),
    ]
}

fn is_public_tool(name: &str) -> bool {
    tool_descriptions()
        .iter()
        .any(|(registered, _)| *registered == name)
}

fn mcp_tool_definitions() -> Vec<Value> {
    tool_descriptions()
        .iter()
        .map(|&(name, description)| {
            let mut tool = json!({
                "name": name,
                "description": description,
                "inputSchema": mcp_tool_schema(name),
            });
            if name == "evidence_bundle_plan" {
                tool["annotations"] = json!({
                    "readOnlyHint": true,
                    "destructiveHint": false,
                    "openWorldHint": false,
                });
            }
            tool
        })
        .collect()
}

fn validate_tool_arguments(name: &str, arguments: &Value) -> Result<(), String> {
    let object = arguments
        .as_object()
        .ok_or_else(|| format!("invalid arguments for {name}: expected a JSON object"))?;
    if name == OBSERVE_TOOL {
        return if object.len() == 1
            && arguments[OBSERVE_IID]
                .as_u64()
                .and_then(std::num::NonZeroU64::new)
                .is_some()
        {
            Ok(())
        } else {
            Err(format!(
                "invalid arguments for {name}: supply only {OBSERVE_IID} as a positive integer"
            ))
        };
    }

    let allowed = match name {
        "status" | "work_item_list" | "repository_observe" => Some(&[][..]),
        "capability_show" => None,
        "work_item_get" | "work_item_validate" => Some(&["workItemId", "id"][..]),
        "work_item_start" => Some(
            &[
                "workItemId",
                "intent",
                "goal",
                "scope",
                "outOfScope",
                "risk",
                "authority",
                "acceptanceCriteria",
                "requiredEvidenceClasses",
                "verification",
                "sources",
                "scenarioCoverage",
                "developmentReview",
                "prepare",
                "taskAuthorization",
            ][..],
        ),
        "work_item_outcome" => None,
        "work_item_status" => Some(&["workItemId", "id", "all", "authorizationRequest"][..]),
        "blockers" | "safe_actions" => Some(&["contract"][..]),
        "preflight" => Some(&["contract", "workItemId"][..]),
        "knowledge_query" => Some(&["topic", "component", "state", "workItemId"][..]),
        "evidence_get" => Some(&["path", "evidencePath", "id"][..]),
        "evidence_bundle_plan" => Some(&["input", "workItemId"][..]),
        "delegated_evidence_list" => Some(&["workItemId"][..]),
        "work_item_controls" => Some(&["workItemId", "id", "controls", "input"][..]),
        "work_item_usage_record" => Some(&["request"][..]),
        "work_item_usage_import" => Some(&["request"][..]),
        "work_item_material_review_plan" => Some(&["workItemId"][..]),
        "work_item_authorization_manifest_plan" => Some(&["request"][..]),
        "work_item_authorization_manifest_review" => Some(&["manifest", "review"][..]),
        "work_item_authorization_batch_start"
        | "work_item_authorization_batch_check"
        | "work_item_authorization_batch_outcome"
        | "work_item_authorization_batch_inspect"
        | "work_item_authorization_batch_terminate" => Some(&["request"][..]),
        "work_item_authorization_batch_ledger" => Some(&["manifestDigest", "workItemId"][..]),
        "work_item_material_review_record" => Some(&["workItemId", "decision"][..]),
        "work_item_activation_recovery_plan" => Some(&["workItemId"][..]),
        "work_item_activation_recovery_record" => Some(&["workItemId", "decision"][..]),
        "audit_query" => Some(
            &[
                "workItemId",
                "from",
                "to",
                "reportedModel",
                "actor",
                "eventType",
                "limit",
                "cursor",
                "displayTimezone",
            ][..],
        ),
        "work_item_recover" => Some(&["workItemId", "id", "receipt", "input"][..]),
        "work_item_legacy_closeout_source_plan" => {
            Some(&["workItemId", "sourceRepo", "request"][..])
        }
        "work_item_legacy_closeout_source_record" => Some(&["workItemId", "plan"][..]),
        "work_item_closeout_recovery_plan" | "work_item_closeout_recover" => {
            Some(&["workItemId", "sourceRepo"][..])
        }
        "work_item_recover_selected_lineage" => Some(&["workItemId", "id", "receipt", "input"][..]),
        "verify" => Some(
            &[
                "workItemId",
                "nodeId",
                "command",
                "args",
                "timeoutSeconds",
                "planOnly",
            ][..],
        ),
        "work_item_parallel" => Some(&["action", "workItemId", "id", "leaseId"][..]),
        "work_item_coordination" => None,
        "work_item_composition" => Some(&["workItemId", "generation", "input", "retryAttempt"][..]),
        "work_item_amend" => Some(&["workItemId", "request"][..]),
        "work_item_amendments" => Some(&["workItemId"][..]),
        "work_item_environment_drift" => Some(&["action", "workItemId", "generation"][..]),
        _ => return Err(format!("unknown tool: {name}")),
    };
    for key in object.keys() {
        let is_allowed = if name == "work_item_coordination" {
            cockpit_protocol::work_item_coordination_parameter_specs()
                .iter()
                .any(|parameter| parameter.name == key)
        } else {
            allowed
                .map(|fields| fields.contains(&key.as_str()))
                .unwrap_or_else(|| {
                    if name == "work_item_outcome" {
                        outcome_parameter_names()
                            .iter()
                            .any(|parameter| parameter == key)
                    } else {
                        capability_parameter_names(
                            cockpit_protocol::capability_show_interface_specs(),
                        )
                        .contains(&key.as_str())
                    }
                })
        };
        let is_allowed = is_allowed || (key == "taskCaller" && task_caller_tool(name));
        if !is_allowed {
            return Err(format!("invalid arguments for {name}: unknown field {key}"));
        }
    }

    if task_caller_tool(name) {
        task_caller(arguments)?;
    }
    if name == "work_item_status"
        && let Some(value) = object.get("authorizationRequest")
    {
        let _: cockpit_protocol::TaskAuthorizationRequest =
            serde_json::from_value(value.clone())
                .map_err(|error| format!("invalid authorizationRequest: {error}"))?;
        if object.get("all").and_then(Value::as_bool) == Some(true) {
            return Err(
                "authorizationRequest requires one Work Item; all=true is incompatible".into(),
            );
        }
    }
    match name {
        "work_item_get" | "work_item_outcome" | "work_item_validate" => {
            let identity_names = if name == "work_item_outcome" {
                outcome_identity_names()
            } else {
                vec!["workItemId".to_owned(), "id".to_owned()]
            };
            let identity_name_refs = identity_names
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>();
            require_exactly_one_string(object, &identity_name_refs, name)?;
            if name == "work_item_outcome" {
                let specs = cockpit_protocol::work_item_outcome_interface_specs("mcp")
                    .expect("work-item outcome MCP specs");
                for spec in specs {
                    if spec.canonical_name
                        == cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID
                    {
                        continue;
                    }
                    if let Some(value) = object.get(&spec.name) {
                        validate_outcome_interface_parameter(&spec, value, name)?;
                    }
                }
            }
        }
        "work_item_start" => {
            if object
                .get("prepare")
                .is_some_and(|value| !value.is_boolean())
            {
                return Err(
                    "invalid arguments for work_item_start: prepare must be a boolean".into(),
                );
            }
            require_string(object, "workItemId", name)?;
            require_string(object, "intent", name)?;
            require_string(object, "goal", name)?;
            parse_string_array(object, "scope", name, true, 1)?;
            for field in ["risk", "authority"] {
                optional_string(object, field, name)?;
            }
            for field in [
                "outOfScope",
                "acceptanceCriteria",
                "requiredEvidenceClasses",
                "verification",
                "sources",
            ] {
                parse_string_array(object, field, name, false, 0)?;
            }
        }
        "work_item_amend" => {
            require_string(object, "workItemId", name)?;
            let request: cockpit_protocol::ContractAmendmentRequest =
                serde_json::from_value(object.get("request").cloned().unwrap_or(Value::Null))
                    .map_err(|error| format!("invalid amendment request: {error}"))?;
            if request.schema_version != cockpit_protocol::CONTRACT_AMENDMENT_SCHEMA_VERSION
                || request.change_id.trim().is_empty()
                || request.reason.trim().is_empty()
                || request.changes.is_empty()
            {
                return Err(format!(
                    "invalid arguments for {name}: request requires the supported schema, non-empty changeId/reason, and at least one change"
                ));
            }
        }
        "work_item_amendments" => require_string(object, "workItemId", name)?,
        "work_item_legacy_closeout_source_plan" | "work_item_legacy_closeout_source_record" => {
            require_string(object, "workItemId", name)?;
            if let Some(source) = object.get("sourceRepo")
                && (!source.is_string()
                    || source
                        .as_str()
                        .is_none_or(|path| !Path::new(path).is_absolute()))
            {
                return Err("sourceRepo must be an absolute path".into());
            }
            let field = if name.ends_with("_plan") {
                "request"
            } else {
                "plan"
            };
            let payload = object
                .get(field)
                .cloned()
                .ok_or_else(|| format!("{field} is required"))?;
            if serde_json::to_vec(&payload)
                .map_err(|error| error.to_string())?
                .len()
                > 8 * 1024 * 1024
            {
                return Err("legacy_closeout_source:record_budget_exceeded".into());
            }
            if field == "request" {
                let _: cockpit_protocol::LegacyCloseoutSourceRequest =
                    serde_json::from_value(payload).map_err(|error| error.to_string())?;
            } else {
                let _: cockpit_protocol::LegacyCloseoutSourcePlan =
                    serde_json::from_value(payload).map_err(|error| error.to_string())?;
            }
        }
        "work_item_closeout_recovery_plan" | "work_item_closeout_recover" => {
            require_string(object, "workItemId", name)?;
            require_string(object, "sourceRepo", name)?;
        }
        "work_item_environment_drift" => {
            match object.get("action") {
                Some(Value::String(value)) if value == "check" || value == "record" => {}
                Some(_) => {
                    return Err(format!(
                        "invalid arguments for {name}: action must be check or record"
                    ));
                }
                None => return Err(format!("invalid arguments for {name}: action is required")),
            }
            require_string(object, "workItemId", name)?;
            require_positive_u64(object, "generation", name)?;
        }
        "work_item_status" => {
            if let Some(value) = object.get("all") {
                if !value.is_boolean() {
                    return Err(format!(
                        "invalid arguments for {name}: all must be a boolean"
                    ));
                }
                if value.as_bool() == Some(true)
                    && (object.contains_key("workItemId") || object.contains_key("id"))
                {
                    return Err(
                        "invalid arguments for work_item_status: all=true cannot include a Work Item id"
                            .into(),
                    );
                }
            }
            if object.get("all").and_then(Value::as_bool) != Some(true) {
                require_exactly_one_string(object, &["workItemId", "id"], name)?;
            }
        }
        "blockers" | "safe_actions" => optional_string(object, "contract", name)?,
        "knowledge_query" => {
            for field in ["topic", "component", "state", "workItemId"] {
                optional_string(object, field, name)?;
            }
        }
        "evidence_get" => {
            require_exactly_one_string(object, &["path", "evidencePath", "id"], name)?;
        }
        "evidence_bundle_plan" => {
            require_string(object, "input", name)?;
            optional_string(object, "workItemId", name)?;
        }
        "delegated_evidence_list" => require_string(object, "workItemId", name)?,
        "preflight" => require_exactly_one_string(object, &["contract", "workItemId"], name)?,
        "work_item_controls" => {
            require_exactly_one_string(object, &["workItemId", "id"], name)?;
            require_exactly_one_object_alias(object, &["controls", "input"], name)?;
        }
        "work_item_usage_import" => {
            let value = object.get("request").ok_or_else(|| {
                "invalid arguments for work_item_usage_import: request is required".to_owned()
            })?;
            let request: cockpit_protocol::UsageImportRequest =
                serde_json::from_value(value.clone()).map_err(|error| {
                    format!("invalid arguments for work_item_usage_import: {error}")
                })?;
            request.validate().map_err(|error| {
                format!("invalid arguments for work_item_usage_import: {error}")
            })?;
        }
        "work_item_usage_record" => {
            let value = object.get("request").ok_or_else(|| {
                "invalid arguments for work_item_usage_record: request is required".to_owned()
            })?;
            let request: cockpit_protocol::UsageRecordRequest =
                serde_json::from_value(value.clone()).map_err(|error| {
                    format!("invalid arguments for work_item_usage_record: {error}")
                })?;
            request.validate().map_err(|error| {
                format!("invalid arguments for work_item_usage_record: {error}")
            })?;
        }
        "work_item_material_review_plan" => {
            require_string(object, "workItemId", name)?;
        }
        "work_item_authorization_manifest_plan" => {
            let value = object
                .get("request")
                .ok_or_else(|| format!("invalid arguments for {name}: request is required"))?;
            let request: cockpit_protocol::TaskAuthorizationBatchRequest =
                serde_json::from_value(value.clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            request
                .validate()
                .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
        }
        "work_item_authorization_manifest_review" => {
            let manifest: cockpit_protocol::TaskAuthorizationBatchManifest =
                serde_json::from_value(object["manifest"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            manifest
                .validate()
                .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            let review: cockpit_protocol::TaskAuthorizationBatchReview =
                serde_json::from_value(object["review"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            manifest
                .derive_child_grant_candidates(&review)
                .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
        }
        "work_item_authorization_batch_start" => {
            let _: cockpit_protocol::TaskAuthorizationBatchStartRequest =
                serde_json::from_value(object["request"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
        }
        "work_item_authorization_batch_check" => {
            let _: cockpit_protocol::TaskAuthorizationBatchCheckRequest =
                serde_json::from_value(object["request"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
        }
        "work_item_authorization_batch_outcome" => {
            let _: cockpit_protocol::TaskAuthorizationBatchOutcomeRequest =
                serde_json::from_value(object["request"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
        }
        "work_item_authorization_batch_inspect" => {
            let _: cockpit_protocol::TaskAuthorizationBatchInspectionRequest =
                serde_json::from_value(object["request"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
        }
        "work_item_authorization_batch_terminate" => {
            let _: cockpit_protocol::TaskAuthorizationBatchTerminationRequest =
                serde_json::from_value(object["request"].clone())
                    .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
        }
        "work_item_authorization_batch_ledger" => {
            require_string(object, "manifestDigest", name)?;
            serde_json::from_value::<cockpit_core::Digest>(object["manifestDigest"].clone())
                .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
            require_string(object, "workItemId", name)?;
        }
        "work_item_activation_recovery_plan" => {
            require_string(object, "workItemId", name)?;
        }
        "work_item_activation_recovery_record" => {
            require_string(object, "workItemId", name)?;
            let decision = object
                .get("decision")
                .ok_or_else(|| format!("invalid arguments for {name}: decision is required"))?;
            serde_json::from_value::<cockpit_protocol::ActivationRecoveryRecordInput>(
                decision.clone(),
            )
            .map_err(|error| format!("invalid arguments for {name}: {error}"))?;
        }
        "work_item_material_review_record" => {
            require_string(object, "workItemId", name)?;
            let decision = object.get("decision").ok_or_else(|| {
                "invalid arguments for work_item_material_review_record: decision is required"
                    .to_owned()
            })?;
            serde_json::from_value::<cockpit_protocol::MaterialInspectionReviewDecisionInput>(
                decision.clone(),
            )
            .map_err(|error| {
                format!("invalid arguments for work_item_material_review_record: {error}")
            })?;
        }
        "audit_query" => {
            let _: cockpit_protocol::AuditQueryFilters =
                serde_json::from_value(Value::Object(object.clone()))
                    .map_err(|error| format!("invalid arguments for audit_query: {error}"))?;
        }
        "work_item_recover" => {
            require_exactly_one_string(object, &["workItemId", "id"], name)?;
            require_exactly_one_object_alias(object, &["receipt", "input"], name)?;
        }
        "work_item_recover_selected_lineage" => {
            require_exactly_one_string(object, &["workItemId", "id"], name)?;
            require_exactly_one_object_alias(object, &["receipt", "input"], name)?;
        }
        "verify" => {
            declared_verify_selector(object)?;
            if let Some(value) = object.get("workItemId")
                && (!value.is_string() || value.as_str().is_some_and(str::is_empty))
            {
                return Err(format!(
                    "invalid arguments for {name}: workItemId must be a non-empty string"
                ));
            }
            if let Some(value) = object.get("command")
                && (!value.is_string() || value.as_str().is_some_and(str::is_empty))
            {
                return Err(format!(
                    "invalid arguments for {name}: command must be a non-empty string"
                ));
            }
            if let Some(value) = object.get("args") {
                let Some(items) = value.as_array() else {
                    return Err(format!(
                        "invalid arguments for {name}: args must be an array of strings"
                    ));
                };
                if items.iter().any(|item| !item.is_string()) {
                    return Err(format!(
                        "invalid arguments for {name}: args must be an array of strings"
                    ));
                }
            }
            if object
                .get("planOnly")
                .is_some_and(|value| !value.is_boolean())
            {
                return Err(format!(
                    "invalid arguments for {name}: planOnly must be a boolean"
                ));
            }
            if let Some(value) = object.get("timeoutSeconds") {
                let Some(seconds) = value.as_u64() else {
                    return Err(format!(
                        "invalid arguments for {name}: timeoutSeconds must be a positive integer"
                    ));
                };
                if seconds == 0 || seconds > cockpit_protocol::MAX_VERIFICATION_TIMEOUT_SECONDS {
                    return Err(format!(
                        "invalid arguments for {name}: timeoutSeconds must be in the finite range 1..={}s",
                        cockpit_protocol::MAX_VERIFICATION_TIMEOUT_SECONDS
                    ));
                }
            }
        }
        "work_item_parallel" => {
            let action = match object.get("action") {
                None => "inspect",
                Some(Value::String(value)) => value.as_str(),
                Some(_) => {
                    return Err(
                        "invalid arguments for work_item_parallel: action must be a string".into(),
                    );
                }
            };
            if !matches!(action, "inspect" | "acquire" | "release" | "list") {
                return Err(
                    "invalid arguments for work_item_parallel: action must be inspect, acquire, release, or list"
                        .into(),
                );
            }
            match action {
                "inspect" | "acquire" => {
                    require_exactly_one_string(object, &["workItemId", "id"], name)?;
                    if object.contains_key("leaseId") {
                        return Err(
                            "invalid arguments for work_item_parallel: leaseId is only valid for release"
                                .into(),
                        );
                    }
                }
                "release" => {
                    require_exactly_one_string(object, &["workItemId", "id"], name)?;
                    require_string(object, "leaseId", name)?;
                }
                "list" => {
                    if object.keys().any(|key| key != "action") {
                        return Err(
                            "invalid arguments for work_item_parallel: list accepts only action"
                                .into(),
                        );
                    }
                }
                _ => unreachable!(),
            }
        }
        "work_item_coordination" => {
            if object.get("action").is_some_and(|value| !value.is_string()) {
                return Err(
                    "invalid arguments for work_item_coordination: action must be a string".into(),
                );
            }
            let action = object
                .get("action")
                .and_then(Value::as_str)
                .unwrap_or("inspect");
            if !cockpit_protocol::work_item_coordination_action_values().contains(&action) {
                return Err(format!(
                    "invalid arguments for work_item_coordination: unsupported action {action}"
                ));
            }
            let action_required = object.contains_key("action");
            let matches_variant = cockpit_protocol::work_item_coordination_action_specs()
                .iter()
                .filter(|spec| spec.action == action && spec.action_required == action_required)
                .any(|spec| {
                    object.keys().all(|key| {
                        key == "action" || spec.allowed_parameters.contains(&key.as_str())
                    }) && spec
                        .required_parameters
                        .iter()
                        .all(|parameter| object.contains_key(*parameter))
                });
            if !matches_variant {
                return Err(format!(
                    "invalid arguments for work_item_coordination action {action}: fields do not match its identity contract"
                ));
            }
            match action {
                "inspect" => {}
                "register" => require_object(object, "registration", name)?,
                "report-impact" => require_object(object, "event", name)?,
                "publish-outcome" => {
                    let (work_item_id, generation) = if object.contains_key("providerWorkItemId") {
                        ("providerWorkItemId", "providerGeneration")
                    } else {
                        ("workItemId", "generation")
                    };
                    require_string(object, work_item_id, name)?;
                    require_positive_u64(object, generation, name)?;
                    require_string(object, "outcomeId", name)?;
                }
                "request-pause" => require_object(object, "request", name)?,
                "pause-unknown-composition" | "track-unknown-composition" => {
                    require_string(object, "workItemId", name)?;
                    require_string(object, "attemptId", name)?;
                }
                "acknowledge" => {
                    require_string(object, "requestId", name)?;
                    require_string(object, "state", name)?;
                }
                "resume" => {
                    require_string(object, "workItemId", name)?;
                    require_positive_u64(object, "generation", name)?;
                }
                "recover" => {
                    require_string(object, "eventId", name)?;
                    require_string(object, "consumerWorkItemId", name)?;
                    require_positive_u64(object, "consumerGeneration", name)?;
                }
                _ => unreachable!(),
            }
        }
        "work_item_composition" => {
            require_string(object, "workItemId", name)?;
            require_positive_u64(object, "generation", name)?;
            require_object(object, "input", name)?;
            optional_string(object, "retryAttempt", name)?;
        }
        "capability_show" => {
            if let Some(surface) = object.get("surface") {
                let surface = surface.as_str().ok_or_else(|| {
                    "invalid arguments for capability_show: surface must be a string".to_owned()
                })?;
                let spec = cockpit_protocol::capability_show_parameter_spec("surface")
                    .expect("capability_show surface spec");
                if !spec.enum_values.contains(&surface) {
                    return Err(format!(
                        "invalid arguments for capability_show: unsupported surface {surface}"
                    ));
                }
            }
            if let Some(format) = object.get("format") {
                let format = format.as_str().ok_or_else(|| {
                    "invalid arguments for capability_show: format must be a string".to_owned()
                })?;
                if !cockpit_protocol::capability_show_format_is_valid(format) {
                    return Err(format!(
                        "invalid arguments for capability_show: format must be one of {}",
                        cockpit_protocol::CAPABILITY_SHOW_FORMAT_VALUES.join(", ")
                    ));
                }
            }
            if let Some(language) = object.get("language") {
                let language = language.as_str().ok_or_else(|| {
                    "invalid arguments for capability_show: language must be a string".to_owned()
                })?;
                if !cockpit_protocol::capability_show_language_is_valid(language) {
                    return Err(format!(
                        "invalid arguments for capability_show: language must be one of {}",
                        cockpit_protocol::CAPABILITY_SHOW_LANGUAGE_VALUES.join(", ")
                    ));
                }
            }
        }
        "status" | "work_item_list" | "repository_observe" => {}
        _ => {}
    }
    Ok(())
}

fn collaboration_runtime(
    runtime: &cockpit_protocol::RuntimeContext,
) -> cockpit_protocol::RuntimeCapabilityBinding {
    cockpit_protocol::RuntimeCapabilityBinding {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        capability: cockpit_protocol::ENVIRONMENT_DRIFT_CAPABILITY.into(),
    }
}

fn require_candidate_runtime(runtime: &cockpit_protocol::RuntimeContext) -> Result<(), String> {
    if runtime.runtime_version != env!("CARGO_PKG_VERSION") {
        return Err(format!(
            "unsupported_runtime_capability: Runtime {} owns lifecycle only; candidate {} is required for this coordination surface",
            runtime.runtime_version,
            env!("CARGO_PKG_VERSION")
        ));
    }
    Ok(())
}

fn collaboration_store(
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    write: bool,
) -> Result<cockpit_repository::CoordinationStore, String> {
    require_candidate_runtime(runtime)?;
    let git = cockpit_git::GitRepository::discover(repo).map_err(|error| error.to_string())?;
    let binding = collaboration_runtime(runtime);
    if write {
        cockpit_repository::CoordinationStore::open(&git, binding)
    } else {
        cockpit_repository::CoordinationStore::open_read_only(&git, binding)
    }
    .map_err(|error| error.to_string())
}

fn work_item_amend(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    require_candidate_runtime(runtime)?;
    let work_item_id = arguments
        .get("workItemId")
        .and_then(Value::as_str)
        .ok_or("workItemId is required")?;
    let request: cockpit_protocol::ContractAmendmentRequest =
        serde_json::from_value(arguments.get("request").cloned().unwrap_or(Value::Null))
            .map_err(|error| format!("invalid amendment request: {error}"))?;
    let receipt = cockpit_repository::apply_work_item_contract_amendment(
        repo,
        work_item_id,
        &request,
        runtime,
    )
    .map_err(|error| error.to_string())?;
    serde_json::to_value(receipt).map_err(|error| error.to_string())
}

fn work_item_amendments(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    require_candidate_runtime(runtime)?;
    let work_item_id = arguments
        .get("workItemId")
        .and_then(Value::as_str)
        .ok_or("workItemId is required")?;
    let receipts = cockpit_repository::read_work_item_contract_amendments(repo, work_item_id)
        .map_err(|error| error.to_string())?;
    serde_json::to_value(receipts).map_err(|error| error.to_string())
}

fn work_item_environment_drift(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    require_candidate_runtime(runtime)?;
    let action = arguments
        .get("action")
        .and_then(Value::as_str)
        .ok_or("action is required")?;
    let request = cockpit_protocol::EnvironmentDriftRequest {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        work_item_id: arguments
            .get("workItemId")
            .and_then(Value::as_str)
            .ok_or("workItemId is required")?
            .to_owned(),
        expected_generation: arguments
            .get("generation")
            .and_then(Value::as_u64)
            .ok_or("generation is required")?,
    };
    let store = collaboration_store(repo, runtime, action == "record")?;
    if action == "check" {
        let pending = store
            .environment_drift_pending(&request)
            .map_err(|error| error.to_string())?;
        Ok(json!({"pending": pending, "writePerformed": false}))
    } else {
        let event = store
            .record_environment_drift(&request)
            .map_err(|error| error.to_string())?;
        coordination_result(&store, event)
    }
}

fn coordination_result<T: serde::Serialize>(
    store: &cockpit_repository::CoordinationStore,
    result: T,
) -> Result<Value, String> {
    let projection =
        cockpit_repository::collaboration_projection(store).map_err(|error| error.to_string())?;
    Ok(json!({
        "result": serde_json::to_value(result).map_err(|error| error.to_string())?,
        "projection": serde_json::to_value(projection).map_err(|error| error.to_string())?,
    }))
}

fn work_item_coordination(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let object = arguments
        .as_object()
        .ok_or("work_item_coordination arguments must be an object")?;
    let action = object
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("inspect");
    if action == "inspect" {
        let store = collaboration_store(repo, runtime, false)?;
        let projection = cockpit_repository::collaboration_projection(&store)
            .map_err(|error| error.to_string())?;
        return serde_json::to_value(projection).map_err(|error| error.to_string());
    }
    let store = collaboration_store(repo, runtime, true)?;
    match action {
        "register" => {
            let registration: cockpit_protocol::WorktreeRegistration =
                serde_json::from_value(object.get("registration").cloned().unwrap_or(Value::Null))
                    .map_err(|error| format!("invalid registration: {error}"))?;
            coordination_result(
                &store,
                store
                    .register(registration)
                    .map_err(|error| error.to_string())?,
            )
        }
        "report-impact" => {
            let event: cockpit_protocol::CoordinationEvent =
                serde_json::from_value(object.get("event").cloned().unwrap_or(Value::Null))
                    .map_err(|error| format!("invalid impact event: {error}"))?;
            coordination_result(
                &store,
                cockpit_repository::report_impact(&store, event)
                    .map_err(|error| error.to_string())?,
            )
        }
        "publish-outcome" => {
            let work_item_id = object
                .get("providerWorkItemId")
                .or_else(|| object.get("workItemId"))
                .and_then(Value::as_str)
                .ok_or("providerWorkItemId is required")?;
            let generation = object
                .get("providerGeneration")
                .or_else(|| object.get("generation"))
                .and_then(Value::as_u64)
                .ok_or("providerGeneration is required")?;
            let outcome_id = object
                .get("outcomeId")
                .and_then(Value::as_str)
                .ok_or("outcomeId is required")?;
            coordination_result(
                &store,
                cockpit_repository::publish_outcome(&store, work_item_id, generation, outcome_id)
                    .map_err(|error| error.to_string())?,
            )
        }
        "request-pause" => {
            let request: cockpit_protocol::CoordinationRequest =
                serde_json::from_value(object.get("request").cloned().unwrap_or(Value::Null))
                    .map_err(|error| format!("invalid coordination request: {error}"))?;
            coordination_result(
                &store,
                cockpit_repository::request_safe_pause(&store, request)
                    .map_err(|error| error.to_string())?,
            )
        }
        "pause-unknown-composition" | "track-unknown-composition" => {
            let work_item_id = object["workItemId"]
                .as_str()
                .ok_or("workItemId is required")?;
            let attempt_id = object["attemptId"]
                .as_str()
                .ok_or("attemptId is required")?;
            coordination_result(
                &store,
                if action == "pause-unknown-composition" {
                    cockpit_repository::pause_unknown_composition(&store, work_item_id, attempt_id)
                } else {
                    cockpit_repository::track_unknown_composition(&store, work_item_id, attempt_id)
                }
                .map_err(|error| error.to_string())?,
            )
        }
        "acknowledge" => {
            let request_id = object
                .get("requestId")
                .and_then(Value::as_str)
                .ok_or("requestId is required")?;
            let state: cockpit_protocol::CoordinationRequestState =
                serde_json::from_value(Value::String(
                    object
                        .get("state")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .into(),
                ))
                .map_err(|error| format!("invalid coordination request state: {error}"))?;
            coordination_result(
                &store,
                cockpit_repository::acknowledge_pause(&store, request_id, state)
                    .map_err(|error| error.to_string())?,
            )
        }
        "resume" => {
            let work_item_id = object
                .get("workItemId")
                .and_then(Value::as_str)
                .ok_or("workItemId is required")?;
            let generation = object
                .get("generation")
                .and_then(Value::as_u64)
                .ok_or("generation is required")?;
            coordination_result(
                &store,
                cockpit_repository::resume_and_re_evaluate(&store, work_item_id, generation)
                    .map_err(|error| error.to_string())?,
            )
        }
        "recover" => {
            let event_id = object
                .get("eventId")
                .and_then(Value::as_str)
                .ok_or("eventId is required")?;
            let consumer_work_item_id = object
                .get("consumerWorkItemId")
                .and_then(Value::as_str)
                .ok_or("consumerWorkItemId is required")?;
            let consumer_generation = object
                .get("consumerGeneration")
                .and_then(Value::as_u64)
                .ok_or("consumerGeneration is required")?;
            coordination_result(
                &store,
                cockpit_repository::recover_impact(
                    &store,
                    event_id,
                    consumer_work_item_id,
                    consumer_generation,
                )
                .map_err(|error| error.to_string())?,
            )
        }
        _ => Err(format!("unsupported coordination action: {action}")),
    }
}

fn work_item_composition(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let object = arguments
        .as_object()
        .ok_or("work_item_composition arguments must be an object")?;
    let work_item_id = object
        .get("workItemId")
        .and_then(Value::as_str)
        .ok_or("workItemId is required")?;
    let generation = object
        .get("generation")
        .and_then(Value::as_u64)
        .ok_or("generation is required")?;
    let mut input: cockpit_verification::CompositionInput =
        serde_json::from_value(object.get("input").cloned().unwrap_or(Value::Null))
            .map_err(|error| format!("invalid composition input: {error}"))?;
    let candidate = collaboration_runtime(runtime);
    if !input.binding.verifier.same_identity(&candidate) {
        return Err(
            "unsupported_runtime_capability: composition verifier identity differs from current candidate"
                .into(),
        );
    }
    input.repository_root = repo.to_path_buf();
    let store = collaboration_store(repo, runtime, true)?;
    let attempt = cockpit_repository::run_admitted_composition_with_retry(
        &store,
        work_item_id,
        generation,
        input,
        object.get("retryAttempt").and_then(Value::as_str),
    )
    .map_err(|error| error.to_string())?;
    coordination_result(&store, attempt)
}

fn require_string(
    object: &serde_json::Map<String, Value>,
    field: &str,
    tool: &str,
) -> Result<(), String> {
    match object.get(field) {
        Some(Value::String(value)) if !value.is_empty() => Ok(()),
        Some(_) => Err(format!(
            "invalid arguments for {tool}: {field} must be a non-empty string"
        )),
        None => Err(format!("invalid arguments for {tool}: {field} is required")),
    }
}

fn require_object(
    object: &serde_json::Map<String, Value>,
    field: &str,
    tool: &str,
) -> Result<(), String> {
    match object.get(field) {
        Some(Value::Object(_)) => Ok(()),
        Some(_) => Err(format!(
            "invalid arguments for {tool}: {field} must be an object"
        )),
        None => Err(format!("invalid arguments for {tool}: {field} is required")),
    }
}

fn require_positive_u64(
    object: &serde_json::Map<String, Value>,
    field: &str,
    tool: &str,
) -> Result<u64, String> {
    match object.get(field).and_then(Value::as_u64) {
        Some(value) if value > 0 => Ok(value),
        Some(_) | None => Err(format!(
            "invalid arguments for {tool}: {field} must be a positive integer"
        )),
    }
}

fn optional_string(
    object: &serde_json::Map<String, Value>,
    field: &str,
    tool: &str,
) -> Result<(), String> {
    if let Some(value) = object.get(field)
        && (!value.is_string() || value.as_str().is_some_and(str::is_empty))
    {
        return Err(format!(
            "invalid arguments for {tool}: {field} must be a non-empty string"
        ));
    }
    Ok(())
}

fn parse_string_array(
    object: &serde_json::Map<String, Value>,
    field: &str,
    tool: &str,
    required: bool,
    minimum_items: usize,
) -> Result<Vec<String>, String> {
    let Some(value) = object.get(field) else {
        return if required {
            Err(format!("invalid arguments for {tool}: {field} is required"))
        } else {
            Ok(Vec::new())
        };
    };
    let Some(items) = value.as_array() else {
        return Err(format!(
            "invalid arguments for {tool}: {field} must be an array of strings"
        ));
    };
    if items.len() < minimum_items
        || items
            .iter()
            .any(|item| item.as_str().is_none_or(|value| value.trim().is_empty()))
    {
        return Err(format!(
            "invalid arguments for {tool}: {field} must contain at least {minimum_items} non-empty strings"
        ));
    }
    Ok(items
        .iter()
        .map(|item| item.as_str().expect("validated string").to_owned())
        .collect())
}

fn require_exactly_one_string(
    object: &serde_json::Map<String, Value>,
    fields: &[&str],
    tool: &str,
) -> Result<(), String> {
    let present = fields
        .iter()
        .filter(|field| object.contains_key(**field))
        .copied()
        .collect::<Vec<_>>();
    if present.len() != 1 {
        return Err(format!(
            "invalid arguments for {tool}: exactly one of {} is required",
            fields.join(", ")
        ));
    }
    require_string(object, present[0], tool)
}

fn require_exactly_one_object_alias(
    object: &serde_json::Map<String, Value>,
    fields: &[&str],
    tool: &str,
) -> Result<(), String> {
    let present = fields
        .iter()
        .filter(|field| object.contains_key(**field))
        .copied()
        .collect::<Vec<_>>();
    if present.len() != 1 {
        return Err(format!(
            "invalid arguments for {tool}: exactly one of {} is required",
            fields.join(", ")
        ));
    }
    if !object[present[0]].is_object() {
        return Err(format!(
            "invalid arguments for {tool}: {} must be a JSON object",
            present[0]
        ));
    }
    Ok(())
}

pub fn handle_request(request: &Value, runtime: &cockpit_protocol::RuntimeContext) -> Value {
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    match request.get("method").and_then(Value::as_str) {
        Some("initialize") => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {
                "protocolVersion": "2025-06-18",
                "capabilities": {"tools": {"listChanged": false}},
                "serverInfo": {
                    "name": "ai-cockpit",
                    "version": &runtime.runtime_version,
                    "runtimeDigest": &runtime.runtime_digest,
                },
                "instructions": "When composing CLI calls, consult `ai-cockpit help --format json`. For MCP tools, use their declared schemas."
            }
        }),
        Some("tools/list") => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": {"tools": mcp_tool_definitions()}
        }),
        Some("tools/call") => {
            let name = request
                .pointer("/params/name")
                .and_then(Value::as_str)
                .unwrap_or("");
            if is_public_tool(name) {
                error_response(
                    id,
                    -32001,
                    &format!("tool {name} requires an explicit repository binding"),
                )
            } else {
                error_response(id, -32602, "unknown tool")
            }
        }
        Some("notifications/initialized") => Value::Null,
        Some(_) | None => error_response(id, -32601, "method not found"),
    }
}

pub fn handle_request_for_repo(
    request: &Value,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Value {
    handle_request_for_repo_with_gitlab(request, repo, runtime, None)
}

pub fn handle_request_for_repo_with_gitlab(
    request: &Value,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    gitlab_host: Option<&GitlabObservationHost<'_>>,
) -> Value {
    if request.get("method").and_then(Value::as_str) != Some("tools/call") {
        return handle_request(request, runtime);
    }
    let id = request.get("id").cloned().unwrap_or(Value::Null);
    let name = request
        .pointer("/params/name")
        .and_then(Value::as_str)
        .unwrap_or("");
    let arguments = request
        .pointer("/params/arguments")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !is_public_tool(name) {
        return error_response(id, -32602, "unknown tool");
    }
    if let Err(error) = validate_tool_arguments(name, &arguments) {
        return tool_error_response(id, &error);
    }
    let mut activation_recovery_prompt = None;
    let result: Result<Value, String> = match name {
        "status" => cockpit_repository::status(repo)
            .map_err(|error| error.to_string())
            .and_then(|value| serde_json::to_value(value).map_err(|error| error.to_string())),
        "repository_observe" => repository_observe(repo),
        OBSERVE_TOOL => require_compatible(repo, runtime).map(|_| {
            let iid = arguments[OBSERVE_IID]
                .as_u64()
                .and_then(std::num::NonZeroU64::new)
                .expect("validated merge request IID");
            observe_host_merge(repo, iid, gitlab_host)
        }),
        "capability_show" => {
            if arguments.get("surface").is_some() {
                let surface = arguments["surface"]
                    .as_str()
                    .expect("validated capability surface");
                let description = cockpit_protocol::interface_description_for_surface(surface)
                    .expect("validated capability surface");
                match arguments
                    .get("format")
                    .and_then(Value::as_str)
                    .unwrap_or(cockpit_protocol::CAPABILITY_SHOW_DEFAULT_FORMAT)
                {
                    cockpit_protocol::CAPABILITY_SHOW_FORMAT_JSON => {
                        serde_json::to_value(description).map_err(|error| error.to_string())
                    }
                    cockpit_protocol::CAPABILITY_SHOW_FORMAT_MARKDOWN => Ok(json!({
                        "surface": surface,
                        "format": cockpit_protocol::CAPABILITY_SHOW_FORMAT_MARKDOWN,
                        "language": arguments
                            .get("language")
                            .and_then(Value::as_str)
                            .unwrap_or(cockpit_protocol::CAPABILITY_SHOW_DEFAULT_LANGUAGE),
                        "body": cockpit_protocol::render_interface_description_markdown(
                            &description,
                            arguments
                                .get("language")
                                .and_then(Value::as_str)
                                .unwrap_or(cockpit_protocol::CAPABILITY_SHOW_DEFAULT_LANGUAGE),
                        ),
                    })),
                    _ => unreachable!("capability_show format is validated before dispatch"),
                }
            } else {
                require_compatible(repo, runtime).and_then(|_| {
                    cockpit_repository::capability_truth_registry_with_runtime(repo, runtime)
                        .map_err(|error| error.to_string())
                        .and_then(|registry| {
                            serde_json::to_value(registry).map_err(|error| error.to_string())
                        })
                })
            }
        }
        "knowledge_query" => require_compatible(repo, runtime).and_then(|_| {
            let projection_path = repo.join(".ai/knowledge/index.json");
            let before = fs::read(&projection_path).ok();
            cockpit_repository::generate_knowledge(repo)
                .map_err(|error| error.to_string())
                .map(|index| {
                    let after = fs::read(&projection_path).ok();
                    let materialization = if before.is_none() {
                        "created"
                    } else if before != after {
                        "rebuilt"
                    } else {
                        "reused"
                    };
                    let filter = cockpit_knowledge::Query {
                        topic: arguments
                            .get("topic")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        component: arguments
                            .get("component")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        state: arguments
                            .get("state")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                        work_item_id: arguments
                            .get("workItemId")
                            .and_then(Value::as_str)
                            .map(str::to_owned),
                    };
                    let results = cockpit_knowledge::query(&index, &filter);
                    json!({
                        "schemaVersion": 1,
                        "projection": {
                            "path": ".ai/knowledge/index.json",
                            "materialization": materialization,
                            "writeBoundary": "repository-local-derived",
                            "authority": "none",
                            "sourceDigest": index.source_digest
                        },
                        "matchCount": results.len(),
                        "results": results
                    })
                })
        }),
        "blockers" => require_compatible(repo, runtime)
            .and_then(|_| decision_items(repo, &arguments, "blockers", runtime)),
        "safe_actions" => require_compatible(repo, runtime)
            .and_then(|_| decision_items(repo, &arguments, "safe_actions", runtime)),
        "work_item_list" => work_item_list(repo),
        "work_item_get" => work_item_get(repo, &arguments),
        "work_item_start" => require_compatible(repo, runtime)
            .and_then(|_| work_item_start(repo, &arguments, runtime)),
        "work_item_outcome" => require_compatible(repo, runtime)
            .and_then(|_| work_item_outcome(repo, &arguments, runtime)),
        "work_item_status" => require_compatible(repo, runtime)
            .and_then(|_| work_item_status(repo, &arguments, runtime)),
        "work_item_validate" => require_compatible(repo, runtime)
            .and_then(|_| work_item_validate(repo, &arguments, runtime)),
        "evidence_get" => evidence_get(repo, &arguments),
        "evidence_bundle_plan" => require_compatible(repo, runtime)
            .and_then(|_| ci_admission::plan(repo, &arguments, runtime)),
        "delegated_evidence_list" => require_compatible(repo, runtime).and_then(|_| {
            let work_item_id = arguments
                .get("workItemId")
                .and_then(Value::as_str)
                .ok_or("workItemId argument is required")?;
            cockpit_repository::list_delegated_evidence(repo, work_item_id)
                .map_err(|error| error.to_string())
                .and_then(|receipts| {
                    serde_json::to_value(receipts).map_err(|error| error.to_string())
                })
        }),
        "preflight" => require_compatible(repo, runtime)
            .and_then(|_| preflight_for_repo(repo, &arguments, runtime)),
        "work_item_controls" => require_compatible(repo, runtime)
            .and_then(|_| work_item_controls(repo, &arguments, runtime)),
        "work_item_usage_import" => require_compatible(repo, runtime).and_then(|_| {
            let request: cockpit_protocol::UsageImportRequest =
                serde_json::from_value(arguments["request"].clone())
                    .map_err(|error| format!("invalid usage import request: {error}"))?;
            cockpit_repository::import_work_item_usage(repo, &request, runtime)
                .map_err(|error| error.to_string())
                .and_then(|receipt| {
                    serde_json::to_value(receipt).map_err(|error| error.to_string())
                })
        }),
        "work_item_usage_record" => require_compatible(repo, runtime).and_then(|_| {
            let request: cockpit_protocol::UsageRecordRequest =
                serde_json::from_value(arguments["request"].clone())
                    .map_err(|error| format!("invalid usage request: {error}"))?;
            cockpit_repository::record_work_item_usage(repo, &request, runtime)
                .map_err(|error| error.to_string())
                .and_then(|receipt| {
                    serde_json::to_value(receipt).map_err(|error| error.to_string())
                })
        }),
        "work_item_material_review_plan" => require_compatible(repo, runtime).and_then(|_| {
            let work_item_id = arguments["workItemId"]
                .as_str()
                .expect("validated material review Work Item ID");
            cockpit_repository::plan_work_item_material_review(repo, work_item_id)
                .map_err(|error| error.to_string())
                .and_then(|request| {
                    serde_json::to_value(request).map_err(|error| error.to_string())
                })
        }),
        "work_item_authorization_manifest_plan" => {
            require_compatible(repo, runtime).and_then(|_| {
                let request: cockpit_protocol::TaskAuthorizationBatchRequest =
                    serde_json::from_value(arguments["request"].clone())
                        .map_err(|error| error.to_string())?;
                request.validate().map_err(|error| error.to_string())?;
                cockpit_repository::prepare_task_authorization_batch_manifest(
                    repo, &request, runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|manifest| {
                    serde_json::to_value(manifest).map_err(|error| error.to_string())
                })
            })
        }
        "work_item_authorization_manifest_review" => {
            require_compatible(repo, runtime).and_then(|_| {
                let manifest: cockpit_protocol::TaskAuthorizationBatchManifest =
                    serde_json::from_value(arguments["manifest"].clone())
                        .map_err(|error| error.to_string())?;
                let review: cockpit_protocol::TaskAuthorizationBatchReview =
                    serde_json::from_value(arguments["review"].clone())
                        .map_err(|error| error.to_string())?;
                cockpit_repository::record_task_authorization_batch_review(
                    repo, &manifest, &review, runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|receipt| {
                    serde_json::to_value(receipt).map_err(|error| error.to_string())
                })
            })
        }
        "work_item_authorization_batch_start" => require_compatible(repo, runtime).and_then(|_| {
            let request: cockpit_protocol::TaskAuthorizationBatchStartRequest =
                serde_json::from_value(arguments["request"].clone())
                    .map_err(|error| error.to_string())?;
            cockpit_repository::reserve_task_authorization_batch_start(repo, &request, runtime)
                .map_err(|error| error.to_string())
                .and_then(|event| serde_json::to_value(event).map_err(|error| error.to_string()))
        }),
        "work_item_authorization_batch_check" => require_compatible(repo, runtime).and_then(|_| {
            let request: cockpit_protocol::TaskAuthorizationBatchCheckRequest =
                serde_json::from_value(arguments["request"].clone())
                    .map_err(|error| error.to_string())?;
            cockpit_repository::reserve_task_authorization_batch_check_attempt(
                repo, &request, runtime,
            )
            .map_err(|error| error.to_string())
            .and_then(|event| serde_json::to_value(event).map_err(|error| error.to_string()))
        }),
        "work_item_authorization_batch_outcome" => {
            require_compatible(repo, runtime).and_then(|_| {
                let request: cockpit_protocol::TaskAuthorizationBatchOutcomeRequest =
                    serde_json::from_value(arguments["request"].clone())
                        .map_err(|error| error.to_string())?;
                cockpit_repository::record_task_authorization_batch_check_outcome(
                    repo, &request, runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|event| serde_json::to_value(event).map_err(|error| error.to_string()))
            })
        }
        "work_item_authorization_batch_inspect" => {
            require_compatible(repo, runtime).and_then(|_| {
                let request: cockpit_protocol::TaskAuthorizationBatchInspectionRequest =
                    serde_json::from_value(arguments["request"].clone())
                        .map_err(|error| error.to_string())?;
                cockpit_repository::inspect_task_authorization_batch_check_outcome(
                    repo, &request, runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|event| serde_json::to_value(event).map_err(|error| error.to_string()))
            })
        }
        "work_item_authorization_batch_terminate" => {
            require_compatible(repo, runtime).and_then(|_| {
                let request: cockpit_protocol::TaskAuthorizationBatchTerminationRequest =
                    serde_json::from_value(arguments["request"].clone())
                        .map_err(|error| error.to_string())?;
                cockpit_repository::terminate_task_authorization_batch_member(
                    repo, &request, runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|event| serde_json::to_value(event).map_err(|error| error.to_string()))
            })
        }
        "work_item_authorization_batch_ledger" => {
            require_compatible(repo, runtime).and_then(|_| {
                let manifest_digest: cockpit_core::Digest =
                    serde_json::from_value(arguments["manifestDigest"].clone())
                        .map_err(|error| error.to_string())?;
                let work_item_id = arguments["workItemId"]
                    .as_str()
                    .expect("validated authorization batch member ID");
                cockpit_repository::inspect_task_authorization_batch_member(
                    repo,
                    &manifest_digest,
                    work_item_id,
                    runtime,
                )
                .map_err(|error| error.to_string())
                .and_then(|ledger| serde_json::to_value(ledger).map_err(|error| error.to_string()))
            })
        }
        "work_item_material_review_record" => require_compatible(repo, runtime).and_then(|_| {
            let work_item_id = arguments["workItemId"]
                .as_str()
                .expect("validated material review Work Item ID");
            let decision: cockpit_protocol::MaterialInspectionReviewDecisionInput =
                serde_json::from_value(arguments["decision"].clone())
                    .map_err(|error| format!("invalid material review decision: {error}"))?;
            let caller = task_caller(&arguments)?;
            cockpit_repository::record_work_item_material_review_with_caller(
                repo,
                work_item_id,
                &decision,
                runtime,
                caller.as_ref(),
            )
            .map_err(|error| error.to_string())
            .and_then(|receipt| serde_json::to_value(receipt).map_err(|error| error.to_string()))
        }),
        "work_item_activation_recovery_plan" => require_compatible(repo, runtime).and_then(|_| {
            let id = arguments["workItemId"]
                .as_str()
                .expect("validated recovery Work Item ID");
            cockpit_repository::plan_activation_recovery(repo, id, runtime)
                .map_err(|error| error.to_string())
                .and_then(|request| {
                    activation_recovery_prompt =
                        Some(cockpit_repository::render_activation_recovery_prompt(
                            &request,
                            requested_language(&arguments),
                        ));
                    serde_json::to_value(request).map_err(|error| error.to_string())
                })
        }),
        "work_item_activation_recovery_record" => {
            require_compatible(repo, runtime).and_then(|_| {
                let id = arguments["workItemId"]
                    .as_str()
                    .expect("validated recovery Work Item ID");
                let input = serde_json::from_value(arguments["decision"].clone())
                    .map_err(|error| error.to_string())?;
                cockpit_repository::record_activation_recovery_from_input(repo, id, input, runtime)
                    .map_err(|error| error.to_string())
                    .and_then(|record| {
                        serde_json::to_value(record).map_err(|error| error.to_string())
                    })
            })
        }
        "audit_query" => require_compatible(repo, runtime).and_then(|_| {
            let filters: cockpit_protocol::AuditQueryFilters =
                serde_json::from_value(arguments).map_err(|error| error.to_string())?;
            cockpit_repository::query_audit_events(repo, runtime, &filters)
                .map_err(|error| error.to_string())
                .and_then(|page| serde_json::to_value(page).map_err(|error| error.to_string()))
        }),
        "work_item_recover" => require_compatible(repo, runtime)
            .and_then(|_| work_item_recover(repo, &arguments, runtime)),
        "work_item_legacy_closeout_source_plan" | "work_item_legacy_closeout_source_record" => {
            require_compatible(repo, runtime).and_then(|_| {
                let id = arguments["workItemId"]
                    .as_str()
                    .ok_or("workItemId is required")?;
                validate_id(id)?;
                if name.ends_with("_plan") {
                    let request = serde_json::from_value(arguments["request"].clone())
                        .map_err(|error| error.to_string())?;
                    let source = arguments
                        .get("sourceRepo")
                        .and_then(Value::as_str)
                        .map(Path::new);
                    cockpit_repository::plan_legacy_closeout_source(
                        repo, source, id, &request, runtime,
                    )
                    .map_err(|error| error.to_string())
                    .and_then(|plan| serde_json::to_value(plan).map_err(|error| error.to_string()))
                } else {
                    let plan = serde_json::from_value(arguments["plan"].clone())
                        .map_err(|error| error.to_string())?;
                    cockpit_repository::record_legacy_closeout_source(repo, id, &plan, runtime)
                        .map_err(|error| error.to_string())
                }
            })
        }
        "work_item_closeout_recovery_plan" => require_compatible(repo, runtime)
            .and_then(|_| work_item_closeout_recovery_plan(repo, &arguments, runtime)),
        "work_item_closeout_recover" => require_compatible(repo, runtime)
            .and_then(|_| work_item_closeout_recover(repo, &arguments, runtime)),
        "work_item_recover_selected_lineage" => require_compatible(repo, runtime)
            .and_then(|_| work_item_recover_selected_lineage(repo, &arguments, runtime)),
        "verify" => verify_for_repo(repo, &arguments, runtime),
        "work_item_parallel" => {
            require_compatible(repo, runtime).and_then(|_| work_item_parallel(repo, &arguments))
        }
        "work_item_coordination" => work_item_coordination(repo, &arguments, runtime),
        "work_item_composition" => work_item_composition(repo, &arguments, runtime),
        "work_item_amend" => require_compatible(repo, runtime)
            .and_then(|_| work_item_amend(repo, &arguments, runtime)),
        "work_item_amendments" => require_compatible(repo, runtime)
            .and_then(|_| work_item_amendments(repo, &arguments, runtime)),
        "work_item_environment_drift" => work_item_environment_drift(repo, &arguments, runtime),
        _ => unreachable!("tool names and dispatch must stay in sync"),
    };
    match result {
        Ok(value) => {
            let text = if name == "work_item_outcome" {
                value
                    .get("humanHandoff")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned()
            } else {
                serde_json::to_string(&value).unwrap_or_default()
            };
            let mut content = vec![json!({"type":"text","text":text})];
            if let Some(prompt) = activation_recovery_prompt {
                content.push(json!({"type":"text","text":prompt}));
            }
            json!({"jsonrpc":"2.0","id":id,"result":{"content":content,"structuredContent":value,"isError":false}})
        }
        Err(error) => {
            json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":error.to_string()}],"isError":true}})
        }
    }
}

fn work_item_parallel(repo: &Path, arguments: &Value) -> Result<Value, String> {
    let action = arguments
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or("inspect");
    match action {
        "inspect" => {
            let id = arguments
                .get("workItemId")
                .or_else(|| arguments.get("id"))
                .and_then(Value::as_str)
                .ok_or("workItemId argument is required for inspect")?;
            validate_id(id)?;
            let compatibility = cockpit_repository::work_item_compatibility(repo, id)
                .map_err(|error| error.to_string())?;
            let leases =
                cockpit_repository::list_parallel_slots(repo).map_err(|error| error.to_string())?;
            Ok(json!({
                "workItemId": id,
                "compatibility": compatibility,
                "leases": leases,
            }))
        }
        "acquire" => {
            let id = arguments
                .get("workItemId")
                .or_else(|| arguments.get("id"))
                .and_then(Value::as_str)
                .ok_or("workItemId argument is required for acquire")?;
            validate_id(id)?;
            let lease = cockpit_repository::acquire_parallel_slot(repo, id)
                .map_err(|error| error.to_string())?;
            serde_json::to_value(lease).map_err(|error| error.to_string())
        }
        "release" => {
            let id = arguments
                .get("workItemId")
                .or_else(|| arguments.get("id"))
                .and_then(Value::as_str)
                .ok_or("workItemId argument is required for release")?;
            let lease_id = arguments
                .get("leaseId")
                .and_then(Value::as_str)
                .ok_or("leaseId argument is required for release")?;
            validate_id(id)?;
            let lease = cockpit_repository::release_parallel_slot(repo, id, lease_id)
                .map_err(|error| error.to_string())?;
            serde_json::to_value(lease).map_err(|error| error.to_string())
        }
        "list" => {
            let leases =
                cockpit_repository::list_parallel_slots(repo).map_err(|error| error.to_string())?;
            Ok(json!({"leases": leases}))
        }
        _ => Err("action must be inspect, acquire, release, or list".into()),
    }
}

fn preflight_for_repo(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let caller = task_caller(arguments)?;
    let result = if let Some(id) = arguments.get("workItemId").and_then(Value::as_str) {
        cockpit_repository::preflight_activation_recovery_with_caller(
            repo,
            id,
            runtime,
            caller.as_ref(),
        )
    } else {
        let contract = arguments
            .get("contract")
            .and_then(Value::as_str)
            .ok_or("contract or workItemId is required")?;
        let contract_path = repository_path(repo, contract)?;
        cockpit_repository::preflight_work_item_with_caller(
            repo,
            &contract_path,
            runtime,
            caller.as_ref(),
        )
    }
    .map_err(|error| error.to_string())?;
    serde_json::to_value(result).map_err(|error| error.to_string())
}

fn work_item_controls(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let work_item_id = arguments
        .get("workItemId")
        .or_else(|| arguments.get("id"))
        .and_then(Value::as_str)
        .ok_or("workItemId argument is required")?;
    validate_id(work_item_id)?;
    let controls = arguments
        .get("controls")
        .or_else(|| arguments.get("input"))
        .ok_or("controls argument is required")?;
    let caller = task_caller(arguments)?;
    cockpit_repository::record_work_item_governance_controls_with_caller(
        repo,
        work_item_id,
        controls,
        runtime,
        caller.as_ref(),
    )
    .map_err(|error| error.to_string())
}

fn work_item_start(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let object = arguments
        .as_object()
        .ok_or("work_item_start arguments must be an object")?;
    let work_item_id = arguments
        .get("workItemId")
        .and_then(Value::as_str)
        .ok_or("workItemId argument is required")?;
    validate_id(work_item_id)?;
    let scope = parse_string_array(object, "scope", "work_item_start", true, 1)?;
    let out_of_scope = parse_string_array(object, "outOfScope", "work_item_start", false, 0)?;
    let acceptance_criteria =
        parse_string_array(object, "acceptanceCriteria", "work_item_start", false, 0)?;
    let required_evidence_classes = parse_string_array(
        object,
        "requiredEvidenceClasses",
        "work_item_start",
        false,
        0,
    )?;
    let sources = parse_string_array(object, "sources", "work_item_start", false, 0)?;
    let verification_commands =
        parse_string_array(object, "verification", "work_item_start", false, 0)?;
    let options = cockpit_repository::WorkItemStartOptions {
        task_authorization: object
            .get("taskAuthorization")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| format!("invalid taskAuthorization: {error}"))?,
        out_of_scope,
        risk: arguments
            .get("risk")
            .and_then(Value::as_str)
            .unwrap_or("normal")
            .to_owned(),
        authority: arguments
            .get("authority")
            .and_then(Value::as_str)
            .unwrap_or("missing")
            .to_owned(),
        acceptance_criteria,
        required_evidence_classes,
        verification_commands,
        development_review: object
            .get("developmentReview")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| format!("invalid developmentReview: {error}"))?,
        scenario_coverage: object
            .get("scenarioCoverage")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|error| format!("invalid initial scenarioCoverage: {error}"))?
            .unwrap_or_default(),
    };
    let intent = arguments
        .get("intent")
        .and_then(Value::as_str)
        .ok_or("intent argument is required")?;
    let goal = arguments
        .get("goal")
        .and_then(Value::as_str)
        .ok_or("goal argument is required")?;
    let prepare = object
        .get("prepare")
        .map(|value| value.as_bool().ok_or("prepare must be a boolean"))
        .transpose()?
        .unwrap_or(true);
    cockpit_repository::start_work_item_with_preparation(
        repo,
        &cockpit_repository::WorkItemStartDeclaration {
            work_item_id,
            intent,
            goal,
            scope: &scope,
            options: &options,
            sources: &sources,
            prepare,
        },
        runtime,
    )
    .map_err(|error| error.to_string())
}

fn work_item_recover(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let work_item_id = arguments
        .get("workItemId")
        .or_else(|| arguments.get("id"))
        .and_then(Value::as_str)
        .ok_or("workItemId argument is required")?;
    validate_id(work_item_id)?;
    let receipt = arguments
        .get("receipt")
        .or_else(|| arguments.get("input"))
        .ok_or("receipt argument is required")?;
    cockpit_repository::record_recovery_decision(repo, work_item_id, receipt, runtime)
        .map_err(|error| error.to_string())
}

fn closeout_source_repo(
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<PathBuf, String> {
    let source = arguments
        .get("sourceRepo")
        .and_then(Value::as_str)
        .ok_or("sourceRepo argument is required")?;
    let source = PathBuf::from(source);
    if !source.is_absolute() {
        return Err("sourceRepo must be an absolute path".into());
    }
    require_compatible(&source, runtime)?;
    Ok(source)
}

fn work_item_closeout_recovery_plan(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let work_item_id = arguments
        .get("workItemId")
        .and_then(Value::as_str)
        .ok_or("workItemId argument is required")?;
    validate_id(work_item_id)?;
    let source = closeout_source_repo(arguments, runtime)?;
    cockpit_repository::plan_cross_checkout_closeout_recovery(repo, &source, work_item_id, runtime)
        .map_err(|error| error.to_string())
}

fn work_item_closeout_recover(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let work_item_id = arguments
        .get("workItemId")
        .and_then(Value::as_str)
        .ok_or("workItemId argument is required")?;
    validate_id(work_item_id)?;
    let source = closeout_source_repo(arguments, runtime)?;
    cockpit_repository::recover_cross_checkout_closeout(repo, &source, work_item_id, runtime)
        .map_err(|error| error.to_string())
}

fn work_item_recover_selected_lineage(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let work_item_id = arguments
        .get("workItemId")
        .or_else(|| arguments.get("id"))
        .and_then(Value::as_str)
        .ok_or("workItemId argument is required")?;
    validate_id(work_item_id)?;
    let receipt = arguments
        .get("receipt")
        .or_else(|| arguments.get("input"))
        .ok_or("receipt argument is required")?;
    cockpit_repository::record_selected_successor_lineage_recovery(
        repo,
        work_item_id,
        receipt,
        runtime,
    )
    .map_err(|error| error.to_string())
}

fn declared_verify_selector(
    arguments: &serde_json::Map<String, Value>,
) -> Result<Option<(&str, &str)>, String> {
    let Some(value) = arguments.get("nodeId") else {
        return Ok(None);
    };
    let node_id = value
        .as_str()
        .filter(|value| !value.trim().is_empty())
        .ok_or("nodeId argument must be a non-empty string")?;
    let work_item_id = arguments
        .get("workItemId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or("nodeId requires workItemId")?;
    if arguments.get("planOnly").and_then(Value::as_bool) != Some(true) {
        return Err("nodeId requires planOnly=true".into());
    }
    if ["command", "args", "timeoutSeconds"]
        .iter()
        .any(|field| arguments.get(*field).is_some())
    {
        return Err("nodeId cannot be combined with command, args, or timeoutSeconds".into());
    }
    Ok(Some((work_item_id, node_id)))
}

fn verify_for_repo(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    require_compatible(repo, runtime)?;
    let root = fs::canonicalize(repo).map_err(|error| error.to_string())?;
    if let Some(object) = arguments.as_object()
        && let Some((work_item_id, node_id)) = declared_verify_selector(object)?
    {
        validate_id(work_item_id)?;
        let caller = task_caller(arguments)?;
        return cockpit_repository::try_plan_current_declared_local_node(
            &root,
            work_item_id,
            node_id,
            runtime,
            caller.as_ref(),
        )
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "nodeId requires exactly one typed local Contract verification check without workspace expansion".into());
    }
    let work_item_id = arguments.get("workItemId").and_then(Value::as_str);
    if let Some(work_item_id) = work_item_id {
        validate_id(work_item_id)?;
    }
    let plan_only = arguments
        .get("planOnly")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let timeout_seconds = arguments
        .get("timeoutSeconds")
        .map(|value| {
            value
                .as_u64()
                .ok_or("timeoutSeconds argument must be a positive integer".to_owned())
        })
        .transpose()?;
    let initial_snapshot = if work_item_id.is_some() || plan_only {
        Some(
            cockpit_repository::verification_input_snapshot(&root, work_item_id)
                .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };
    let explicit_program = match arguments.get("command") {
        Some(Value::String(program)) => Some(program.as_str()),
        Some(_) => return Err("command argument must be a string".into()),
        None => None,
    };
    let caller = task_caller(arguments)?;
    let explicit = explicit_program.is_some();
    let supplied_args = match arguments.get("args") {
        Some(Value::Array(items)) if items.iter().all(Value::is_string) => items
            .iter()
            .map(|item| item.as_str().expect("validated string").to_owned())
            .collect(),
        Some(Value::Array(_)) => return Err("every args element must be a string".into()),
        Some(_) => return Err("args argument must be an array".into()),
        None => Vec::new(),
    };
    let allowed = [
        "cargo", "npm", "go", "pytest", "python", "python3", "node", "true",
    ];
    if explicit_program.is_some_and(|program| !allowed.contains(&program)) {
        return Err(format!(
            "verification command is not allowlisted: {}",
            explicit_program.expect("explicit program exists")
        ));
    }
    let (program, args) = if let Some(program) = explicit_program {
        (program.to_owned(), supplied_args)
    } else {
        let command = cockpit_repository::detect_default_verification_commands(&root)
            .into_iter()
            .next()
            .ok_or_else(|| "no verified project command detected; provide command".to_owned())?;
        (command.program, command.args)
    };
    let command = cockpit_repository::ResolvedDeclaredVerificationCommand {
        node_id: None,
        program,
        args,
    };
    let policy = if explicit {
        cockpit_repository::RepositoryVerificationPolicy::NeverReuse
    } else {
        cockpit_repository::RepositoryVerificationPolicy::ProfileAuthorized
    };
    let runtime_digest = runtime.runtime_digest.to_string();
    let mut request = cockpit_repository::schedule_local_verification_request(
        command,
        0,
        cockpit_repository::LocalVerificationRequestSchedule {
            stage: None,
            runtime_digest: &runtime_digest,
            base_commit: None,
            workers: 2,
            work_item_id,
            timeout_seconds,
            policy: &policy,
        },
    );
    if let (Some(work_item_id), Some(snapshot)) = (work_item_id, initial_snapshot.as_ref())
        && let Err(rejection) = cockpit_repository::check_declared_verification_preconditions(
            cockpit_repository::DeclaredVerificationPreflightInput {
                root: &root,
                work_item_id,
                runtime,
                snapshot,
                caller: caller.as_ref(),
            },
            std::slice::from_ref(&request),
        )
    {
        let diagnostic = rejection.error.to_string();
        let persistence = rejection.attempt;
        let persistence_note = match persistence {
            Ok(attempt) => format!(
                "; verification attempt persisted at {}",
                attempt["path"].as_str().unwrap_or("unknown path")
            ),
            Err(persistence_error) => {
                format!("; verification attempt persistence failed: {persistence_error}")
            }
        };
        return Err(format!(
            "verification preconditions rejected: {diagnostic}{persistence_note}"
        ));
    }
    if let (Some(work_item_id), Some(snapshot)) = (work_item_id, initial_snapshot.as_ref()) {
        let route = cockpit_repository::resolve_verification_route_for_execution(
            cockpit_repository::VerificationRouteResolutionInput {
                root: &root,
                work_item_id,
                stage: cockpit_protocol::VerificationStage::Task,
                runner: "local",
                snapshot,
                archived_recovery: false,
            },
        )
        .map_err(|error| error.to_string())?;
        request.base_commit = route.base_revision;
    }
    if plan_only {
        let snapshot = initial_snapshot
            .as_ref()
            .expect("plan-only verification captures a repository snapshot");
        let now_epoch_seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
            .unwrap_or(0);
        let planned = match cockpit_repository::plan_repository_verification_action(
            &root,
            &request,
            snapshot,
            now_epoch_seconds,
        ) {
            Ok(planned) => planned,
            Err(error) => {
                let diagnostic = error.to_string();
                let attempt = if let Some(work_item_id) = work_item_id {
                    cockpit_repository::persist_verification_attempt(
                        &root,
                        work_item_id,
                        std::slice::from_ref(&request),
                        snapshot,
                        runtime,
                        "precondition_rejected",
                        Some(("verification_plan", &diagnostic)),
                        None,
                    )
                } else {
                    Ok(json!({"state":"not_applicable"}))
                };
                let persistence = match attempt {
                    Ok(attempt) => attempt,
                    Err(error) => {
                        json!({"state":"persistence_failed", "diagnostic":error.to_string()})
                    }
                };
                return Err(format!(
                    "verification planning rejected: {diagnostic}; attempt: {}",
                    serde_json::to_string(&persistence).unwrap_or_default()
                ));
            }
        };
        let reused = planned["action"] == "reuse";
        let timeout_seconds = planned["timeoutSeconds"].clone();
        return Ok(::serde_json::json!({
            "state": "planned",
            "workItemId": work_item_id,
            "repositoryId": cockpit_repository::repository_id(&root).to_string(),
            "repositorySnapshotDigest": cockpit_repository::snapshot_digest(snapshot)
                .map_err(|error| error.to_string())?.to_string(),
            "runtimeVersion": runtime.runtime_version,
            "runtimeDigest": runtime.runtime_digest.to_string(),
            "nodesPlanned": 1,
            "nodesToExecute": usize::from(!reused),
            "nodesReused": usize::from(reused),
            "processesSpawned": 0,
            "timeoutSeconds": timeout_seconds,
            "requests": [{
                "nodeId": request.node_id,
                "program": request.program,
                "args": request.args,
                "dependencies": [],
                "timeoutSeconds": timeout_seconds,
            }],
            "plannedNodes": [planned],
        }));
    }
    #[cfg(target_os = "macos")]
    let execution_mode = {
        let executable = std::env::current_exe()
            .map_err(|error| format!("resolve governing Runtime executable: {error}"))?;
        let digest = cockpit_core::Digest::sha256_bytes(
            &fs::read(&executable)
                .map_err(|error| format!("read governing Runtime executable: {error}"))?,
        );
        if runtime.runtime_version != env!("CARGO_PKG_VERSION") || runtime.runtime_digest != digest
        {
            return Err("unsupported_runtime_capability: MCP verification requires the exact governing Runtime executable on macOS".into());
        }
        cockpit_repository::VerificationCommandExecutionMode::TaskAuthorizedSupervised(
            cockpit_verification::VerificationSupervisorLaunch::new(
                executable,
                vec!["__verification-supervisor".into()],
            ),
        )
    };
    #[cfg(not(target_os = "macos"))]
    let execution_mode = cockpit_repository::VerificationCommandExecutionMode::TaskAuthorized;
    let run = cockpit_repository::execute_verification_command(
        cockpit_repository::VerificationCommandExecutionInput {
            root: &root,
            request: &request,
            runtime,
            caller: caller.as_ref(),
            mode: execution_mode,
            process_observer: |_node_id: &str, _pid: u32, _started: bool| Ok(()),
        },
    )
    .into_result()
    .map_err(|error| error.to_string())?;
    let mut output = serde_json::to_value(&run.receipt).map_err(|error| error.to_string())?;
    output["runtimeVersion"] = Value::String(runtime.runtime_version.clone());
    output["runtimeDigest"] = Value::String(runtime.runtime_digest.to_string());
    if let Some(work_item_id) = work_item_id {
        output["workItemId"] = Value::String(work_item_id.into());
        output["repositoryId"] =
            Value::String(cockpit_repository::repository_id(&root).to_string());
    }
    output["diagnosticSummary"] = json!(cockpit_verification::summarize_diagnostics(
        &run.receipt.execution_records
    ));
    let verification_receipt = {
        let mut receipt = output.clone();
        if let Some(object) = receipt.as_object_mut() {
            object.remove("diagnosticSummary");
        }
        receipt
    };
    let recording_snapshot = initial_snapshot.as_ref().map_or_else(
        || run.final_snapshot.clone(),
        |input| cockpit_repository::verification_recording_snapshot(input, &run.final_snapshot),
    );
    let record_completion = |work_item_id: &str| {
        if output["passed"] == Value::Bool(true)
            && cockpit_repository::verification_admission::has_live_scope(&root, work_item_id)?
        {
            let attempt = cockpit_repository::persist_verification_attempt(
                &root,
                work_item_id,
                std::slice::from_ref(&request),
                initial_snapshot
                    .as_ref()
                    .expect("repository-bound verification snapshot"),
                runtime,
                "execution_completed",
                None,
                Some(&verification_receipt),
            )?;
            return cockpit_repository::record_verification_with_attempt(
                &root,
                work_item_id,
                &verification_receipt,
                runtime,
                &recording_snapshot,
                caller.as_ref(),
                &attempt,
            );
        }
        cockpit_repository::record_verification_with_caller(
            &root,
            work_item_id,
            &verification_receipt,
            runtime,
            &recording_snapshot,
            caller.as_ref(),
        )
    };
    if let Some(work_item_id) = work_item_id
        && let Err(error) = record_completion(work_item_id)
    {
        let execution_succeeded = output["passed"] == Value::Bool(true);
        let diagnostic = error.to_string();
        let persistence = cockpit_repository::persist_verification_attempt(
            &root,
            work_item_id,
            std::slice::from_ref(&request),
            initial_snapshot
                .as_ref()
                .expect("repository-bound verification snapshot"),
            runtime,
            if execution_succeeded {
                "formal_receipt_rejected"
            } else {
                "execution_failed"
            },
            Some((
                if execution_succeeded {
                    "formal_receipt"
                } else {
                    "verification_execution"
                },
                &diagnostic,
            )),
            Some(&verification_receipt),
        );
        let persistence_note = match persistence {
            Ok(attempt) => format!(
                "; verification attempt persisted at {}",
                attempt["path"].as_str().unwrap_or("unknown path")
            ),
            Err(persistence_error) => {
                format!("; verification attempt persistence failed: {persistence_error}")
            }
        };
        let summary = serde_json::to_string(&output["diagnosticSummary"])
            .map_err(|serialization_error| serialization_error.to_string())?;
        return Err(format!(
            "record verification evidence: {diagnostic}{persistence_note}; diagnostic summary: {summary}"
        ));
    }
    Ok(output)
}

fn require_compatible(
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<(), String> {
    if !["cockpit.toml", "project.json", "agent-interface.json"]
        .iter()
        .all(|name| repo.join(".ai").join(name).is_file())
    {
        return Ok(());
    }
    let report = cockpit_repository::compatibility_report(repo, runtime)
        .map_err(|error| error.to_string())?;
    if report.state != "COMPATIBLE" {
        return Err(format!(
            "repository compatibility is {}; run ai-cockpit migrate plan --repo <repository> and apply the reviewed migration before continuing",
            report.state
        ));
    }
    Ok(())
}

fn repository_observe(repo: &Path) -> Result<Value, String> {
    let git = cockpit_git::GitRepository::discover(repo).map_err(|error| error.to_string())?;
    let snapshot = git.snapshot().map_err(|error| error.to_string())?;
    let observation = cockpit_repository::observe(&snapshot.root, &snapshot)
        .map_err(|error| error.to_string())?;
    let (evolution, profile_update_proposal) = if let Ok(profile_bytes) =
        fs::read(snapshot.root.join(".ai/project.json"))
    {
        let profile: cockpit_repository::AttachedProfile =
            serde_json::from_slice(&profile_bytes).map_err(|error| error.to_string())?;
        let profile = cockpit_protocol::ProjectProfile {
            profile_version: profile.profile_version,
            repository_id: profile.repository_id,
            tests: profile.tests,
            build_systems: profile.build_systems,
        };
        let evolution = cockpit_repository::classify_evolution(&profile, &observation, &snapshot);
        let proposal = cockpit_repository::profile_update_proposal(&profile, &evolution);
        (evolution, proposal)
    } else {
        (Vec::new(), None)
    };
    serde_json::to_value(json!({
        "snapshot": snapshot,
        "observation": observation,
        "evolution": evolution,
        "profileUpdateProposal": profile_update_proposal,
    }))
    .map_err(|error| error.to_string())
}

fn decision_items(
    repo: &Path,
    arguments: &Value,
    field: &str,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let Some(contract) = arguments.get("contract").and_then(Value::as_str) else {
        return Ok(json!({"items": []}));
    };
    let decision = preflight_for_repo(repo, &json!({"contract": contract}), runtime)?;
    Ok(json!({"items": decision.get(field).cloned().unwrap_or_else(|| json!([]))}))
}

fn work_item_list(repo: &Path) -> Result<Value, String> {
    let root = fs::canonicalize(repo).map_err(|error| error.to_string())?;
    let mut items = Vec::new();
    for (directory, state) in [
        (".ai/work-items/active", "active"),
        (".ai/work-items/archive", "archived"),
    ] {
        let path = root.join(directory);
        let Ok(entries) = fs::read_dir(&path) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(id) = name.strip_suffix(".contract.json") else {
                continue;
            };
            items.push(json!({"workItemId": id, "state": state}));
        }
    }
    items.sort_by(|left, right| {
        left["workItemId"]
            .as_str()
            .cmp(&right["workItemId"].as_str())
    });
    Ok(json!({"items": items}))
}

fn work_item_get(repo: &Path, arguments: &Value) -> Result<Value, String> {
    let id = arguments
        .get("workItemId")
        .or_else(|| arguments.get("id"))
        .and_then(Value::as_str)
        .ok_or("workItemId argument is required")?;
    validate_id(id)?;
    let root = fs::canonicalize(repo).map_err(|error| error.to_string())?;
    let mut result = serde_json::Map::new();
    for (directory, state) in [
        (".ai/work-items/active", "active"),
        (".ai/work-items/archive", "archived"),
    ] {
        for name in ["contract", "summary", "outcome", "archive"] {
            let path = root.join(directory).join(format!("{id}.{name}.json"));
            if path.is_file() {
                let value: Value =
                    serde_json::from_slice(&fs::read(&path).map_err(|error| error.to_string())?)
                        .map_err(|error| error.to_string())?;
                result.insert(name.into(), value);
                result.insert("state".into(), Value::String(state.into()));
            }
        }
    }
    if result.is_empty() {
        return Err("work item not found".into());
    }
    Ok(Value::Object(result))
}

fn work_item_outcome(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let id = outcome_argument(
        arguments,
        cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID,
    )
    .and_then(Value::as_str)
    .ok_or("workItemId argument is required")?;
    validate_id(id)?;
    let language = requested_language(arguments);
    let delivery_requested = outcome_argument(
        arguments,
        cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_DELIVERY,
    )
    .and_then(Value::as_bool)
    .unwrap_or_else(|| {
        outcome_parameter_spec(cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_DELIVERY)
            .default
            .as_deref()
            .is_some_and(|default| default == "true")
    });
    let display_timezone = outcome_argument(
        arguments,
        cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_DISPLAY_TIMEZONE,
    )
    .and_then(Value::as_str);
    if delivery_requested && display_timezone.is_some() {
        return Err("displayTimezone is unavailable for immutable archive delivery".into());
    }
    let view = outcome_argument(
        arguments,
        cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_VIEW,
    )
    .and_then(Value::as_str)
    .map(str::to_owned)
    .or_else(|| {
        outcome_parameter_spec(cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_VIEW)
            .default
            .clone()
    })
    .map(|view| {
        if view == cockpit_protocol::WorkItemOutcomeView::Full.as_str() {
            cockpit_repository::OutcomeRenderView::Full
        } else {
            cockpit_repository::OutcomeRenderView::Summary
        }
    })
    .unwrap_or(cockpit_repository::OutcomeRenderView::Summary);
    if delivery_requested {
        let delivery =
            cockpit_repository::prepare_archive_outcome_delivery(repo, id, runtime, language)
                .map_err(|error| error.to_string())?;
        let supplied_progress = outcome_argument(
            arguments,
            cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_DELIVERY_PROGRESS,
        )
        .map(|value| {
            serde_json::from_value::<cockpit_agent::OutcomeDeliveryProgress>(value.clone())
                .map_err(|error| format!("invalid deliveryProgress: {error}"))
        })
        .transpose()?;
        let result = cockpit_agent::deliver_prepared_outcome(
            cockpit_agent::OutcomeDeliveryApplicationRequest {
                repository: repo,
                work_item_id: id,
                delivery,
                supplied_progress,
            },
        )
        .map_err(|error| error.to_string())?;
        let mut outcome = serde_json::to_value(
            result
                .delivery
                .outcome
                .clone()
                .ok_or("archive Outcome delivery did not contain assembled Outcome facts")?,
        )
        .map_err(|error| error.to_string())?;
        let collaboration = cockpit_repository::collaboration_outcome_projection(repo, id, runtime);
        outcome["collaboration"] =
            serde_json::to_value(&collaboration).map_err(|error| error.to_string())?;
        return Ok(json!({
            "workItemId": id,
            "outcome": outcome,
            "collaboration": collaboration,
            "humanHandoff": result.handoff,
            "assistantMessageEvents": cockpit_agent::assistant_message_events(&result.delivery),
            "outcomeDelivery": result.delivery,
            "deliveryReport": result.delivery_report_json().map_err(|error| error.to_string())?,
            "hostDeliveryMode": result.host_delivery_mode,
            "language": language,
            "contractLanguageBoundary": "Acceptance criteria remain in their original Contract language and are not machine-translated.",
            "hostDisplayConfirmation": result.host_display_confirmation,
            "returnedSegmentEvents": result.returned_segment_events
        }));
    }
    let cockpit_repository::WorkItemOutcomeSnapshot {
        input,
        collaboration,
        human_handoff: human,
    } = cockpit_repository::read_work_item_outcome(
        repo,
        id,
        runtime,
        language,
        view,
        display_timezone,
    )
    .map_err(|error| error.to_string())?;
    let handoff = format!(
        "{}\n{}",
        human,
        cockpit_repository::render_collaboration_outcome(&collaboration, language)
    );
    let mut outcome = serde_json::to_value(&input.outcome).map_err(|error| error.to_string())?;
    outcome["collaboration"] =
        serde_json::to_value(&collaboration).map_err(|error| error.to_string())?;
    Ok(json!({
        "workItemId": id,
        "outcome": outcome,
        "collaboration": collaboration,
        "humanHandoff": handoff,
        "language": language,
        "contractLanguageBoundary": "Acceptance criteria remain in their original Contract language and are not machine-translated."
    }))
}

fn work_item_status(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    if arguments
        .get("all")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let index = cockpit_repository::work_item_status_index_with_runtime(repo, runtime)
            .map_err(|error| error.to_string())?;
        return serde_json::to_value(index).map_err(|error| error.to_string());
    }
    let id = arguments
        .get("workItemId")
        .or_else(|| arguments.get("id"))
        .and_then(Value::as_str)
        .ok_or("workItemId argument is required")?;
    validate_id(id)?;
    let snapshot = cockpit_repository::work_item_status_snapshot_with_runtime(repo, id, runtime)
        .map_err(|error| error.to_string())?;
    let mut status = serde_json::to_value(snapshot).map_err(|error| error.to_string())?;
    if let Some(plan) =
        cockpit_repository::superseded_review::visible_superseded_review_plan(repo, id)
            .map_err(|error| error.to_string())?
    {
        status["supersededReviewCloseout"] =
            serde_json::to_value(plan).map_err(|error| error.to_string())?;
    }
    if let Some(value) = arguments.get("authorizationRequest") {
        let request: cockpit_protocol::TaskAuthorizationRequest =
            serde_json::from_value(value.clone())
                .map_err(|error| format!("invalid authorizationRequest: {error}"))?;
        let assessment = cockpit_repository::assess_task_authorization(repo, id, &request, runtime)
            .map_err(|error| error.to_string())?;
        return Ok(json!({"status":status, "authorizationAssessment":assessment}));
    }
    Ok(status)
}

fn work_item_validate(
    repo: &Path,
    arguments: &Value,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<Value, String> {
    let id = arguments
        .get("workItemId")
        .or_else(|| arguments.get("id"))
        .and_then(Value::as_str)
        .ok_or("workItemId argument is required")?;
    validate_id(id)?;
    let report =
        cockpit_repository::validate_work_item_governance_controls_with_runtime(repo, id, runtime)
            .map_err(|error| error.to_string())?;
    serde_json::to_value(report).map_err(|error| error.to_string())
}

fn requested_language(arguments: &Value) -> &'static str {
    let requested = outcome_argument(
        arguments,
        cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_LANGUAGE,
    )
    .and_then(Value::as_str)
    .map(str::to_ascii_lowercase)
    .or_else(|| {
        std::env::var("AI_COCKPIT_LANGUAGE")
            .ok()
            .map(|value| value.to_ascii_lowercase())
    })
    .or_else(|| {
        std::env::var("LC_ALL")
            .ok()
            .map(|value| value.to_ascii_lowercase())
    })
    .or_else(|| {
        std::env::var("LANGUAGE")
            .ok()
            .map(|value| value.to_ascii_lowercase())
    })
    .or_else(|| {
        std::env::var("LANG")
            .ok()
            .map(|value| value.to_ascii_lowercase())
    })
    .unwrap_or_default();
    cockpit_protocol::normalize_work_item_outcome_language(&requested)
}

fn evidence_get(repo: &Path, arguments: &Value) -> Result<Value, String> {
    let requested = arguments
        .get("path")
        .or_else(|| arguments.get("evidencePath"))
        .and_then(Value::as_str)
        .or_else(|| arguments.get("id").and_then(Value::as_str))
        .ok_or("path or id argument is required")?;
    let path = if requested.contains('/') || requested.ends_with(".json") {
        repository_path(repo, requested)?
    } else {
        repository_path(repo, &format!(".ai/evidence/{requested}.json"))?
    };
    let bytes = fs::read(&path).map_err(|error| error.to_string())?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let digest = format!("sha256:{}", hex::encode(hasher.finalize()));
    let content = serde_json::from_slice(&bytes)
        .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()));
    Ok(
        json!({"path": path.strip_prefix(fs::canonicalize(repo).map_err(|error| error.to_string())?).unwrap_or(&path), "digest": digest, "content": content}),
    )
}

fn repository_path(repo: &Path, requested: &str) -> Result<PathBuf, String> {
    let root = fs::canonicalize(repo).map_err(|error| error.to_string())?;
    let candidate = if Path::new(requested).is_absolute() {
        PathBuf::from(requested)
    } else {
        root.join(requested)
    };
    let canonical = fs::canonicalize(&candidate).map_err(|error| error.to_string())?;
    if !canonical.starts_with(&root) {
        return Err("path escapes repository root".into());
    }
    Ok(canonical)
}

fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err("invalid work item id".into());
    }
    Ok(())
}

fn error_response(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn tool_error_response(id: Value, message: &str) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": {
            "content": [{"type": "text", "text": message}],
            "isError": true
        }
    })
}

fn read_rpc_line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    const MAXIMUM: u64 = 16 * 1024 * 1024;
    let mut bytes = Vec::new();
    let count = std::io::Read::take(reader, MAXIMUM + 1).read_until(b'\n', &mut bytes)?;
    if count == 0 {
        return Ok(None);
    }
    if bytes.len() as u64 > MAXIMUM {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "legacy_closeout_source:rpc_line_budget_exceeded",
        ));
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}
fn legacy_wire_error(request: &Value, line: &str) -> Option<Value> {
    if request["method"] == "tools/call"
        && matches!(
            request["params"]["name"].as_str(),
            Some(
                "work_item_legacy_closeout_source_plan" | "work_item_legacy_closeout_source_record"
            )
        )
    {
        cockpit_repository::validate_legacy_closeout_source_wire(line.as_bytes())
            .err()
            .map(|message| tool_error_response(request["id"].clone(), &message))
    } else {
        None
    }
}

pub fn serve<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    runtime: &cockpit_protocol::RuntimeContext,
) -> io::Result<()> {
    while let Some(line) = read_rpc_line(&mut reader)? {
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = serde_json::from_str(&line)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let response =
            legacy_wire_error(&request, &line).unwrap_or_else(|| handle_request(&request, runtime));
        if !response.is_null() {
            writeln!(writer, "{}", response)?;
            writer.flush()?;
        }
    }
    Ok(())
}

pub fn serve_with_repo<R: BufRead, W: Write>(
    reader: R,
    writer: W,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
) -> io::Result<()> {
    serve_with_repo_and_gitlab(reader, writer, repo, runtime, None)
}

pub fn serve_with_repo_and_gitlab<R: BufRead, W: Write>(
    mut reader: R,
    mut writer: W,
    repo: &Path,
    runtime: &cockpit_protocol::RuntimeContext,
    gitlab_host: Option<&GitlabObservationHost<'_>>,
) -> io::Result<()> {
    while let Some(line) = read_rpc_line(&mut reader)? {
        if line.trim().is_empty() {
            continue;
        }
        let request: Value = serde_json::from_str(&line)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let response = legacy_wire_error(&request, &line).unwrap_or_else(|| {
            handle_request_for_repo_with_gitlab(&request, repo, runtime, gitlab_host)
        });
        if !response.is_null() {
            writeln!(writer, "{}", response)?;
            writer.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        capability_parameter_names, capability_parameter_properties, capability_parameter_required,
        outcome_argument, outcome_identity_names, outcome_parameter_spec,
    };
    use cockpit_protocol::InterfaceParameterSpec;

    #[test]
    fn capability_projection_helpers_include_every_protocol_parameter() {
        let extra = InterfaceParameterSpec {
            canonical_name: "future",
            name: "future",
            wire_type: "enum",
            required: true,
            default: Some("next"),
            enum_values: &["next"],
            aliases: &[],
            description: "Future protocol-owned capability parameter.",
        };
        let mut specs = cockpit_protocol::capability_show_interface_specs().to_vec();
        specs.push(extra);

        let properties = capability_parameter_properties(&specs);
        assert!(properties.get("future").is_some());
        assert!(capability_parameter_names(&specs).contains(&"future"));
        assert!(capability_parameter_required(&specs).contains(&"future"));
    }

    #[test]
    fn outcome_runtime_bindings_follow_protocol_canonical_specs() {
        let identity =
            outcome_parameter_spec(cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID);
        assert_eq!(identity.name, "workItemId");
        assert_eq!(outcome_identity_names(), vec!["workItemId", "id"]);

        let arguments = serde_json::json!({"id": "WI-BOUND", "language": "zh"});
        assert_eq!(
            outcome_argument(
                &arguments,
                cockpit_protocol::WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID,
            )
            .and_then(serde_json::Value::as_str),
            Some("WI-BOUND")
        );
    }
}
