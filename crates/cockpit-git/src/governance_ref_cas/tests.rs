use super::{
    GOVERNANCE_AUTHORITY_REF, GOVERNANCE_RULE_REF, GovernanceRefUpdate,
    compare_and_update_governance_refs,
};
use std::{path::Path, process::Command};

fn git(repo: &Path, args: &[&str]) -> String {
    let result = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env(
            "GIT_CONFIG_GLOBAL",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .output()
        .expect("git starts");
    assert!(result.status.success(), "{args:?}: {:?}", result.stderr);
    String::from_utf8(result.stdout).unwrap().trim().to_owned()
}

fn repo() -> (tempfile::TempDir, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "--bare", "-q"]);
    let tree = git(root, &["mktree"]);
    let commit = |message| {
        git(
            root,
            &[
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgSign=false",
                "commit-tree",
                &tree,
                "-m",
                message,
            ],
        )
    };
    let first = commit("first");
    let second = commit("second");
    git(root, &["update-ref", GOVERNANCE_AUTHORITY_REF, &first]);
    (dir, first, second)
}

#[test]
fn authority_and_rules_are_checked_in_the_same_git_ref_transaction() {
    let (dir, first, second) = repo();
    let root = dir.path();
    assert_eq!(
        compare_and_update_governance_refs(root, &first, None, &first).unwrap(),
        GovernanceRefUpdate::Acknowledged
    );
    assert_eq!(git(root, &["rev-parse", GOVERNANCE_RULE_REF]), first);
    git(
        root,
        &["update-ref", GOVERNANCE_AUTHORITY_REF, &second, &first],
    );
    assert_eq!(
        compare_and_update_governance_refs(root, &first, Some(&first), &second).unwrap(),
        GovernanceRefUpdate::Unconfirmed
    );
    assert_eq!(git(root, &["rev-parse", GOVERNANCE_RULE_REF]), first);
    assert_eq!(
        compare_and_update_governance_refs(root, &second, Some(&second), &second).unwrap(),
        GovernanceRefUpdate::Unconfirmed
    );
    assert_eq!(git(root, &["rev-parse", GOVERNANCE_RULE_REF]), first);
    assert_eq!(
        compare_and_update_governance_refs(root, &second, Some(&first), &second).unwrap(),
        GovernanceRefUpdate::Acknowledged
    );
    assert_eq!(git(root, &["rev-parse", GOVERNANCE_RULE_REF]), second);
}

#[test]
fn start_without_a_parent_cannot_overwrite_an_existing_rule_ref() {
    let (dir, first, second) = repo();
    let root = dir.path();
    git(root, &["update-ref", GOVERNANCE_RULE_REF, &first]);
    assert_eq!(
        compare_and_update_governance_refs(root, &first, None, &second).unwrap(),
        GovernanceRefUpdate::Unconfirmed
    );
    assert_eq!(git(root, &["rev-parse", GOVERNANCE_RULE_REF]), first);
}

#[test]
fn read_only_gate_and_invalid_oid_do_not_touch_rules() {
    let (dir, first, second) = repo();
    let root = dir.path();
    git(root, &["update-ref", GOVERNANCE_RULE_REF, &first]);
    let denied = crate::with_read_only_observation(|| {
        compare_and_update_governance_refs(root, &first, Some(&first), &second)
    });
    assert!(denied.is_err());
    assert!(compare_and_update_governance_refs(root, &first, Some(&first), "HEAD").is_err());
    assert_eq!(git(root, &["rev-parse", GOVERNANCE_RULE_REF]), first);
}

#[test]
fn symbolic_refs_are_not_admitted_as_protected_storage() {
    let (dir, first, second) = repo();
    let root = dir.path();
    let foreign = "refs/ai-cockpit/fixture/other";
    git(root, &["update-ref", foreign, &first]);
    git(root, &["symbolic-ref", GOVERNANCE_AUTHORITY_REF, foreign]);
    assert_eq!(
        compare_and_update_governance_refs(root, &first, None, &second).unwrap(),
        GovernanceRefUpdate::Unconfirmed
    );
    assert_eq!(git(root, &["rev-parse", foreign]), first);
    assert_eq!(
        git(root, &["symbolic-ref", GOVERNANCE_AUTHORITY_REF]),
        foreign
    );
}

#[path = "prepared_fence.rs"]
mod prepared_fence;
