use std::{path::Path, process::Command};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn advertised_ref(repo: &Path, reference: &str) -> Option<String> {
    let output = git(repo, &["ls-remote", "origin", reference]);
    output.split_whitespace().next().map(str::to_owned)
}

#[test]
fn annotated_tag_binds_release_to_the_peeled_commit() {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    git(root, &["init", "-q", "source"]);
    let source = root.join("source");
    git(&source, &["config", "user.name", "AI Cockpit Release Test"]);
    git(
        &source,
        &["config", "user.email", "release-test@example.invalid"],
    );
    git(&source, &["commit", "--allow-empty", "-qm", "candidate"]);
    let candidate = git(&source, &["rev-parse", "HEAD"]);
    git(&source, &["tag", "-a", "v0.1.0", "-m", "v0.1.0"]);
    git(
        &source,
        &["commit", "--allow-empty", "-qm", "workflow execution head"],
    );
    let workflow_head = git(&source, &["rev-parse", "HEAD"]);
    assert_ne!(workflow_head, candidate);
    git(&source, &["tag", "v0.1.1", &candidate]);
    git(root, &["clone", "--bare", "-q", "source", "remote"]);
    git(&source, &["remote", "add", "origin", "../remote"]);

    let object = advertised_ref(&source, "refs/tags/v0.1.0").unwrap();
    assert_ne!(object, candidate);
    let peeled = advertised_ref(&source, "refs/tags/v0.1.0^{}").unwrap();
    assert_eq!(peeled, candidate);
    assert_ne!(peeled, workflow_head);

    assert_eq!(
        advertised_ref(&source, "refs/tags/v0.1.1").as_deref(),
        Some(candidate.as_str())
    );
    assert!(advertised_ref(&source, "refs/tags/v0.1.1^{}").is_none());
}
