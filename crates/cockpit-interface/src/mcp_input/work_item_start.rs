use serde_json::{Map, Value, json};

const TOOL: &str = "work_item_start";

type Object = Map<String, Value>;

#[derive(Clone, Copy)]
enum Kind {
    Deliverable,
    Text(Option<&'static str>),
    TextArray(usize),
    Prepare(bool),
    Object,
    ObjectArray,
}

struct Field {
    name: &'static str,
    description: &'static str,
    kind: Kind,
    required: bool,
}

macro_rules! fields {
    ($($field:ident => ($name:literal, $kind:expr, $required:literal, $description:literal)),+ $(,)?) => {
        $(const $field: Field = Field {
            name: $name, description: $description, kind: $kind, required: $required,
        };)+
        const FIELDS: &[Field] = &[$($field),+];
    };
}

fields! {
    ID => ("workItemId", Kind::Text(None), true, "Canonical Work Item identifier."),
    DELIVERABLE => ("deliverable", Kind::Deliverable, false, "Typed deliverable: repository_work or project_operation:<operation-id>. Required by managed intake and never grants an effect."),
    INTENT => ("intent", Kind::Text(None), true, "Human-supplied reason for the Work Item; do not infer missing intent."),
    GOAL => ("goal", Kind::Text(None), true, "Human-supplied bounded outcome."),
    SCOPE => ("scope", Kind::TextArray(1), true, "Repository-relative path or glob."),
    OUT_OF_SCOPE => ("outOfScope", Kind::TextArray(0), false, "Explicit excluded path or behavior."),
    RISK => ("risk", Kind::Text(Some("normal")), false, "Risk classification; defaults to normal."),
    AUTHORITY => ("authority", Kind::Text(Some("missing")), false, "Human-supplied authority; defaults to missing and never grants authority by inference."),
    ACCEPTANCE => ("acceptanceCriteria", Kind::TextArray(0), false, "Human-supplied acceptance criterion."),
    EVIDENCE => ("requiredEvidenceClasses", Kind::TextArray(0), false, "Evidence class required by the Contract."),
    VERIFICATION => ("verification", Kind::TextArray(0), false, "Explicit verification command. When omitted, Runtime uses the repository-observed default."),
    SOURCES => ("sources", Kind::TextArray(0), false, "Human- or task-provided source reference appended before preflight."),
    PREPARE => ("prepare", Kind::Prepare(true), false, "Defaults to true for compatibility. False saves complete initial declarations without preflight or checkpoint."),
    TASK_AUTHORIZATION => ("taskAuthorization", Kind::Object, false, "Explicit bounded local task policy. Native owner confirmation is still required; this object alone grants no authority."),
    DEVELOPMENT_REVIEW => ("developmentReview", Kind::Object, false, "Explicit opt-in policy; only formal native owner review establishes its local delegation."),
    SCENARIO_COVERAGE => ("scenarioCoverage", Kind::ObjectArray, false, "Typed unverified initial scenario plans, with empty evidence."),
}

pub fn schema() -> Value {
    let properties: Map<_, _> = FIELDS
        .iter()
        .map(|field| (field.name.to_owned(), field.schema()))
        .collect();
    let required: Vec<_> = FIELDS
        .iter()
        .filter(|field| field.required)
        .map(|field| field.name)
        .collect();
    json!({"type":"object", "properties":properties, "required":required, "additionalProperties":false})
}

impl Field {
    fn schema(&self) -> Value {
        let text = || json!({"type": "string", "minLength": 1, "description": self.description});
        let array_text = || {
            let mut schema = text();
            schema["pattern"] = json!(super::NON_BLANK_PATTERN);
            schema
        };
        match self.kind {
            Kind::Deliverable => json!({"type":"string","description": self.description,
                "pattern":cockpit_protocol::WORK_ITEM_DELIVERABLE_PATTERN,
                "maxLength":cockpit_protocol::WORK_ITEM_DELIVERABLE_MAX_LENGTH}),

            Kind::Text(default) => {
                let mut schema = text();
                if let Some(default) = default {
                    schema["default"] = json!(default);
                }
                schema
            }
            Kind::TextArray(0) => json!({"type": "array", "items": array_text()}),
            Kind::TextArray(minimum) => {
                json!({"type": "array", "minItems": minimum, "items": array_text()})
            }
            Kind::Prepare(default) => {
                json!({"type": "boolean", "description": self.description, "default": default})
            }
            Kind::Object => json!({"type": "object", "description": self.description}),
            Kind::ObjectArray => {
                json!({"type": "array", "items": {"type": "object"}, "description": self.description})
            }
        }
    }

    fn raw<'a>(&self, input: &'a Object) -> Option<&'a Value> {
        input.get(self.name)
    }

    fn invalid(&self, detail: &str) -> String {
        format!("invalid arguments for {TOOL}: {} {detail}", self.name)
    }

    fn text<'a>(&self, input: &'a Object) -> Result<&'a str, String> {
        let Kind::Text(default) = self.kind else {
            unreachable!()
        };
        match self.raw(input) {
            Some(Value::String(value)) if !value.is_empty() => Ok(value),
            Some(_) => Err(self.invalid("must be a non-empty string")),
            None => default.ok_or_else(|| self.invalid("is required")),
        }
    }

    fn text_array(&self, input: &Object) -> Result<Vec<String>, String> {
        let Kind::TextArray(minimum) = self.kind else {
            unreachable!()
        };
        let Some(value) = self.raw(input) else {
            return if self.required {
                Err(self.invalid("is required"))
            } else {
                Ok(Vec::new())
            };
        };
        let items = value
            .as_array()
            .ok_or_else(|| self.invalid("must be an array of strings"))?;
        if items.len() < minimum
            || items
                .iter()
                .any(|item| item.as_str().is_none_or(|value| value.trim().is_empty()))
        {
            return Err(self.invalid(&format!(
                "must contain at least {minimum} non-empty strings"
            )));
        }
        Ok(items
            .iter()
            .map(|item| item.as_str().expect("validated string").to_owned())
            .collect())
    }

    fn prepare(&self, input: &Object) -> Result<bool, String> {
        let Kind::Prepare(default) = self.kind else {
            unreachable!()
        };
        self.raw(input)
            .map(|value| {
                value
                    .as_bool()
                    .ok_or_else(|| self.invalid("must be a boolean"))
            })
            .transpose()
            .map(|value| value.unwrap_or(default))
    }
}

pub struct WorkItemStartInput<'a> {
    pub work_item_id: &'a str,
    pub deliverable: Option<cockpit_protocol::WorkItemDeliverable>,
    pub intent: &'a str,
    pub goal: &'a str,
    pub scope: Vec<String>,
    pub out_of_scope: Vec<String>,
    pub risk: &'a str,
    pub authority: &'a str,
    pub acceptance_criteria: Vec<String>,
    pub required_evidence_classes: Vec<String>,
    pub verification: Vec<String>,
    pub sources: Vec<String>,
    pub prepare: bool,
    pub task_authorization: Result<Option<cockpit_protocol::TaskAuthorizationPolicy>, String>,
    pub development_review: Result<Option<cockpit_protocol::DevelopmentReviewPolicy>, String>,
    pub scenario_coverage: Result<Vec<cockpit_protocol::ScenarioCoverageEntry>, String>,
}

impl<'a> WorkItemStartInput<'a> {
    pub fn decode(input: &'a Object) -> Result<Self, String> {
        let prepare = PREPARE.prepare(input)?;
        let work_item_id = ID.text(input)?;
        let intent = INTENT.text(input)?;
        let goal = GOAL.text(input)?;
        let scope = SCOPE.text_array(input)?;
        let risk = RISK.text(input)?;
        let authority = AUTHORITY.text(input)?;
        Ok(Self {
            work_item_id,
            deliverable: DELIVERABLE
                .raw(input)
                .map(|_| {
                    DELIVERABLE
                        .raw(input)
                        .and_then(Value::as_str)
                        .ok_or_else(|| DELIVERABLE.invalid("must be a typed deliverable string"))?
                        .parse::<cockpit_protocol::WorkItemDeliverable>()
                        .map_err(|error| DELIVERABLE.invalid(error))
                })
                .transpose()?,
            intent,
            goal,
            scope,
            risk,
            authority,
            prepare,
            out_of_scope: OUT_OF_SCOPE.text_array(input)?,
            acceptance_criteria: ACCEPTANCE.text_array(input)?,
            required_evidence_classes: EVIDENCE.text_array(input)?,
            verification: VERIFICATION.text_array(input)?,
            sources: SOURCES.text_array(input)?,
            task_authorization: decode_optional(
                TASK_AUTHORIZATION.raw(input),
                "invalid taskAuthorization",
            ),
            development_review: decode_optional(
                DEVELOPMENT_REVIEW.raw(input),
                "invalid developmentReview",
            ),
            scenario_coverage: decode_optional(
                SCENARIO_COVERAGE.raw(input),
                "invalid initial scenarioCoverage",
            )
            .map(Option::unwrap_or_default),
        })
    }
}

fn decode_optional<T: serde::de::DeserializeOwned>(
    raw: Option<&Value>,
    diagnostic: &str,
) -> Result<Option<T>, String> {
    raw.cloned()
        .map(serde_json::from_value)
        .transpose()
        .map_err(|error| format!("{diagnostic}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advertised_start_defaults_match_decoding_omitted_fields() {
        let request = json!({
            "workItemId": "WI-SCHEMA-DEFAULTS",
            "intent": "Read advertised defaults",
            "goal": "Compare schema and decoder",
            "scope": ["src/**"],
        });
        let decoded = WorkItemStartInput::decode(request.as_object().unwrap()).unwrap();
        let schema = schema();
        let properties = &schema["properties"];
        assert_eq!(properties["risk"]["default"], json!(decoded.risk));
        assert_eq!(properties["authority"]["default"], json!(decoded.authority));
        assert_eq!(properties["prepare"]["default"], json!(decoded.prepare));
        assert!(properties["workItemId"].get("default").is_none());
        assert!(properties["verification"].get("default").is_none());
    }
}
