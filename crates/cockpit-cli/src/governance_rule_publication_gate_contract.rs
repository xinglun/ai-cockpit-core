pub(crate) const RULE_PUBLICATION_GATE: &str = "ci_hci_governance_rule_publication";
pub(crate) const RULE_PUBLICATION_COMMAND: &[&str] = &[
    "cargo",
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-repository",
    "--test",
    "rule_publication",
];
pub(crate) const RULE_PUBLICATION_NATIVE: &[&str] = &[
    "local_git_custody::one_state::restart_cases::signed_stale_epoch_after_reopen_is_denied_and_lost_reply_never_republishes",
];

pub(crate) const RULE_PUBLICATION_RECEIPT_FIELD: &str = "rulePublicationExecutedCases";
