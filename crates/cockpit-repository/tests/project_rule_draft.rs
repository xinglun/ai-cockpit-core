use cockpit_core::governance::project_rule_draft::{ProjectRuleEffect, ProjectRuleRestriction};
use cockpit_repository::governance::project_rule_draft::{
    ProjectRuleDraftError, parse_project_rule_draft,
};

fn rule(
    id: &str,
    effect: &str,
    target: &str,
    destination: Option<&str>,
    restriction: &str,
) -> String {
    let destination = destination
        .map(|value| format!("destination = {value:?}\n"))
        .unwrap_or_default();
    format!(
        "[[rules]]\nid = {id:?}\neffect = {effect:?}\ntarget = {target:?}\n{destination}restriction = {restriction:?}\n"
    )
}

fn draft(rules: &[String]) -> String {
    format!("schema_version = 1\n{}", rules.join("\n"))
}

#[test]
fn protected_exact_rules_parse_to_a_draft_only() {
    let input = draft(&[
        rule(
            "export-1",
            "export",
            "source-data",
            Some("partner"),
            "require_review",
        ),
        rule("write-1", "write", "source-data", None, "deny"),
    ]);
    let parsed = parse_project_rule_draft(input.as_bytes()).unwrap();
    let rules = parsed.rules().collect::<Vec<_>>();
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0].id().as_str(), "export-1");
    assert_eq!(rules[0].selector().effect(), ProjectRuleEffect::Export);
    assert_eq!(
        rules[0].selector().destination().unwrap().as_str(),
        "partner"
    );
    assert_eq!(
        rules[0].restriction(),
        ProjectRuleRestriction::RequireReview
    );
    assert_eq!(rules[1].selector().effect(), ProjectRuleEffect::Write);
    assert_eq!(rules[1].restriction(), ProjectRuleRestriction::Deny);
    let empty = parse_project_rule_draft(b"schema_version = 1\nrules = []\n").unwrap();
    assert_eq!(empty.rules().count(), 0);
}

#[test]
fn duplicate_ids_or_exact_scope_are_distinct_errors() {
    let first = rule("rule-1", "write", "docs", None, "deny");
    for (second, expected) in [
        (
            rule("rule-1", "delete", "docs", None, "deny"),
            "duplicate_rule_id",
        ),
        (
            rule("rule-2", "write", "docs", None, "require_review"),
            "duplicate_selector",
        ),
    ] {
        let input = draft(&[first.clone(), second]);
        assert_eq!(
            parse_project_rule_draft(input.as_bytes())
                .unwrap_err()
                .code(),
            expected
        );
    }
}

#[test]
fn restrictions_cannot_permit_or_execute_and_effects_are_closed() {
    for input in [
        draft(&[rule("r", "independent", "docs", None, "deny")]),
        draft(&[rule("r", "unknown", "docs", None, "deny")]),
        draft(&[rule("r", "write", "docs", None, "allow")]),
        draft(&[rule("r", "write", "docs", None, "deny")]) + "command = \"echo nope\"\n",
        "schema_version = 1\nactive = true\nrules = []\n".into(),
        "schema_version = 1\nschema_version = 1\nrules = []\n".into(),
        "schema_version = 2\nrules = []\n".into(),
    ] {
        assert!(
            parse_project_rule_draft(input.as_bytes()).is_err(),
            "{input}"
        );
    }
}

#[test]
fn selectors_require_canonical_exact_identifiers_and_correct_destination_shape() {
    for (effect, target, destination) in [
        ("write", "src/*", None),
        ("write", "../escape", None),
        ("write", "Upper", None),
        ("write", "docs", Some("unexpected")),
        ("read_protected", "docs", None),
        ("export", "docs", None),
        ("publish", "docs", Some("https://destination.invalid/")),
    ] {
        let target = if effect == "read_protected" {
            " docs"
        } else {
            target
        };
        let input = draft(&[rule("r", effect, target, destination, "deny")]);
        assert!(
            parse_project_rule_draft(input.as_bytes()).is_err(),
            "{input}"
        );
    }
    let input = draft(&[rule(" bad-id", "delete", "docs", None, "deny")]);
    assert!(parse_project_rule_draft(input.as_bytes()).is_err());
}

#[test]
fn untrusted_input_is_bounded_and_errors_do_not_echo_source_values() {
    let result = parse_project_rule_draft(&vec![b'a'; 64 * 1024 + 1]);
    assert!(matches!(
        result,
        Err(ProjectRuleDraftError::TooLarge { .. })
    ));
    assert!(parse_project_rule_draft(&[0xff]).is_err());
    let input = b"schema_version = 1\nrules = \"private_fixture_value\"\n";
    let error = parse_project_rule_draft(input).unwrap_err();
    assert!(!error.to_string().contains("private_fixture_value"));
}

use cockpit_core::Digest;
use cockpit_core::governance::project_rule_draft::candidate_certificate::RuleCandidateError;
use cockpit_core::governance::project_rule_draft::candidate_certificate::acceptance_cases::RuleAcceptanceError;
use cockpit_repository::governance::project_rule_draft::review_cases::ProjectRuleReviewCases;

const CANDIDATE: &str = r#"schema_version = 2

[[rules]]
id = "protect-write"
effect = "write"
target = "resource"
restriction = "deny"

[[cases]]
rule = "protect-write"
scenario = "exact_selector"
expect = "denied"

[[cases]]
rule = "protect-write"
scenario = "wrong_effect"
expect = "unavailable"

[[cases]]
rule = "protect-write"
scenario = "missing_authority"
expect = "unavailable"
"#;

#[test]
fn exact_atomic_format_has_no_executable_or_self_approval_fields() {
    let parsed = ProjectRuleReviewCases::parse_exact_candidate(CANDIDATE.as_bytes()).unwrap();
    assert_eq!(
        *parsed.candidate_bytes(),
        Digest::sha256_bytes(CANDIDATE.as_bytes())
    );
    assert_ne!(
        ProjectRuleReviewCases::parse_exact_candidate(format!("{CANDIDATE}\n").as_bytes())
            .unwrap()
            .candidate_bytes(),
        parsed.candidate_bytes()
    );
    assert_eq!(
        parsed.check(None).unwrap_err(),
        RuleAcceptanceError::Candidate(RuleCandidateError::AuthorityUnavailable)
    );
    for malformed in [
        "schema_version = 1\nrules = []\n".to_owned(),
        "schema_version = 2\nrules = []\n".to_owned(),
        CANDIDATE.replace(
            "expect = \"denied\"",
            "expect = \"denied\"\ncommand = \"cargo test\"",
        ),
        CANDIDATE.replace("wrong_effect", "approve"),
    ] {
        assert!(ProjectRuleReviewCases::parse_exact_candidate(malformed.as_bytes()).is_err());
    }
    assert!(parse_project_rule_draft(b"schema_version = 1\nrules = []\n").is_ok());
    assert!(parse_project_rule_draft(CANDIDATE.as_bytes()).is_err());
}
