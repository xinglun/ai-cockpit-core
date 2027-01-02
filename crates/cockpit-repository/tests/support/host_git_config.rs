use std::process::Command;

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
