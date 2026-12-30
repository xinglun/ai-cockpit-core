use cockpit_interface::mcp_input::{
    NON_BLANK_PATTERN,
    work_item_start::{WorkItemStartInput, schema},
};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn minimal_request() -> Value {
    json!({
        "workItemId": "WI-TEXT-ARRAYS",
        "intent": "Compare text fields",
        "goal": "Preserve list entries",
        "scope": ["docs/guide.md"]
    })
}

fn string_arrays(description: &Value) -> BTreeSet<&str> {
    description["properties"]
        .as_object()
        .expect("Start properties")
        .iter()
        .filter(|(_, field)| field["type"] == "array" && field["items"]["type"] == "string")
        .map(|(name, _)| name.as_str())
        .collect()
}

#[test]
fn start_text_array_schema_matches_minimal_decoding() {
    let description = schema();
    let minimal = minimal_request();
    let request = minimal.as_object().unwrap();
    let required = description["required"].as_array().unwrap();
    assert_eq!(required.len(), request.len());
    for name in request.keys() {
        assert!(
            required.contains(&json!(name)),
            "missing required field {name}"
        );
    }

    let arrays = string_arrays(&description);
    assert_eq!(arrays.len(), 6);
    assert!(arrays.contains("scope"));
    let mut explicit = request.clone();
    for name in arrays {
        let field = &description["properties"][name];
        assert_eq!(field["items"]["minLength"], 1, "{name}");
        assert_eq!(field["items"]["pattern"], NON_BLANK_PATTERN, "{name}");
        if name == "scope" {
            assert_eq!(field["minItems"], 1);
        } else {
            if let Some(minimum) = field.get("minItems") {
                assert_eq!(minimum, &json!(0), "{name}");
            }
            explicit.insert(name.to_owned(), json!([]));
        }
    }

    for input in [request, &explicit] {
        let decoded = WorkItemStartInput::decode(input).unwrap();
        assert_eq!(decoded.scope, ["docs/guide.md"]);
        assert!(decoded.out_of_scope.is_empty());
        assert!(decoded.acceptance_criteria.is_empty());
        assert!(decoded.required_evidence_classes.is_empty());
        assert!(decoded.verification.is_empty());
        assert!(decoded.sources.is_empty());
    }
}

#[test]
fn start_text_arrays_preserve_field_identity_and_order() {
    let mut request = minimal_request();
    request["scope"] = json!(["docs/z,notes.md", "docs/a.md", "docs/z,notes.md"]);
    request["outOfScope"] = json!(["drafts/z.md", "drafts/a,b.md", "drafts/z.md"]);
    request["acceptanceCriteria"] = json!(["Title, subtitle", "Body", "Title, subtitle"]);
    request["requiredEvidenceClasses"] = json!(["review:two", "review:one", "review:two"]);
    request["verification"] = json!(["Text, second", "Text, first", "Text, second"]);
    request["sources"] = json!(["Note: Z", "Note: A", "Note: Z"]);

    let decoded = WorkItemStartInput::decode(request.as_object().unwrap()).unwrap();
    let description = schema();
    let mut remaining = string_arrays(&description);
    for (name, values) in [
        ("scope", decoded.scope),
        ("outOfScope", decoded.out_of_scope),
        ("acceptanceCriteria", decoded.acceptance_criteria),
        ("requiredEvidenceClasses", decoded.required_evidence_classes),
        ("verification", decoded.verification),
        ("sources", decoded.sources),
    ] {
        assert!(
            remaining.remove(name),
            "unexpected or repeated field {name}"
        );
        assert_eq!(json!(values), request[name], "{name}");
    }
    assert!(
        remaining.is_empty(),
        "unexercised string arrays: {remaining:?}"
    );
}
