//! Publication of an existing commit to one branch of a local bare remote.

use cockpit_git::{BranchPublish, BranchPublishRefusal, GitRepository};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

const REF: &str = "refs/heads/work";

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .expect("run git");
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

struct Fixture {
    _directory: tempfile::TempDir,
    source: PathBuf,
    remote: PathBuf,
    url: String,
}

fn fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let base = directory.path().canonicalize().unwrap();
    let source = base.join("source");
    let remote = base.join("remote.git");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "-q", "--bare"]);
    git(&source, &["init", "-q", "-b", "work"]);
    git(&source, &["config", "user.name", "Test"]);
    git(&source, &["config", "user.email", "test@example.invalid"]);
    let url = remote.to_str().unwrap().to_owned();
    git(&source, &["remote", "add", "origin", &url]);
    Fixture {
        _directory: directory,
        source,
        remote,
        url,
    }
}

fn commit(root: &Path, content: &str) -> String {
    std::fs::write(root.join("file"), content).unwrap();
    git(root, &["add", "file"]);
    git(root, &["commit", "-q", "-m", content]);
    git(root, &["rev-parse", "HEAD"])
}

fn publish(fixture: &Fixture, commit: &str, current: bool) -> BranchPublish {
    GitRepository::discover(&fixture.source)
        .unwrap()
        .publish_committed_branch_once("origin", &fixture.url, REF, commit, || current)
}

fn remote_tip(fixture: &Fixture) -> Option<String> {
    let tip = git(
        &fixture.remote,
        &["for-each-ref", "--format=%(objectname)", REF],
    );
    (!tip.is_empty()).then_some(tip)
}

#[test]
fn a_new_branch_and_a_fast_forward_are_each_sent_once() {
    let fixture = fixture();
    let first = commit(&fixture.source, "first");
    assert_eq!(publish(&fixture, &first, true), BranchPublish::Confirmed);
    assert_eq!(remote_tip(&fixture).as_deref(), Some(first.as_str()));
    assert_eq!(
        publish(&fixture, &first, true),
        BranchPublish::AlreadyAtCommit
    );
    let second = commit(&fixture.source, "second");
    assert_eq!(publish(&fixture, &second, true), BranchPublish::Confirmed);
    assert_eq!(remote_tip(&fixture).as_deref(), Some(second.as_str()));
}

#[test]
fn lost_authority_and_rewritten_history_send_nothing() {
    let fixture = fixture();
    let first = commit(&fixture.source, "first");
    assert_eq!(
        publish(&fixture, &first, false),
        BranchPublish::Refused(BranchPublishRefusal::AuthorityChanged)
    );
    assert_eq!(remote_tip(&fixture), None);
    assert_eq!(publish(&fixture, &first, true), BranchPublish::Confirmed);
    git(
        &fixture.source,
        &["commit", "-q", "--amend", "-m", "rewritten"],
    );
    let rewritten = git(&fixture.source, &["rev-parse", "HEAD"]);
    assert_eq!(
        publish(&fixture, &rewritten, true),
        BranchPublish::Refused(BranchPublishRefusal::NotFastForward)
    );
    assert_eq!(remote_tip(&fixture).as_deref(), Some(first.as_str()));
}

#[test]
fn a_remote_that_moves_before_the_send_keeps_its_own_tip() {
    let fixture = fixture();
    let first = commit(&fixture.source, "first");
    assert_eq!(publish(&fixture, &first, true), BranchPublish::Confirmed);
    let second = commit(&fixture.source, "second");
    let tree = git(&fixture.source, &["rev-parse", "HEAD^{tree}"]);
    let other = git(
        &fixture.source,
        &["commit-tree", &tree, "-p", &first, "-m", "other"],
    );
    let result = GitRepository::discover(&fixture.source)
        .unwrap()
        .publish_committed_branch_once("origin", &fixture.url, REF, &second, || {
            git(
                &fixture.source,
                &["push", "-q", "origin", &format!("{other}:{REF}")],
            );
            true
        });
    assert_eq!(result, BranchPublish::Unconfirmed);
    assert_eq!(remote_tip(&fixture).as_deref(), Some(other.as_str()));
}

#[test]
fn a_changed_target_sends_nothing() {
    let fixture = fixture();
    let first = commit(&fixture.source, "first");
    git(
        &fixture.source,
        &["config", "remote.origin.pushurl", "/nonexistent-target"],
    );
    assert_eq!(
        publish(&fixture, &first, true),
        BranchPublish::Refused(BranchPublishRefusal::TargetChanged)
    );
    assert_eq!(remote_tip(&fixture), None);
}

#[cfg(unix)]
#[test]
fn source_hooks_do_not_take_part_in_the_send() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = fixture();
    let first = commit(&fixture.source, "first");
    let marker = fixture.source.join("hook-ran");
    let hook = fixture.source.join(".git/hooks/pre-push");
    std::fs::create_dir_all(hook.parent().unwrap()).unwrap();
    std::fs::write(&hook, format!("#!/bin/sh\ntouch '{}'\n", marker.display())).unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(publish(&fixture, &first, true), BranchPublish::Confirmed);
    assert!(!marker.exists());
}
