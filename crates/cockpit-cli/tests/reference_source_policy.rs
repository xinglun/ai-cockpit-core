use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use tempfile::TempDir;

fn binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_ai-cockpit"))
}

fn git(root: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(arguments)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn fixture() -> (TempDir, PathBuf, String) {
    let temporary = tempfile::tempdir().unwrap();
    let repository = temporary.path().join("reference");
    fs::create_dir_all(&repository).unwrap();
    let initialized = Command::new("git")
        .args(["init", "-q"])
        .arg(&repository)
        .status()
        .unwrap();
    assert!(initialized.success());
    git(&repository, &["config", "user.name", "Reference Fixture"]);
    git(
        &repository,
        &["config", "user.email", "reference@example.invalid"],
    );
    fs::write(repository.join("README.md"), "synthetic local fixture\n").unwrap();
    git(&repository, &["add", "README.md"]);
    git(&repository, &["commit", "-qm", "fixture"]);
    let commit = git(&repository, &["rev-parse", "HEAD"]);
    (temporary, repository, commit)
}

fn write_lock(path: &Path, commit: &str) {
    fs::write(
        path,
        format!(
            "schema = 1\nsource = \"local-git-checkout\"\npath_env = \"AI_COCKPIT_REFERENCE_ROOT\"\ncommit = \"{commit}\"\nnetwork_access = false\n"
        ),
    )
    .unwrap();
}

fn run(lock: &Path, reference: Option<&Path>) -> Output {
    let mut command = Command::new(binary());
    command
        .arg("__reference-source-policy")
        .arg("--lock")
        .arg(lock);
    if let Some(reference) = reference {
        command.arg("--reference").arg(reference);
    }
    command.env_remove("AI_COCKPIT_REFERENCE_ROOT");
    command.output().unwrap()
}

#[test]
fn normal_local_checkout_matches_reference_policy_output() {
    let (_temporary, repository, commit) = fixture();
    let lock = repository.parent().unwrap().join("reference-source.lock");
    write_lock(&lock, &commit);
    let output = run(&lock, Some(&repository));
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "{{\"commit\": \"{commit}\", \"networkAccess\": false, \"ok\": true, \"referenceChecked\": true, \"source\": \"local-git-checkout\"}}\n"
        )
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn configured_checkout_is_checked_and_missing_checkout_is_rejected() {
    let (_temporary, repository, commit) = fixture();
    let lock = repository.parent().unwrap().join("reference-source.lock");
    write_lock(&lock, &commit);
    let configured = Command::new(binary())
        .args(["__reference-source-policy", "--lock"])
        .arg(&lock)
        .env("AI_COCKPIT_REFERENCE_ROOT", &repository)
        .output()
        .unwrap();
    assert!(configured.status.success());
    assert!(String::from_utf8_lossy(&configured.stdout).contains("\"referenceChecked\": true"));
    let empty_configuration = Command::new(binary())
        .args(["__reference-source-policy", "--lock"])
        .arg(&lock)
        .env("AI_COCKPIT_REFERENCE_ROOT", "")
        .output()
        .unwrap();
    assert!(empty_configuration.status.success());
    assert!(
        String::from_utf8_lossy(&empty_configuration.stdout)
            .contains("\"referenceChecked\": false")
    );
    let missing = run(&lock, Some(&repository.join("missing")));
    assert_eq!(missing.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(missing.stderr).unwrap(),
        "ERROR: reference checkout does not exist\n"
    );
}

#[test]
fn dirty_and_foreign_checkouts_are_rejected() {
    let (_temporary, repository, commit) = fixture();
    let lock = repository.parent().unwrap().join("reference-source.lock");
    write_lock(&lock, &commit);
    fs::write(repository.join("README.md"), "dirty\n").unwrap();
    let dirty = run(&lock, Some(&repository));
    assert_eq!(dirty.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(dirty.stderr).unwrap(),
        "ERROR: reference checkout is not clean\n"
    );
    let clean = Command::new("git")
        .arg("-C")
        .arg(&repository)
        .args(["checkout", "--", "README.md"])
        .status()
        .unwrap();
    assert!(clean.success());
    write_lock(&lock, &"f".repeat(40));
    let foreign = run(&lock, Some(&repository));
    assert_eq!(foreign.status.code(), Some(1));
    assert_eq!(
        String::from_utf8(foreign.stderr).unwrap(),
        "ERROR: reference checkout HEAD does not match the locked commit\n"
    );
}

#[test]
fn malformed_locks_preserve_fail_closed_policy_diagnostics() {
    let (temporary, _repository, commit) = fixture();
    let lock = temporary.path().join("reference-source.lock");
    write_lock(&lock, &commit);
    let mut cases = vec![
        ("invalid line\n", "lock line 1 is not key=value"),
        (
            "schema = 1\nsource = local-git-checkout\npath_env = \"AI_COCKPIT_REFERENCE_ROOT\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\"\nnetwork_access = false\n",
            "lock line 2 has an unsupported value",
        ),
        (
            "schema = 2\n",
            "reference source lock is missing: commit, network_access, path_env, source",
        ),
        (
            "schema = 2\nsource = \"local-git-checkout\"\npath_env = \"AI_COCKPIT_REFERENCE_ROOT\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\"\nnetwork_access = false\n",
            "reference source lock schema must be 1",
        ),
        (
            "schema = 1\nsource = \"local-git-checkout\"\npath_env = \"invalid\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\"\nnetwork_access = false\n",
            "reference source path_env must be an uppercase environment name",
        ),
        (
            "schema = 1\nsource = \"local-git-checkout\"\npath_env = \"AI_COCKPIT_REFERENCE_ROOT\"\ncommit = \"0123456789ABCDEF0123456789ABCDEF01234567\"\nnetwork_access = false\n",
            "reference source commit must be a 40-character lowercase SHA",
        ),
        (
            "schema = 1\nsource = \"local-git-checkout\"\npath_env = \"AI_COCKPIT_REFERENCE_ROOT\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\"\nnetwork_access = true\n",
            "reference source network_access must be false",
        ),
        (
            "schema = 1\nsource = \"remote\"\npath_env = \"AI_COCKPIT_REFERENCE_ROOT\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\"\nnetwork_access = false\n",
            "reference source must be local-git-checkout",
        ),
    ];
    cases.push(("schema = 1\nsource = \"local-git-checkout\"\npath_env = \"AI_COCKPIT_REFERENCE_ROOT\"\ncommit = \"0123456789abcdef0123456789abcdef01234567\"\nnetwork_access = false\nnetwork_access = false\n", "reference source lock repeats network_access"));
    for (contents, diagnostic) in cases {
        fs::write(&lock, contents).unwrap();
        let output = run(&lock, None);
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            format!("ERROR: {diagnostic}\n")
        );
    }
}

#[test]
fn regression_command_preserves_existing_entry_output_and_exit_contract() {
    let output = Command::new(binary())
        .arg("__reference-source-policy-regression")
        .output()
        .unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<_> = stdout.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("{\"commit\": \""));
    assert!(lines[0].ends_with("\"source\": \"local-git-checkout\"}"));
    assert_eq!(
        lines[1],
        "local-only source policy helper validated against a synthetic fixture; no external source is configured"
    );
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        "ERROR: reference checkout does not exist\nERROR: reference checkout is not clean\n"
    );
}
