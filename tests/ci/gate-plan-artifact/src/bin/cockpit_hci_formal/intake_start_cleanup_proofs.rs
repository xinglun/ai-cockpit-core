use super::*;

pub(crate) const START_CLEANUP: ProofRegistration = ProofRegistration {
    path: "crates/cockpit-repository/tests/formal/start_cleanup_discovery.rs",
    positive: "start_cleanup_discovery::cleanup_schedule_decision",
    negative: "start_cleanup_discovery::a_prepared_start_can_schedule_before_checkpoint",
    assertion: "assert(scheduled || drafted)",
};
pub(crate) const START_CLEANUP_PRODUCERS: &[&str] = &[
    "crates/cockpit-repository/src/cleanup_recheck/page_visit_rule.rs",
    "crates/cockpit-git/src/lib.rs",
    "crates/cockpit-git/src/observation_budget_rule.rs",
    "crates/cockpit-git/src/bounded_process.rs",
    "crates/cockpit-repository/src/status_projection.rs",
    "crates/cockpit-repository/src/repository_facade/work_item_close.rs",
    "crates/cockpit-cli/src/dispatch/pre_clap_entry.rs",
    "crates/cockpit-cli/tests/cleanup_discovery_timeout.rs",
    "crates/cockpit-cli/tests/support/cleanup_deadline_git.rs",
    "crates/cockpit-repository/src/lifecycle/start_cleanup_rule.rs",
    "crates/cockpit-repository/src/lifecycle/start.rs",
    "crates/cockpit-repository/tests/archive_integrity.rs",
    "crates/cockpit-cli/src/main.rs",
    "crates/cockpit-cli/src/dispatch/command_execution.rs",
    "crates/cockpit-cli/src/dispatch/collaboration.rs",
    "crates/cockpit-mcp/src/lib.rs",
    "crates/cockpit-repository/src/cleanup_recheck.rs",
    "crates/cockpit-repository/src/cleanup_recheck/discovery.rs",
    "crates/cockpit-cli/tests/lifecycle.rs",
];
