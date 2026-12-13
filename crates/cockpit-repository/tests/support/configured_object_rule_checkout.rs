use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn git(root: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(root)
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}: {:?}", out.stderr);
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

pub fn prepare_configured_object_rule_checkout(root: &Path) -> PathBuf {
    git(root, &["init", "-q"]);
    if git(root, &["branch", "--show-current"]).is_empty() {
        git(root, &["symbolic-ref", "HEAD", "refs/heads/policy-fixture"]);
    }
    git(
        root,
        &["commit", "--allow-empty", "-qm", "synthetic policy fixture"],
    );
    let branch = git(root, &["branch", "--show-current"]);
    const RECEIVER_OPERAND: &str = ".git/configured-object-rule-fixture.git";
    git(
        root,
        &["clone", "--bare", "--no-local", "-q", ".", RECEIVER_OPERAND],
    );
    let remote = root
        .canonicalize()
        .unwrap()
        .join(".git")
        .join("configured-object-rule-fixture.git");
    assert_eq!(remote.canonicalize().unwrap(), remote);
    let destination = remote.to_str().unwrap();
    git(
        root,
        &["remote", "add", "cockpit-policy-fixture", destination],
    );
    assert_eq!(
        git(root, &["remote", "get-url", "cockpit-policy-fixture"]),
        destination
    );
    assert_eq!(
        git(
            root,
            &["remote", "get-url", "--push", "cockpit-policy-fixture"]
        ),
        destination
    );
    git(root, &["fetch", "-q", "cockpit-policy-fixture", &branch]);
    cockpit_repository::attach_with_development_base(
        root,
        &cockpit_protocol::DevelopmentBaseSelection {
            remote: "cockpit-policy-fixture".into(),
            branch,
        },
    )
    .unwrap();
    remote
}
