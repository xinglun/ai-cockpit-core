use vstd::prelude::*;

#[path = "../../src/governance/object_execution/selector_lookup_rule.rs"]
mod selector_lookup_rule;
use selector_lookup_rule::exact_project_rule_match;
pub(crate) use selector_lookup_rule::exact_project_selector_matches;

verus! {
    #[derive(Clone, Copy)]
    pub enum ProjectRuleEffect { ReadProtected, Write, Export, Publish, Delete }

    #[derive(Clone, Copy)]
    pub enum ProjectRuleRestriction { Deny, RequireReview }

    #[derive(Clone, Copy)]
    pub struct ProjectRuleSelector<'a> {
        pub effect: ProjectRuleEffect,
        pub target: &'a str,
        pub destination: Option<&'a str>,
    }

    impl<'a> ProjectRuleSelector<'a> {
        pub fn effect(&self) -> (value: ProjectRuleEffect)
            ensures value == self.effect,
        { self.effect }

        pub fn target(&self) -> (value: &'a str)
            ensures value@ == self.target@,
        { self.target }

        pub fn destination(&self) -> (value: Option<&'a str>)
            ensures value == self.destination,
        { self.destination }
    }

    #[derive(Clone, Copy)]
    pub struct ProjectRule<'a> {
        pub selector: ProjectRuleSelector<'a>,
        pub restriction: ProjectRuleRestriction,
    }

    impl<'a> ProjectRule<'a> {
        pub fn selector(&self) -> (value: &ProjectRuleSelector<'a>)
            ensures *value == self.selector,
        { &self.selector }

        pub fn restriction(&self) -> (value: ProjectRuleRestriction)
            ensures value == self.restriction,
        { self.restriction }
    }

    pub open spec fn same_selector(left: ProjectRuleSelector, right: ProjectRuleSelector) -> bool {
        left.effect == right.effect && left.target@ == right.target@
            && match (left.destination, right.destination) {
                (Some(left), Some(right)) => left@ == right@,
                (None, None) => true,
                _ => false,
            }
    }

    pub open spec fn restriction_from(
        rules: Seq<ProjectRule>, selector: ProjectRuleSelector, index: nat,
    ) -> Option<ProjectRuleRestriction>
        decreases rules.len() - index,
    {
        if index >= rules.len() {
            None
        } else if same_selector(rules[index as int].selector, selector) {
            Some(rules[index as int].restriction)
        } else {
            restriction_from(rules, selector, index + 1)
        }
    }

    pub fn exact_selector_distinguishes_last_character_and_optional_destination() {
        let wanted = ProjectRuleSelector {
            effect: ProjectRuleEffect::Export, target: "resource-a", destination: Some("receiver-a"),
        };
        let wrong_target = ProjectRuleSelector {
            effect: ProjectRuleEffect::Export, target: "resource-b", destination: Some("receiver-a"),
        };
        let wrong_destination = ProjectRuleSelector {
            effect: ProjectRuleEffect::Export, target: "resource-a", destination: Some("receiver-b"),
        };
        let absent_destination = ProjectRuleSelector {
            effect: ProjectRuleEffect::Export, target: "resource-a", destination: None,
        };
        let unrelated = [
            ProjectRule { selector: wrong_target, restriction: ProjectRuleRestriction::RequireReview },
            ProjectRule { selector: wrong_destination, restriction: ProjectRuleRestriction::RequireReview },
            ProjectRule { selector: absent_destination, restriction: ProjectRuleRestriction::RequireReview },
        ];
        let exact = [
            unrelated[0], unrelated[1], unrelated[2],
            ProjectRule { selector: wanted, restriction: ProjectRuleRestriction::Deny },
        ];
        let absent = exact_project_restriction(&unrelated, &wanted);
        let found = exact_project_restriction(&exact, &wanted);
        proof {
            assert(!same_selector(wanted, wrong_target));
            assert(!same_selector(wanted, wrong_destination));
            assert(!same_selector(wanted, absent_destination));
            reveal_with_fuel(restriction_from, 5);
            assert(absent.is_none());
            assert(found == Some(ProjectRuleRestriction::Deny));
        }
    }

    pub fn exact_project_restriction(
        rules: &[ProjectRule], selector: &ProjectRuleSelector,
    ) -> (selected: Option<ProjectRuleRestriction>)
        ensures selected == restriction_from(rules@, *selector, 0),
    {
        let mut index = 0;
        while index < rules.len()
            invariant
                0 <= index <= rules.len(),
                restriction_from(rules@, *selector, 0) ==
                    restriction_from(rules@, *selector, index as nat),
            decreases rules.len() - index,
        {
            let item = &rules[index];
            let selected = exact_project_rule_match!(item, selector);
            assert(selected == if same_selector(item.selector, *selector) {
                Some(item.restriction)
            } else {
                None
            });
            if selected.is_some() {
                return selected;
            }
            index += 1;
        }
        None
    }
}
