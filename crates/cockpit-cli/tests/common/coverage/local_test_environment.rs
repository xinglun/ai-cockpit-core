use std::process::Command;

pub fn isolate(command: &mut Command) -> &mut Command {
    for key in [
        "AI_COCKPIT_VERIFICATION_RECEIPT",
        "AI_COCKPIT_VERIFICATION_ORCHESTRATION",
        "AI_COCKPIT_RUNTIME_BIN",
        "AI_COCKPIT_VERIFICATION_REPOSITORY",
        "AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256",
        "AI_COCKPIT_GOVERNANCE_TESTED_REVISION",
    ] {
        command.env_remove(key);
    }
    for (key, _) in std::env::vars_os() {
        if key
            .to_str()
            .is_some_and(|name| name.starts_with("CARGO_TARGET_") && name.ends_with("_RUNNER"))
        {
            command.env_remove(key);
        }
    }
    command
}
