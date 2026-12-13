mod rule;

use rule::{project_rule_enablement, protected_commit_check, strong_path};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Effect {
    Independent,
    ReadProtected,
    Write,
    Export,
    Publish,
    Delete,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutionPath {
    Enforced,
    Audited,
    Unmanaged,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuleAuthority {
    BuiltIn,
    Enforced,
    Audited,
    Unverified,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostEvidence {
    Current {
        execution: ExecutionPath,
        rule_authority: RuleAuthority,
    },
    Unverified,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Assurance {
    Enforced,
    Detection,
    Unsupported,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GovernanceAction {
    ContinueIndependent,
    CheckAtCommit,
    PauseProtectedAction,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Protection {
    assurance: Assurance,
    action: GovernanceAction,
}

impl Protection {
    pub const fn new(assurance: Assurance, action: GovernanceAction) -> Self {
        Self { assurance, action }
    }

    pub const fn assurance(self) -> Assurance {
        self.assurance
    }

    pub const fn action(self) -> GovernanceAction {
        self.action
    }
}

impl HostEvidence {
    pub const fn can_enable_project_rules(self) -> bool {
        let Self::Current {
            execution,
            rule_authority,
        } = self
        else {
            return false;
        };
        project_rule_enablement!(strong_path!(
            matches!(execution, ExecutionPath::Enforced),
            matches!(rule_authority, RuleAuthority::Enforced)
        ))
    }

    const fn assurance(self) -> Assurance {
        let Self::Current {
            execution,
            rule_authority,
        } = self
        else {
            return Assurance::Unsupported;
        };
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

impl Effect {
    pub const fn assess(self, evidence: HostEvidence) -> Protection {
        let recognized_protected = matches!(
            self,
            Self::ReadProtected | Self::Write | Self::Export | Self::Publish | Self::Delete
        );
        let assurance = match self {
            Self::Unknown => Assurance::Unsupported,
            _ => evidence.assurance(),
        };
        let strong = matches!(assurance, Assurance::Enforced);
        let action = if matches!(self, Self::Independent) {
            GovernanceAction::ContinueIndependent
        } else if protected_commit_check!(recognized_protected, strong) {
            GovernanceAction::CheckAtCommit
        } else {
            GovernanceAction::PauseProtectedAction
        };
        Protection::new(assurance, action)
    }
}
