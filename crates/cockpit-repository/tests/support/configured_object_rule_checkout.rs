#[path = "git_directory_operand.rs"]
mod directory_operand;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn git_in_bound_receiver(root: &Path, remote: &Path, args: &[&str]) -> String {
    let receiver = directory_operand::git_directory_operand(remote);
    let worktree = directory_operand::git_directory_operand(root);
    let mut exact = vec![
        "--git-dir",
        receiver.as_str(),
        "--work-tree",
        worktree.as_str(),
    ];
    let mut probe = exact.clone();
    probe.extend(["rev-parse", "--absolute-git-dir", "--show-toplevel"]);
    let observed = git(root, &probe);
    let mut lines = observed.lines();
    for expected in [remote, root] {
        assert_eq!(
            Path::new(lines.next().expect("Git directory observation"))
                .canonicalize()
                .unwrap(),
            expected.canonicalize().unwrap()
        );
    }
    assert!(lines.next().is_none());
    exact.extend_from_slice(args);
    git(root, &exact)
}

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
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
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
    assert_eq!(
        git_in_bound_receiver(root, &remote, &["rev-parse", "HEAD"]),
        git(&remote, &["rev-parse", "HEAD"])
    );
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
    let operand = format!("./{RECEIVER_OPERAND}");
    assert_eq!(root.join(&operand).canonicalize().unwrap(), remote);
    let source = format!("refs/heads/{branch}");
    let tracking = format!("refs/remotes/cockpit-policy-fixture/{branch}");
    let refspec = format!("+{source}:{tracking}");
    git(root, &["fetch", "-q", "--", &operand, &refspec]);
    assert_eq!(
        git(root, &["rev-parse", &tracking]),
        git(&remote, &["rev-parse", &source])
    );
    assert_eq!(
        git(
            root,
            &["remote", "get-url", "--all", "cockpit-policy-fixture"]
        ),
        destination
    );
    assert_eq!(
        git(
            root,
            &[
                "remote",
                "get-url",
                "--push",
                "--all",
                "cockpit-policy-fixture"
            ]
        ),
        destination
    );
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
