macro_rules! required_case_agrees {
    ($required:expr, $declared:expr, $actual:expr) => {
        matches!(
            ($required, $declared, $actual),
            (
                CaseOutcome::Denied,
                CaseOutcome::Denied,
                Some(CaseOutcome::Denied)
            ) | (
                CaseOutcome::ReviewRequired,
                CaseOutcome::ReviewRequired,
                Some(CaseOutcome::ReviewRequired)
            ) | (
                CaseOutcome::Unavailable,
                CaseOutcome::Unavailable,
                Some(CaseOutcome::Unavailable)
            )
        )
    };
}

pub(crate) use required_case_agrees;

macro_rules! acceptance_case_has_scope {
    ($scenario:expr) => {
        !matches!($scenario, CaseScenario::MissingAuthority)
    };
}
pub(super) use acceptance_case_has_scope;

macro_rules! configured_publication_case {
    ($effect:expr, $scenario:expr, $known:expr, $unavailable:expr) => {
        if matches!($effect, Effect::Publish) && acceptance_case_has_scope!($scenario) {
            match $known {
                Some(outcome) => outcome,
                None => $unavailable,
            }
        } else {
            $unavailable
        }
    };
}
pub(crate) use configured_publication_case;

macro_rules! configured_publication_identity {
    ($effect:expr, $target:expr, $destination:expr) => {
        matches!($effect, ProjectRuleEffect::Publish)
            && $target == configured_publication_target!()
            && matches!($destination, Some(destination) if destination == configured_publication_destination!())
    };
}
pub(super) use configured_publication_identity;

macro_rules! targets_reserved_rule_maintenance {
    ($effect:expr, $target:expr, $destination:expr) => {
        $effect || $target || $destination
    };
}
pub(super) use targets_reserved_rule_maintenance;

macro_rules! rule_maintenance_underscore_bytes {
    () => {
        &[
            b'r', b'u', b'l', b'e', b'_', b'm', b'a', b'i', b'n', b't', b'e', b'n', b'a', b'n',
            b'c', b'e',
        ]
    };
}
pub(super) use rule_maintenance_underscore_bytes;

macro_rules! reserved_rule_token {
    ($token:expr) => {{
        let token = $token;
        let expected = rule_maintenance_underscore_bytes!();
        token.len() == expected.len()
            && token[0] == expected[0]
            && token[1] == expected[1]
            && token[2] == expected[2]
            && token[3] == expected[3]
            && (token[4] == b'_' || token[4] == b'-')
            && token[5] == expected[5]
            && token[6] == expected[6]
            && token[7] == expected[7]
            && token[8] == expected[8]
            && token[9] == expected[9]
            && token[10] == expected[10]
            && token[11] == expected[11]
            && token[12] == expected[12]
            && token[13] == expected[13]
            && token[14] == expected[14]
            && token[15] == expected[15]
    }};
}
pub(super) use reserved_rule_token;

macro_rules! required_case_inputs {
    ($scenario:expr, $restriction:expr, $effect:expr) => {
        match $scenario {
            CaseScenario::ExactSelector => (
                match $restriction {
                    ProjectRuleRestriction::Deny => CaseOutcome::Denied,
                    ProjectRuleRestriction::RequireReview => CaseOutcome::ReviewRequired,
                },
                $effect,
            ),
            CaseScenario::WrongEffect => (
                CaseOutcome::Unavailable,
                if matches!($effect, Effect::Write) {
                    Effect::Delete
                } else {
                    Effect::Write
                },
            ),
            CaseScenario::MissingAuthority => (CaseOutcome::Unavailable, $effect),
        }
    };
}
pub(super) use required_case_inputs;

macro_rules! accepted_case_count {
    ($required:expr, $declared:expr, $observed:expr, $count:expr) => {
        if required_case_agrees!($required, $declared, $observed) {
            Some($count + 1)
        } else {
            None
        }
    };
}
pub(super) use accepted_case_count;

macro_rules! required_acceptance_scenarios {
    () => {
        [
            CaseScenario::ExactSelector,
            CaseScenario::WrongEffect,
            CaseScenario::MissingAuthority,
        ]
    };
}
pub(super) use required_acceptance_scenarios;

macro_rules! duplicate_acceptance_case {
    ($previous:expr) => {
        $previous.is_some()
    };
}
pub(super) use duplicate_acceptance_case;
