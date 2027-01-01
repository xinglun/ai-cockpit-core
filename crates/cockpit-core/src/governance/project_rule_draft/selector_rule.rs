macro_rules! project_rule_effect_uses_destination {
    ($effect:expr) => {
        matches!(
            $effect,
            ProjectRuleEffect::Export | ProjectRuleEffect::Publish
        )
    };
}

pub(crate) use project_rule_effect_uses_destination;

macro_rules! has_exact_destination_shape {
    ($uses_destination:expr, $has_destination:expr) => {
        $uses_destination == $has_destination
    };
}

pub(crate) use has_exact_destination_shape;

macro_rules! project_rule_retained {
    ($same_selector:expr, $prior_denies:expr, $next_denies:expr) => {
        $same_selector && (!$prior_denies || $next_denies)
    };
}

pub(crate) use project_rule_retained;
