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
