use sha2::{Digest, Sha256};
use std::{env, fs, path::Path, process::Command};

fn git(repo: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(repo)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

#[test]
fn selector_binds_the_provider_pr_revisions_and_verified_runtime() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    fs::create_dir_all(repo.join("target")).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "Route fixture"]);
    git(
        &repo,
        &["config", "user.email", "route-fixture@example.invalid"],
    );
    git(&repo, &["commit", "--allow-empty", "-qm", "base"]);
    let base = git(&repo, &["rev-parse", "HEAD"]);
    git(&repo, &["commit", "--allow-empty", "-qm", "head"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let source = root.path().join("fixture_selector.rs");
    fs::write(&source, r##"fn main() {
        let args = std::env::args().skip(1).collect::<Vec<_>>();
        assert_eq!(args[0], "__resolve-work-item");
        assert_eq!(&args[3..7], ["--event", "pull_request", "--head", &std::env::var("EXPECTED_HEAD").unwrap()]);
        assert_eq!(&args[9..], ["--pr-head-ref", "work/fixture", "--pr-url", "https://example.invalid/pull/1"]);
        std::fs::write(&args[8], r#"{"selectionMethod":"ordinary_repository_route","workItemId":null,"baseRevision":null}"#).unwrap();
    }"##).unwrap();
    let runtime = root
        .path()
        .join(format!("selector{}", env::consts::EXE_SUFFIX));
    let built = Command::new("rustc")
        .arg(&source)
        .arg("-o")
        .arg(&runtime)
        .output()
        .unwrap();
    assert!(built.status.success(), "{built:?}");
    let digest = hex::encode(Sha256::digest(fs::read(&runtime).unwrap()));
    let output = root.path().join("github-output");
    fs::write(&output, b"").unwrap();
    let invoke = |digest: &str| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-ci-select-route"))
            .env("GITHUB_WORKSPACE", &repo)
            .env("EVENT_NAME", "pull_request")
            .env("PR_HEAD_SHA", &head)
            .env("PR_BASE_SHA", &base)
            .env("PR_HEAD_REF", "work/fixture")
            .env("PR_URL", "https://example.invalid/pull/1")
            .env("EXPECTED_HEAD", &head)
            .env("ROUTE_SELECTOR", &runtime)
            .env("ROUTE_RUNTIME_SHA256", digest)
            .env("GITHUB_OUTPUT", &output)
            .output()
            .unwrap()
    };
    let rejected = invoke(&"0".repeat(64));
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("selector digest does not match"));
    assert!(!repo.join("target/quality-selection.json").exists());
    let accepted = invoke(&digest);
    assert!(accepted.status.success(), "{accepted:?}");
    assert_eq!(
        fs::read_to_string(output).unwrap(),
        format!(
            "selection_method=ordinary_repository_route\nwork_item_id=\nbase_revision={base}\nhead_revision={head}\n"
        )
    );
}
