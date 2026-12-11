use serde_json::Value;
use std::path::Path;
use std::process::Command;

pub(super) fn archive_and_check(binary: &str, repo: &Path) -> Value {
    let output = Command::new(binary)
        .args(["archive", "--id", "WI-LOCAL-LIFECYCLE", "--repo"])
        .arg(repo)
        .env_remove("AI_COCKPIT_LANGUAGE")
        .env_remove("LC_ALL")
        .env_remove("LANGUAGE")
        .env("LANG", "en_US.UTF-8")
        .output()
        .unwrap();
    let handoff = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{handoff}");
    assert!(handoff.contains("Unrelated work can continue"), "{handoff}");
    assert!(
        !handoff.contains("do not start another Work Item"),
        "{handoff}"
    );
    serde_json::from_slice(&output.stdout).unwrap()
}
