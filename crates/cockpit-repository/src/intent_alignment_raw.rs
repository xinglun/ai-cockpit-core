use super::intent_alignment_control_rule::{
    IntentAlignmentControl, IntentAlignmentState, intent_alignment_control,
};
use serde_json::Value;

#[path = "intent_alignment_raw_rule.rs"]
mod raw_rule;
use raw_rule::{intent_raw_control, intent_raw_evidence_complete};

macro_rules! intent_native_expression {
    ($expression:expr) => {
        $expression
    };
}

fn intent_nonblank(raw: Option<&str>) -> bool {
    raw.is_some_and(|text| !text.trim().is_empty())
}

fn raw_item_chars(raw: &Value) -> Option<&str> {
    raw.as_str()
}

fn intent_evidence_complete(raw: Option<&[Value]>) -> bool {
    intent_raw_evidence_complete!(intent_native_expression, raw, items, i, [], [], [], [])
}

pub(super) fn validate_raw_record(
    state: IntentAlignmentState,
    evidence: Option<&Value>,
    reason: Option<&Value>,
) -> IntentAlignmentControl {
    intent_raw_control!(
        state,
        evidence.and_then(Value::as_array).map(Vec::as_slice),
        reason.and_then(Value::as_str)
    )
}

#[cfg(test)]
#[path = "../tests/common/intent_alignment_scalar_model.rs"]
mod scalar_model;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn result_code(value: IntentAlignmentControl) -> u8 {
        match value {
            IntentAlignmentControl::MissingEvidence => 0,
            IntentAlignmentControl::MissingReason => 1,
            IntentAlignmentControl::StructurallyComplete => 2,
        }
    }

    #[test]
    fn native_scalar_witness_matches_formal_unicode_model_for_every_scalar() {
        use super::scalar_model::intent_scalar_whitespace_model;
        let mut count = 0;
        for n in 0..=0x10ffff {
            if let Some(character) = char::from_u32(n) {
                assert_eq!(
                    character.is_whitespace(),
                    intent_scalar_whitespace_model!(character),
                    "{n:x}"
                );
                let mut bytes = [0; 4];
                let text = character.encode_utf8(&mut bytes);
                assert_eq!(
                    intent_nonblank(Some(text)),
                    !intent_scalar_whitespace_model!(character),
                    "{n:x}"
                );
                count += 1;
            }
        }
        assert_eq!(count, 1_112_064);
    }

    #[test]
    fn native_trim_matches_the_formal_model_for_every_short_mixed_text() {
        use super::scalar_model::intent_scalar_whitespace_model;
        let alphabet = [
            ' ', '\t', '\u{85}', '\u{a0}', '\u{2003}', '\u{3000}', '\u{200b}', '\0', 'x', '中',
        ];
        let mut texts = vec![String::new()];
        let mut start = 0;
        for _ in 0..4 {
            let end = texts.len();
            for index in start..end {
                for character in alphabet {
                    let mut text = texts[index].clone();
                    text.push(character);
                    texts.push(text);
                }
            }
            start = end;
        }
        assert_eq!(texts.len(), 11_111);
        for text in &texts {
            assert_eq!(
                intent_nonblank(Some(text)),
                text.chars()
                    .any(|character| !intent_scalar_whitespace_model!(character)),
                "{text:?}"
            );
        }
        assert!(!intent_nonblank(None));
    }

    fn old_nonblank(value: Option<&Value>) -> bool {
        value
            .and_then(Value::as_str)
            .is_some_and(|s| !s.trim().is_empty())
    }

    fn old_record(
        state: IntentAlignmentState,
        evidence: Option<&Value>,
        reason: Option<&Value>,
    ) -> IntentAlignmentControl {
        let evidence = evidence.and_then(Value::as_array).is_some_and(|items| {
            !items.is_empty() && items.iter().all(|item| old_nonblank(Some(item)))
        });
        match state {
            IntentAlignmentState::Resolved if !evidence => IntentAlignmentControl::MissingEvidence,
            IntentAlignmentState::Unresolved if !old_nonblank(reason) => {
                IntentAlignmentControl::MissingReason
            }
            _ => IntentAlignmentControl::StructurallyComplete,
        }
    }

    #[test]
    fn raw_json_projection_matches_old_trim_rule_for_type_and_list_boundaries() {
        let values = [
            json!(null),
            json!(true),
            json!(23),
            json!({}),
            json!([]),
            json!(""),
            json!(" "),
            json!("\t\n"),
            json!("\u{85}\u{a0}"),
            json!("\u{2003}\u{3000}"),
            json!("\u{200b}"),
            json!("\0"),
            json!("x"),
            json!("中"),
            json!("  x  "),
        ];
        let mut evidence = vec![None];
        evidence.extend(values.iter().cloned().map(Some));
        for left in &values {
            evidence.push(Some(json!([left])));
            for right in &values {
                evidence.push(Some(json!([left, right])));
            }
        }
        for evidence in &evidence {
            for reason in std::iter::once(None).chain(values.iter().map(Some)) {
                for state in [
                    IntentAlignmentState::Resolved,
                    IntentAlignmentState::Unknown,
                    IntentAlignmentState::Unresolved,
                ] {
                    assert_eq!(
                        result_code(validate_raw_record(state, evidence.as_ref(), reason)),
                        result_code(old_record(state, evidence.as_ref(), reason))
                    );
                }
            }
        }
    }
}
