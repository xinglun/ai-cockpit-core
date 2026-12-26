use std::process::Command;

/// Runs `test` in `child`, a command for this test binary that reads no system
/// or global Git configuration. Repository proofs refuse any configured Git
/// filter, and hosted runners and developer machines commonly configure Git LFS.
/// A test cannot safely change its own process environment.
///
/// Returns `false` inside that child, so the caller goes on to run the case.
pub fn ran_without_host_git_config(mut child: Command, test: &str) -> bool {
    const ISOLATED: &str = "COCKPIT_TEST_WITHOUT_HOST_GIT_CONFIG";
    if std::env::var_os(ISOLATED).is_some() {
        return false;
    }
    let output = child
        .args(["--exact", test])
        .env(ISOLATED, "1")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .output()
        .expect("run the case without host Git configuration");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.lines().any(|line| line == "running 1 test"),
        "{test}: {}\n{stdout}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    true
}
