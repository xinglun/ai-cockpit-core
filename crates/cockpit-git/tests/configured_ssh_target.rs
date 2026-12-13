#[path = "../../../tests/support/ssh_test_fixture_directory.rs"]
mod ssh_test_fixture_directory;
use ssh_test_fixture_directory::validated_platform_ssh_fixture;

use cockpit_git::{CanonicalSshTarget, GitRepository};
use std::{path::Path, process::Command};

const EXACT: &str = "ssh://git@forge.example/team/repo.git";

#[test]
fn only_literal_unambiguous_ssh_targets_parse() {
    for endpoint in [EXACT, "ssh://git@127.0.0.1:65432/synthetic/repo.git"] {
        assert_eq!(
            CanonicalSshTarget::parse(endpoint).unwrap().literal(),
            endpoint
        );
    }
    for bad in [
        "https://git@forge.example/team/repo.git",
        "git@forge.example:team/repo.git",
        "ssh://forge.example/team/repo.git",
        "ssh://git@alias/team/repo.git",
        "ssh://git@FORGE.example/team/repo.git",
        "ssh://git@forge.example.:2222/team/repo.git",
        "ssh://git@forge.example:22/team/repo.git",
        "ssh://git@forge.example:0222/team/repo.git",
        "ssh://git@forge.example:+222/team/repo.git",
        "ssh://git@forge.example:0/team/repo.git",
        "ssh://git@forge.example:65536/team/repo.git",
        "ssh://git@2130706433/team/repo.git",
        "ssh://git@0177.0.0.1/team/repo.git",
        "ssh://git@0x7f000001/team/repo.git",
        "ssh://-git@forge.example/team/repo.git",
        "ssh://git:secret@forge.example/team/repo.git",
        "ssh://git@forge.example/team/%72epo.git",
        "ssh://git@forge.example//team/repo.git",
        "ssh://git@forge.example/../repo.git",
        "ssh://git@forge.example/team/repo.git/",
        "ssh://git@forge.example/team/repo.git?x=y",
        "ssh://git@forge.example/team/repo.git#frag",
        "ssh://git@forge.example/~team/repo.git",
        "ssh://git@forge.example/team/repo''';command",
    ] {
        assert!(CanonicalSshTarget::parse(bad).is_none(), "{bad}");
    }
}

fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(root)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn ssh_scope_requires_matching_raw_and_resolved_fetch_and_push() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    git(root, &["init", "-q"]);
    git(root, &["remote", "add", "origin", EXACT]);
    let git_repo = GitRepository::discover(root).unwrap();
    let exact = CanonicalSshTarget::parse(EXACT).unwrap();
    assert!(git_repo.configured_ssh_target_matches("origin", &exact));
    git(root, &["config", "--add", "remote.origin.pushurl", EXACT]);
    assert!(git_repo.configured_ssh_target_matches("origin", &exact));
    git(root, &["config", "--add", "remote.origin.pushurl", EXACT]);
    assert!(!git_repo.configured_ssh_target_matches("origin", &exact));
    git(root, &["config", "--unset-all", "remote.origin.pushurl"]);
    git(
        root,
        &[
            "config",
            "remote.origin.pushurl",
            "ssh://git@other.example/team/repo.git",
        ],
    );
    assert!(!git_repo.configured_ssh_target_matches("origin", &exact));
    git(root, &["config", "--unset", "remote.origin.pushurl"]);
    git(
        root,
        &[
            "config",
            "url.ssh://git@other.example/.insteadOf",
            "ssh://git@forge.example/",
        ],
    );
    assert!(!git_repo.configured_ssh_target_matches("origin", &exact));
    let rewritten = CanonicalSshTarget::parse("ssh://git@other.example/team/repo.git").unwrap();
    assert!(!git_repo.configured_ssh_target_matches("origin", &rewritten));
}

#[test]
fn ssh_branch_read_refuses_mismatched_config_before_transport() {
    use cockpit_git::{RemoteBranchFile, RemoteBranchFileUnavailable, RemoteBranchUnknown};
    let fixture = tempfile::tempdir().unwrap();
    git(fixture.path(), &["init", "-q"]);
    git(
        fixture.path(),
        &[
            "remote",
            "add",
            "origin",
            "ssh://git@other.example/team/repo.git",
        ],
    );
    let repo = GitRepository::discover(fixture.path()).unwrap();
    let target = CanonicalSshTarget::parse(EXACT).unwrap();
    assert_eq!(
        repo.read_bound_configured_ssh_branch_file(
            "origin",
            &target,
            "refs/heads/main",
            ".ai/governance/rules.toml",
            1024,
        ),
        RemoteBranchFile::Unavailable(RemoteBranchFileUnavailable::Branch(
            RemoteBranchUnknown::RemoteBindingChanged,
        )),
    );
}

#[test]
#[ignore = "needs explicitly provisioned disposable loopback SSH fixture with its own host key"]
fn exact_ssh_fixture_reader() {
    use cockpit_git::RemoteBranchFile;
    let root = std::path::PathBuf::from(std::env::var_os("COCKPIT_SSH_FIXTURE_CHECKOUT").unwrap());
    let root = validated_platform_ssh_fixture(&root, "cockpit-v5-ssh-git.")
        .expect("SSH fixture must be an immediate, named, nonsymlink directory in the platform test temp directory");
    let url = std::env::var("COCKPIT_SSH_FIXTURE_URL").unwrap();
    let target = CanonicalSshTarget::parse(&url).unwrap();
    assert!(
        target
            .literal()
            .split_once('@')
            .unwrap()
            .1
            .starts_with("127.0.0.1:")
    );
    let expected = std::env::var("COCKPIT_SSH_FIXTURE_EXPECTED").unwrap();
    let repo = GitRepository::discover(root).unwrap();
    let observed = repo.read_bound_configured_ssh_branch_file(
        "origin",
        &target,
        "refs/heads/main",
        ".ai/governance/rules.toml",
        1024,
    );
    if expected == "wrong-host" {
        assert!(matches!(observed, RemoteBranchFile::Unavailable(_)));
    } else {
        assert_eq!(
            observed,
            RemoteBranchFile::Present {
                tip: expected,
                bytes: b"schema_version = 2\nrules = []\ncases = []\n".to_vec(),
            }
        );
    }
}

#[test]
#[ignore = "requires explicitly provisioned disposable loopback SSH receiving fixture"]
fn exact_ssh_fixture_sender() {
    use cockpit_git::{LocalOrdinaryGitSend, RemoteBranchFile};
    const RULE: &str = ".ai/governance/rules.toml";
    const REF: &str = "refs/heads/main";
    let root = std::path::PathBuf::from(std::env::var_os("COCKPIT_SSH_FIXTURE_CHECKOUT").unwrap());
    let root = validated_platform_ssh_fixture(&root, "cockpit-v5-ssh-git.")
        .expect("SSH fixture must be an immediate, named, nonsymlink directory in the platform test temp directory");
    let url = std::env::var("COCKPIT_SSH_FIXTURE_URL").unwrap();
    let target = CanonicalSshTarget::parse(&url).unwrap();
    assert!(
        target
            .literal()
            .split_once('@')
            .unwrap()
            .1
            .starts_with("127.0.0.1:")
    );
    let repo = GitRepository::discover(&root).unwrap();
    let candidate = b"schema_version = 2\nrules = []\ncases = []\n";
    std::fs::write(root.join(RULE), candidate).unwrap();
    git(&root, &["add", "--", RULE]);
    let staged = repo
        .read_exact_staged_regular_file(RULE, 1024)
        .unwrap()
        .unwrap();
    let isolated = repo
        .materialize_isolated_staged_regular_tree(RULE, 1024, &staged)
        .unwrap();
    let snapshot = isolated.materialize_execution_snapshot().unwrap();
    let reviewed = isolated
        .materialize_private_tested_revision(snapshot)
        .unwrap();
    git(
        &root,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "exact rule",
        ],
    );
    let revision = repo.topology().unwrap().head.unwrap();
    git(
        &root,
        &[
            "config",
            "remote.origin.pushurl",
            "ssh://git@other.example/team/refused.git",
        ],
    );
    let refused = reviewed.import_final_commit(&repo, &revision).unwrap();
    assert_eq!(
        refused.send_bound_configured_ssh_branch_once(&repo, "origin", &target, REF),
        LocalOrdinaryGitSend::Refused,
    );
    git(&root, &["config", "--unset", "remote.origin.pushurl"]);
    let imported = reviewed.import_final_commit(&repo, &revision).unwrap();
    assert_eq!(
        imported.send_bound_configured_ssh_branch_once(&repo, "origin", &target, REF),
        LocalOrdinaryGitSend::Confirmed,
    );
    assert_eq!(
        repo.read_bound_configured_ssh_branch_file("origin", &target, REF, RULE, 1024),
        RemoteBranchFile::Present {
            tip: revision.clone(),
            bytes: candidate.to_vec()
        },
    );
    let stale = reviewed.import_final_commit(&repo, &revision).unwrap();
    assert_eq!(
        stale.send_bound_configured_ssh_branch_once(&repo, "origin", &target, REF),
        LocalOrdinaryGitSend::Refused,
    );
}
