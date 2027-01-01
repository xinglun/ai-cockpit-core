use super::{
    CONTROLS_PAYLOAD_KEYS, EVIDENCE_ADDRESS_KEYS, OBSERVE_IID, PREFLIGHT_SELECTOR_KEYS,
    RECOVERY_PAYLOAD_KEYS, ToolName, VERIFY_NODE_EXCLUSIVE, VERIFY_NODE_NON_WHITESPACE_PATTERN,
    VERIFY_NODE_REQUIRED, VERIFY_NODE_SELECTOR, VERIFY_RECORD_EXCLUSIVE, WI_ID_KEYS,
    delegated_reopen, outcome_parameter_spec, task_caller_tool,
};
use cockpit_agent::gitlab_observation::OBSERVE_IID_HELP;
use serde_json::{Value, json};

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

pub(super) fn string_property(description: &str) -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "description": description,
    })
}

pub(super) fn object_schema(properties: Value, required: &[&str]) -> Value {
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

fn parameter_schema(
    spec: &cockpit_interface::interface_description::InterfaceParameterSpec,
) -> Value {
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

fn outcome_parameter_schema(
    spec: &cockpit_interface::interface_description::OutcomeInterfaceParameterSpec,
) -> Value {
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
    let specs =
        cockpit_interface::interface_description::work_item_outcome_mcp_request_parameter_specs();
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

pub(super) fn digest_schema() -> Value {
    json!({"type": "string", "pattern": "^sha256:[0-9a-f]{64}$"})
}

fn status_authorization_request_schema() -> Value {
    use cockpit_protocol::AssuranceLevel;

    let version = json!({"type": "integer", "minimum": 0, "maximum": u32::MAX});
    let caller = object_schema(
        json!({
            "schemaVersion": version,
            "actor": {"type": "string"},
            "authoritySource": {"type": "string"},
            "assurance": {"type": "string", "enum": [
                AssuranceLevel::SelfDeclared,
                AssuranceLevel::RepositoryVerified,
                AssuranceLevel::ProviderVerified,
                AssuranceLevel::EnterpriseVerified
            ]},
        }),
        &["schemaVersion", "actor", "authoritySource", "assurance"],
    );
    let target = object_schema(
        json!({
            "provider": {"type": "string"},
            "repository": {"type": "string"},
            "baseBranch": {"type": "string"},
        }),
        &["provider", "repository", "baseBranch"],
    );
    let mut request = object_schema(
        json!({
            "schemaVersion": version,
            "caller": caller,
            "action": {"type": "string"},
            "paths": string_array_schema(),
            "publicTarget": {"anyOf": [target, {"type": "null"}]},
        }),
        &["schemaVersion", "caller", "action"],
    );
    request["description"] = json!(
        "Typed exact per-WI intent question; not a cached admission. Incompatible with all=true."
    );
    request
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
            "budget": cockpit_protocol::TaskAuthorizationBatchBudget::schema()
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
    for spec in cockpit_interface::interface_description::work_item_coordination_parameter_specs() {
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
    action["enum"] =
        json!(cockpit_interface::interface_description::work_item_coordination_action_values());
    properties.insert("registration".into(), worktree_registration_schema());
    properties.insert("event".into(), coordination_event_schema());
    properties.insert("request".into(), coordination_request_schema());
    properties
}

fn coordination_action_variant_schema(
    spec: &cockpit_interface::interface_description::WorkItemCoordinationActionSpec,
) -> Value {
    let parameter_names =
        cockpit_interface::interface_description::work_item_coordination_parameter_specs()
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
        cockpit_interface::interface_description::work_item_coordination_action_specs()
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

pub(super) fn capability_parameter_properties(
    specs: &[cockpit_interface::interface_description::InterfaceParameterSpec],
) -> Value {
    let properties = specs
        .iter()
        .map(|spec| (spec.name.to_owned(), parameter_schema(spec)))
        .collect::<serde_json::Map<_, _>>();
    Value::Object(properties)
}

pub(super) fn capability_parameter_required(
    specs: &[cockpit_interface::interface_description::InterfaceParameterSpec],
) -> Vec<&'static str> {
    specs
        .iter()
        .filter(|spec| spec.required)
        .map(|spec| spec.name)
        .collect()
}

fn audit_query_tool_schema() -> Value {
    let description = cockpit_interface::interface_description::interface_description_for_surface(
        cockpit_interface::interface_description::AUDIT_QUERY_SURFACE,
    )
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

pub(super) fn mcp_tool_schema(tool: ToolName) -> Value {
    let id_properties = json!({
        "workItemId": string_property("Canonical Work Item identifier."),
        "id": string_property("Deprecated alias for workItemId."),
    });
    let mut schema = match tool {
        ToolName::Status | ToolName::WorkItemList | ToolName::RepositoryObserve => {
            object_schema(json!({}), &[])
        }
        ToolName::ProjectRuleSubmit => object_schema(
            json!({"workItemId": string_property("Current ordinary Work Item that owns the staged rule."), "apply": {"type":"boolean","const":true,"description":"Explicitly apply this Git state-changing operation."}}),
            &["workItemId", "apply"],
        ),
        ToolName::WorkItemPublishBranch => object_schema(
            json!({"workItemId": string_property("Checkpointed Work Item whose committed branch is published."), "apply": {"type":"boolean","const":true,"description":"Explicitly apply this remote Git state-changing operation."}}),
            &["workItemId", "apply"],
        ),
        ToolName::GitlabMergeObserve => object_schema(
            json!({(OBSERVE_IID): {"type": "integer", "minimum": 1, "description": OBSERVE_IID_HELP}}),
            &[OBSERVE_IID],
        ),
        ToolName::CapabilityShow => {
            let specs = cockpit_interface::interface_description::capability_show_interface_specs();
            let mut schema = object_schema(
                capability_parameter_properties(specs),
                &capability_parameter_required(specs),
            );
            schema["not"] = json!({"required":["document"], "minProperties":2});
            schema
        }
        ToolName::WorkItemGet => {
            let mut schema = object_schema(id_properties, &[]);
            schema["oneOf"] = one_of_aliases(WI_ID_KEYS);
            schema
        }
        ToolName::WorkItemHostedHandoffRegister => object_schema(
            json!({"workItemId": string_property("Finished Work Item in this original checkout.")}),
            &["workItemId"],
        ),
        ToolName::WorkItemStart => cockpit_interface::mcp_input::work_item_start::schema(),
        ToolName::WorkItemOutcome => {
            let properties = outcome_parameter_properties();
            let identity = outcome_parameter_spec(
                cockpit_interface::interface_description::WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID,
            );
            let mut schema = object_schema(Value::Object(properties), &[]);
            let mut identities = Vec::with_capacity(identity.aliases.len() + 1);
            identities.push(identity.name.as_str());
            identities.extend(identity.aliases.iter().map(String::as_str));
            schema["oneOf"] = one_of_aliases(&identities);
            schema
        }
        ToolName::WorkItemStatus => {
            let mut properties = id_properties;
            properties["authorizationRequest"] = status_authorization_request_schema();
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
            schema["if"] = json!({"required": ["all"], "properties": {"all": {"const": true}}});
            schema["then"] = json!({"not": {"required": ["authorizationRequest"]}});
            schema
        }
        ToolName::WorkItemValidate => {
            let mut schema = object_schema(id_properties, &[]);
            schema["oneOf"] = one_of_aliases(WI_ID_KEYS);
            schema
        }
        ToolName::Blockers | ToolName::SafeActions => object_schema(
            json!({
                "contract": string_property("Repository-relative Contract path."),
            }),
            &[],
        ),
        ToolName::KnowledgeQuery => {
            let mut schema = object_schema(
                json!({
                    "topic": string_property("Optional knowledge topic filter."),
                    "component": string_property("Optional component filter."),
                    "state": string_property("Optional knowledge state filter."),
                    "workItemId": string_property("Optional Work Item filter."),
                    "contextWorkItemId": string_property("Match archive scope to the latest effective scope of this active Work Item."),
                    "view": {"type":"string","enum":["experience"],
                        "description":"Opt in to bounded, read-only facts from verified archived Work Items."},
                }),
                &[],
            );
            schema["allOf"] = json!([{
                "if": {"required":["view"]},
                "then": {"not":{"anyOf":[{"required":["topic"]},{"required":["state"]},{"required":["component"]}]}},
                "else": {"not":{"required":["contextWorkItemId"]}}
            }]);
            schema
        }
        ToolName::EvidenceGet => {
            let mut schema = object_schema(
                json!({
                    "path": string_property("Repository-relative evidence path."),
                    "evidencePath": string_property("Deprecated alias for path."),
                    "id": string_property("Evidence identifier or Work Item evidence stem."),
                }),
                &[],
            );
            schema["oneOf"] = one_of_aliases(EVIDENCE_ADDRESS_KEYS);
            schema
        }
        ToolName::EvidenceBundlePlan => object_schema(
            json!({
                "input": string_property("Local portable execution evidence file; supplied bytes do not authenticate their author."),
                "workItemId": string_property("Optional consumer Work Item; inspection does not require execution authority."),
            }),
            &["input"],
        ),
        ToolName::DelegatedEvidenceList => object_schema(
            json!({
                "workItemId": string_property("Work Item whose provider evidence is listed."),
            }),
            &["workItemId"],
        ),
        ToolName::Preflight => {
            let mut schema = object_schema(
                json!({
                    "contract": string_property("Repository-relative Contract path."),
                    "workItemId": string_property("Use the bound Contract for an accepted activation recovery awaiting review."),
                }),
                &[],
            );
            schema["oneOf"] = one_of_aliases(PREFLIGHT_SELECTOR_KEYS);
            schema
        }
        ToolName::WorkItemControls => {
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
            schema["oneOf"] = one_of_aliases(WI_ID_KEYS);
            schema["allOf"] = json!([
                {"oneOf": one_of_aliases(CONTROLS_PAYLOAD_KEYS)}
            ]);
            schema
        }
        ToolName::WorkItemUsageImport => object_schema(
            json!({"request": cockpit_protocol::usage::usage_import_request_schema()}),
            &["request"],
        ),
        ToolName::WorkItemUsageRecord => object_schema(
            json!({
                "request": cockpit_protocol::usage::usage_record_request_schema(),
            }),
            &["request"],
        ),
        ToolName::WorkItemMaterialCandidateFreeze => {
            let mut schema = object_schema(
                json!({
                    "workItemId": string_property("Active Work Item identifier."),
                    "message": string_property(cockpit_interface::interface_description::MATERIAL_CANDIDATE_MESSAGE_DESCRIPTION),
                    "apply": {"type": "object", "description": cockpit_interface::interface_description::MATERIAL_CANDIDATE_APPLY_DESCRIPTION}
                }),
                &["workItemId"],
            );
            schema["oneOf"] = json!([{"required":["message"]},{"required":["apply"]}]);
            schema
        }
        ToolName::WorkItemMaterialCandidatePreserve => object_schema(
            json!({"workItemId": string_property("Active Work Item identifier in the repository bound to this MCP request.")}),
            &["workItemId"],
        ),
        ToolName::WorkItemMaterialReviewPlan => object_schema(
            json!({
                "workItemId": string_property("Active Work Item whose committed material is being planned for review."),
            }),
            &["workItemId"],
        ),
        ToolName::WorkItemAuthorizationManifestPlan => object_schema(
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
                                    "budget": cockpit_protocol::TaskAuthorizationBatchBudget::schema()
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
        ToolName::WorkItemAuthorizationManifestReview => object_schema(
            json!({
                "manifest": task_authorization_batch_manifest_schema(),
                "review": task_authorization_batch_review_schema()
            }),
            &["manifest", "review"],
        ),
        ToolName::WorkItemAuthorizationBatchStart => object_schema(
            json!({"request": task_authorization_batch_start_schema()}),
            &["request"],
        ),
        ToolName::WorkItemAuthorizationBatchCheck => object_schema(
            json!({"request": task_authorization_batch_check_schema()}),
            &["request"],
        ),
        ToolName::WorkItemAuthorizationBatchOutcome => object_schema(
            json!({"request": task_authorization_batch_outcome_schema()}),
            &["request"],
        ),
        ToolName::WorkItemAuthorizationBatchInspect => object_schema(
            json!({"request": task_authorization_batch_inspection_schema()}),
            &["request"],
        ),
        ToolName::WorkItemAuthorizationBatchTerminate => object_schema(
            json!({"request": task_authorization_batch_termination_schema()}),
            &["request"],
        ),
        ToolName::WorkItemAuthorizationBatchLedger => object_schema(
            json!({
                "manifestDigest": digest_schema(),
                "workItemId": string_property("Exact member Work Item whose ledger is requested.")
            }),
            &["manifestDigest", "workItemId"],
        ),
        ToolName::WorkItemMaterialReviewRecord => object_schema(
            json!({
                "workItemId": string_property("Active Work Item whose material-review decision is being recorded."),
                "decision": cockpit_protocol::material_inspection_review_decision_input_schema(),
            }),
            &["workItemId", "decision"],
        ),
        ToolName::WorkItemActivationRecoveryPlan => object_schema(
            json!({"workItemId": string_property("Active Work Item with an eligible legacy activation gap.")}),
            &["workItemId"],
        ),
        ToolName::WorkItemActivationRecoveryRecord => object_schema(
            json!({"workItemId": string_property("Active Work Item for exact present-baseline recovery."),
                "decision":cockpit_protocol::activation_recovery_record_input_schema()}),
            &["workItemId", "decision"],
        ),
        ToolName::AuditQuery => audit_query_tool_schema(),
        ToolName::WorkItemRecover => {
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
            schema["oneOf"] = one_of_aliases(WI_ID_KEYS);
            schema["allOf"] = json!([
                {"oneOf": one_of_aliases(RECOVERY_PAYLOAD_KEYS)}
            ]);
            schema
        }
        ToolName::WorkItemLegacyCloseoutSourcePlan => object_schema(
            json!({"workItemId":string_property("Selected legacy Work Item identifier."),"sourceRepo":string_property("Optional independent pinned source checkout for first registration."),"request":legacy_source_payload_schema(false)}),
            &["workItemId", "request"],
        ),
        ToolName::WorkItemLegacyCloseoutSourceRecord => object_schema(
            json!({"workItemId":string_property("Selected legacy Work Item identifier."),"plan":legacy_source_payload_schema(true)}),
            &["workItemId", "plan"],
        ),
        ToolName::WorkItemReopen => delegated_reopen::schema(),
        ToolName::WorkItemSettleArchive => {
            let mut schema = object_schema(
                json!({
                    "workItemId": string_property("Exact archived Work Item whose protected journal is pending."),
                    "action": {"enum":["plan","apply"], "default":"plan",
                        "description":"Read-only plan is the default; apply clears only the explicitly selected journal."},
                    "settlementBindingDigest": digest_schema()
                }),
                &["workItemId"],
            );
            schema["oneOf"] = json!([
                {"properties":{"action":{"const":"plan"}},"not":{"required":["settlementBindingDigest"]}},
                {"required":["action","settlementBindingDigest"],"properties":{"action":{"const":"apply"}}}
            ]);
            schema
        }
        ToolName::WorkItemOrdinaryCleanup => object_schema(
            json!({
                "workItemId": string_property("Original closed Work Item with a durable ordinary cleanup binding."),
                "applyBinding": digest_schema(),
            }),
            &["workItemId", "applyBinding"],
        ),
        ToolName::WorkItemCloseoutRecoveryPlan | ToolName::WorkItemCloseoutRecover => {
            object_schema(
                json!({
                    "workItemId": string_property("Canonical closed Work Item identifier whose closeout is being inspected or recovered."),
                    "sourceRepo": string_property("Absolute path to the source checkout containing the archived closeout evidence."),
                }),
                &["workItemId", "sourceRepo"],
            )
        }
        ToolName::WorkItemRecoverSelectedLineage => {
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
            schema["oneOf"] = one_of_aliases(WI_ID_KEYS);
            schema["allOf"] = json!([
                {"oneOf": one_of_aliases(RECOVERY_PAYLOAD_KEYS)}
            ]);
            schema
        }
        ToolName::Verify => verify_node_selector_schema(object_schema(
            ::serde_json::json!({
                "workItemId": string_property("Optional Work Item to bind the verification receipt."),
                "recordExistingAttempt": {
                    "type":"string",
                    "pattern":"^sha256:[0-9a-f]{64}$",
                    "description":"Finish recording this exact stored verification attempt without running verification commands again. Requires workItemId and excludes planning or execution fields."
                },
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
                    "maximum": cockpit_protocol::MAX_VERIFICATION_TIMEOUT_SECONDS,
                    "description": "Finite command timeout in seconds. Omission defaults to 600 seconds for Cargo package tests and 300 seconds for other commands; explicit values require Contract or repository policy authorization.",
                },
                "planOnly": {
                    "type": "boolean",
                    "description": "Return identity-bound execute/reuse/stale actions without starting project verification commands.",
                },
            }),
            &[],
        )),
        ToolName::WorkItemParallel => parallel_tool_schema(),
        ToolName::WorkItemCoordination => work_item_coordination_schema(),
        ToolName::WorkItemComposition => object_schema(
            json!({
                "workItemId": string_property("Integration-owner Work Item identifier."),
                "generation": {"type":"integer", "minimum":1},
                "input": {"type":"object", "description":"Strict CompositionInput with candidate verifier identity."},
                "retryAttempt": string_property("Explicit retry of this exact stopped attempt, subject to the current safe retry rules."),
            }),
            &["workItemId", "generation", "input"],
        ),
        ToolName::WorkItemAmend => object_schema(
            json!({
                "workItemId": string_property("Active Work Item whose implementation Contract is being amended."),
                "request": contract_amendment_request_schema(),
            }),
            &["workItemId", "request"],
        ),
        ToolName::WorkItemAmendments => object_schema(
            json!({"workItemId": string_property("Work Item whose append-only amendment history is read.")}),
            &["workItemId"],
        ),
        ToolName::WorkItemEnvironmentDrift => environment_drift_schema(),
    };
    if task_caller_tool(tool.name()) {
        schema["properties"]["taskCaller"] = json!({
            "type":"object", "additionalProperties":false,
            "properties": {"schemaVersion":{"const":1},"actor":{"type":"string"},
                "authoritySource":{"type":"string"}, "assurance":{"const":"self_declared"}},
            "required":["schemaVersion","actor","authoritySource","assurance"],
            "description":cockpit_interface::interface_description::MCP_TASK_CALLER_DESCRIPTION
        });
    }
    schema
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
        "if": {"required": ["taskCaller"]},
        "then": {"required": ["action"], "properties": {"action": {"const": "acquire"}}},
        "oneOf": [
            {"allOf": [item_id.clone()], "not": {"anyOf": [{"required": ["action"]}, {"required": ["leaseId"]}]}},
            {"allOf": [item_id.clone(), {"required": ["action"]}], "properties": {"action": {"const": "inspect"}}, "not": {"required": ["leaseId"]}},
            {"allOf": [item_id.clone(), {"required": ["action"]}], "properties": {"action": {"const": "acquire"}}, "not": {"required": ["leaseId"]}},
            {"allOf": [item_id, {"required": ["action", "leaseId"]}], "properties": {"action": {"const": "release"}}},
            {"required": ["action"], "properties": {"action": {"const": "list"}}, "not": {"anyOf": [{"required": ["workItemId"]}, {"required": ["id"]}, {"required": ["leaseId"]}]}}
        ]
    })
}

fn verify_node_selector_schema(mut schema: Value) -> Value {
    let [_, plan_only] = VERIFY_NODE_REQUIRED;
    schema["properties"][VERIFY_NODE_SELECTOR]["pattern"] =
        json!(VERIFY_NODE_NON_WHITESPACE_PATTERN);
    let excluded = VERIFY_NODE_EXCLUSIVE.map(|field| json!({"required":[field]}));
    schema["if"] = json!({"required":[VERIFY_NODE_SELECTOR]});
    schema["then"] = json!({
        "required": VERIFY_NODE_REQUIRED,
        "properties": { (plan_only): {"const":true} },
        "not": {"anyOf": excluded}
    });
    schema["allOf"] = json!([{
        "if":{"required":["recordExistingAttempt"]},
        "then":{
            "required":["workItemId"],
            "not":{"anyOf":VERIFY_RECORD_EXCLUSIVE.map(|field| json!({"required":[field]}))}
        }
    }]);
    schema
}
