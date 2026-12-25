mod rule;

use rule::{
    effect_protection, host_assurance, host_project_rules_enabled, project_rule_enablement,
    protected_commit_check, strong_path,
};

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
        host_project_rules_enabled!(self)
    }

    const fn assurance(self) -> Assurance {
        host_assurance!(self)
    }
}

impl Effect {
    pub const fn assess(self, evidence: HostEvidence) -> Protection {
        let (assurance, action) = effect_protection!(self, evidence.assurance());
        Protection::new(assurance, action)
    }
}
