macro_rules! strong_path {
    ($execution_enforced:expr, $policy_trusted:expr) => {
        ($execution_enforced) && ($policy_trusted)
    };
}

macro_rules! protected_commit_check {
    ($recognized:expr, $strong:expr) => {
        ($recognized) && ($strong)
    };
}

macro_rules! project_rule_enablement {
    ($trusted_project_write:expr) => {
        $trusted_project_write
    };
}

pub(crate) use {project_rule_enablement, protected_commit_check, strong_path};

macro_rules! host_assurance {
    ($host:expr) => {
        match $host {
            HostEvidence::Unverified => Assurance::Unsupported,
            HostEvidence::Current {
                execution,
                rule_authority,
            } => {
                let execution_enforced = matches!(execution, ExecutionPath::Enforced);
                let policy_trusted = matches!(
                    rule_authority,
                    RuleAuthority::BuiltIn | RuleAuthority::Enforced
                );
                if strong_path!(execution_enforced, policy_trusted) {
                    Assurance::Enforced
                } else if matches!(execution, ExecutionPath::Audited)
                    || (execution_enforced && matches!(rule_authority, RuleAuthority::Audited))
                {
                    Assurance::Detection
                } else {
                    Assurance::Unsupported
                }
            }
        }
    };
}

macro_rules! host_project_rules_enabled {
    ($host:expr) => {
        match $host {
            HostEvidence::Unverified => false,
            HostEvidence::Current {
                execution,
                rule_authority,
            } => {
                project_rule_enablement!(strong_path!(
                    matches!(execution, ExecutionPath::Enforced),
                    matches!(rule_authority, RuleAuthority::Enforced)
                ))
            }
        }
    };
}

macro_rules! effect_protection {
    ($effect:expr, $host_assurance:expr) => {{
        let effect = $effect;
        let recognized_protected = matches!(
            effect,
            Effect::ReadProtected
                | Effect::Write
                | Effect::Export
                | Effect::Publish
                | Effect::Delete
        );
        let assurance = match effect {
            Effect::Unknown => Assurance::Unsupported,
            _ => $host_assurance,
        };
        let strong = matches!(assurance, Assurance::Enforced);
        let action = if matches!(effect, Effect::Independent) {
            GovernanceAction::ContinueIndependent
        } else if protected_commit_check!(recognized_protected, strong) {
            GovernanceAction::CheckAtCommit
        } else {
            GovernanceAction::PauseProtectedAction
        };
        (assurance, action)
    }};
}

pub(crate) use {effect_protection, host_assurance, host_project_rules_enabled};
