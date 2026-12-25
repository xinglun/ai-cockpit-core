macro_rules! exact_project_selector_matches {
    ($observed:expr, $expected:expr) => {{
        let selector = $observed;
        let expected = $expected;
        matches!(
            (selector.effect(), expected.effect()),
            (
                ProjectRuleEffect::ReadProtected,
                ProjectRuleEffect::ReadProtected
            ) | (ProjectRuleEffect::Write, ProjectRuleEffect::Write)
                | (ProjectRuleEffect::Export, ProjectRuleEffect::Export)
                | (ProjectRuleEffect::Publish, ProjectRuleEffect::Publish)
                | (ProjectRuleEffect::Delete, ProjectRuleEffect::Delete)
        ) && selector.target() == expected.target()
            && selector.destination() == expected.destination()
    }};
}
pub(crate) use exact_project_selector_matches;

macro_rules! exact_project_rule_match {
    ($rule:expr, $expected:expr) => {{
        let rule = $rule;
        if exact_project_selector_matches!(rule.selector(), $expected) {
            Some(rule.restriction())
        } else {
            None
        }
    }};
}
pub(crate) use exact_project_rule_match;
