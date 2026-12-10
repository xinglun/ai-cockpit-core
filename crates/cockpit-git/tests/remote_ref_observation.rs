use cockpit_git::{GitRepository, RemoteBranchObservation, RemoteBranchUnknown};
use std::path::Path;
use std::process::Command;

fn git(root: &Path, args: &[&str]) -> String {
    let command = Command::new("git")
        .current_dir(root)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args(args)
        .output()
        .expect("launch fixture Git");
    assert!(command.status.success(), "{args:?}: {:?}", command.stderr);
    String::from_utf8(command.stdout).unwrap().trim().into()
}

#[test]
fn only_an_exact_live_branch_can_be_observed_even_with_stale_tracking_refs() {
    let temp = tempfile::tempdir().unwrap();
    let fixture_dir: &::std::path::Path = temp.path();
    let root = fixture_dir.join("checkout");
    let remote = fixture_dir.join("remote.git");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&remote).unwrap();
    git(&root, &["init", "-q", "-b", "develop"]);
    git(&remote, &["init", "-q", "--bare", "-b", "develop"]);
    git(
        &root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "initial",
        ],
    );
    let oid = git(&root, &["rev-parse", "HEAD"]);
    let endpoint = remote.to_str().unwrap();
    git(&root, &["remote", "add", "team-host", endpoint]);
    git(
        &root,
        &[
            "push",
            "team-host",
            "HEAD:refs/heads/topic/old",
            "HEAD:refs/heads/topic/old-neighbor",
        ],
    );
    git(
        &root,
        &["update-ref", "refs/remotes/team-host/topic/old", &oid],
    );
    let root = root.canonicalize().unwrap();
    let repo = GitRepository::discover(&root).unwrap();
    assert_eq!(
        repo.observe_bound_remote_branch("team-host", endpoint, "refs/heads/topic/old"),
        RemoteBranchObservation::Present { oid: oid.clone() }
    );
    git(
        &remote,
        &["config", "uploadpack.hideRefs", "refs/heads/topic/old"],
    );
    assert_eq!(
        repo.observe_bound_remote_branch("team-host", endpoint, "refs/heads/topic/old"),
        RemoteBranchObservation::NotAdvertised
    );
    assert_eq!(git(&remote, &["rev-parse", "refs/heads/topic/old"]), oid);
    git(&remote, &["config", "--unset", "uploadpack.hideRefs"]);
    git(&remote, &["update-ref", "-d", "refs/heads/topic/old", &oid]);
    assert_eq!(
        git(&root, &["rev-parse", "refs/remotes/team-host/topic/old"]),
        oid
    );
    assert_eq!(
        repo.observe_bound_remote_branch("team-host", endpoint, "refs/heads/topic/old"),
        RemoteBranchObservation::NotAdvertised
    );
    assert_eq!(
        repo.observe_bound_remote_branch("team-host", endpoint, "refs/heads/topic/old-neighbor"),
        RemoteBranchObservation::Present { oid }
    );
}

#[test]
fn invalid_target_drift_and_unreachable_transport_are_not_absence() {
    let temp = tempfile::tempdir().unwrap();
    git(temp.path(), &["init", "-q", "-b", "develop"]);
    let root: ::std::path::PathBuf = temp.path().canonicalize().unwrap();
    let unavailable = root.join("unavailable.git");
    let endpoint = unavailable.to_str().unwrap();
    git(&root, &["remote", "add", "source-forge", endpoint]);
    let repo = GitRepository::discover(&root).unwrap();
    assert_eq!(
        repo.observe_bound_remote_branch("source-forge", endpoint, "refs/tags/keep"),
        RemoteBranchObservation::Unknown(RemoteBranchUnknown::InvalidBranch)
    );
    assert_eq!(
        repo.observe_bound_remote_branch("source-forge", "wrong-binding", "refs/heads/topic"),
        RemoteBranchObservation::Unknown(RemoteBranchUnknown::RemoteBindingChanged)
    );
    assert_eq!(
        repo.observe_bound_remote_branch("source-forge", endpoint, "refs/heads/topic"),
        RemoteBranchObservation::Unknown(RemoteBranchUnknown::Transport)
    );
    git(
        &root,
        &["config", "--add", "remote.source-forge.url", "other"],
    );
    assert_eq!(
        repo.observe_bound_remote_branch("source-forge", endpoint, "refs/heads/topic"),
        RemoteBranchObservation::Unknown(RemoteBranchUnknown::RemoteBindingChanged)
    );
}
