use saphyr_parser::{Event, Parser};

const CLAIM: &str = "sensitive_action_protection";
const UNVERIFIED: &str = "sensitive_action_protection is a design preview: keep it out of capabilityClaims until the registered end-to-end acceptance proves enforcement";
const AMBIGUOUS: &str =
    "capabilityClaims must not use aliases, nested collections, or duplicate declarations";

pub(super) fn sensitive_action_claim_issue(head: &str) -> Option<&'static str> {
    let mut depth = 0usize;
    let mut key = true;
    let mut pending = false;
    let mut in_claims = false;
    let mut declared = false;
    for next in Parser::new_from_str(head) {
        let Ok((event, _)) = next else {
            return Some("invalid documentation frontmatter YAML");
        };
        match event {
            Event::Scalar(value, _, anchor, tag) if depth == 1 && key => {
                if value == "<<" {
                    return Some(AMBIGUOUS);
                }
                pending = value == "capabilityClaims";
                if pending && (declared || anchor != 0 || tag.is_some()) {
                    return Some(AMBIGUOUS);
                }
                declared |= pending;
                key = false;
            }
            Event::Scalar(value, _, anchor, tag) if (depth == 1 && pending) || in_claims => {
                if anchor != 0 || tag.is_some() {
                    return Some(AMBIGUOUS);
                }
                if value == CLAIM {
                    return Some(UNVERIFIED);
                }
                if depth == 1 {
                    key = true;
                    pending = false;
                }
            }
            Event::Scalar(..) if depth == 1 => key = true,
            Event::Alias(_) if (depth == 1 && (pending || key)) || in_claims => {
                return Some(AMBIGUOUS);
            }
            Event::Alias(_) if depth == 1 => key = true,
            Event::MappingStart(..) if (depth == 1 && (pending || key)) || in_claims => {
                return Some(AMBIGUOUS);
            }
            Event::SequenceStart(anchor, tag) if depth == 1 && pending => {
                if anchor != 0 || tag.is_some() {
                    return Some(AMBIGUOUS);
                }
                in_claims = true;
                depth += 1;
            }
            Event::SequenceStart(..) if (depth == 1 && key) || in_claims => {
                return Some(AMBIGUOUS);
            }
            Event::MappingStart(..) | Event::SequenceStart(..) => depth += 1,
            Event::MappingEnd | Event::SequenceEnd => {
                depth = depth.saturating_sub(1);
                if depth == 1 {
                    key = true;
                    pending = false;
                    in_claims = false;
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_premature_enforcement_claim_is_rejected_in_supported_yaml_styles() {
        for claim in [
            "capabilityClaims:\n  - sensitive_action_protection\n",
            "capabilityClaims: [cli_lifecycle, 'sensitive_action_protection']\n",
            "\"\\u0063apabilityClaims\": [\"sensitive_action_protectio\\u006e\"]\n",
        ] {
            assert_eq!(sensitive_action_claim_issue(claim), Some(UNVERIFIED));
        }
    }

    #[test]
    fn unrelated_claims_and_preview_description_are_unchanged() {
        let head = "description: 'Design preview: sensitive_action_protection'\naudience: [adopter]\ncapabilityClaims:\n  - cli_lifecycle\n  - mcp_adapter\n";
        assert_eq!(sensitive_action_claim_issue(head), None);
    }

    #[test]
    fn indirect_or_duplicate_claim_declarations_cannot_hide_a_promotion() {
        for head in [
            "description: &name sensitive_action_protection\ncapabilityClaims: [*name]\n",
            "capabilityClaims: [cli_lifecycle]\ncapabilityClaims: [mcp_adapter]\n",
        ] {
            assert_eq!(sensitive_action_claim_issue(head), Some(AMBIGUOUS));
        }
    }
}
