use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{SystemTime, UNIX_EPOCH},
};

struct Fixture {
    root: PathBuf,
    source: PathBuf,
    head: String,
}

fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!(
            "cockpit-release-branch-input-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let source = root.join("source");
        let remote = root.join("remote.git");
        fs::create_dir_all(&source).unwrap();
        fs::create_dir_all(&remote).unwrap();
        git(&remote, &["init", "--bare", "--quiet", "--template="]);
        git(&source, &["init", "--quiet", "--template="]);
        git(
            &source,
            &[
                "-c",
                "user.name=fixture",
                "-c",
                "user.email=fixture@example.invalid",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-m",
                "anchor",
            ],
        );
        git(&source, &["branch", "-M", "release/v2.0.1"]);
        git(
            &source,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        git(
            &source,
            &["push", "origin", "HEAD:refs/heads/release/v2.0.1"],
        );
        let head = git(&source, &["rev-parse", "HEAD"]);
        Self { root, source, head }
    }

    fn run(&self, branch_mode: &str, reference: &str) -> Output {
        Command::new(env!("CARGO_BIN_EXE_cockpit-repository-prechecks"))
            .current_dir(&self.source)
            .arg("release-input")
            .env("GITHUB_SHA", &self.head)
            .env("GITHUB_REF", reference)
            .env("GITHUB_RUN_ATTEMPT", "1")
            .env("EVENT_NAME", "workflow_dispatch")
            .env("INPUT_TO_TAG", "v2.0.1")
            .env("INPUT_FROM_TAG", "")
            .env("INPUT_SOURCE_ONLY_RELEASE_BRANCH", branch_mode)
            .env("INPUT_SOURCE_ONLY_PREVIEW", "false")
            .env("INPUT_SOURCE_ONLY_PULL_REQUEST", "5")
            .env("INPUT_SOURCE_ONLY_CI_RUN", "10")
            .env("PUBLISH_CANDIDATE", "true")
            .env("PUBLISH_EXISTING_TAG", "false")
            .env("STAGE_INTEL_CANDIDATE", "false")
            .env("STAGE_APPLE_SILICON_CANDIDATE", "false")
            .env("PUBLISH_INTEL_CANDIDATE", "false")
            .env("INPUT_POST_RELEASE_ACCEPTANCE", "false")
            .env("INPUT_CLOSE_ONLY", "false")
            .env("INPUT_HANDOFF_RUN_ID", "")
            .env("INPUT_REUSE_RUN_ID", "")
            .env("INPUT_REUSE_ACCEPTANCE_RUN_ID", "")
            .output()
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn release_branch_allows_planned_tag_without_weakening_legacy_publication() {
    let fixture = Fixture::new();
    let allowed = fixture.run("true", "refs/heads/release/v2.0.1");
    assert!(allowed.status.success(), "{allowed:?}");
    assert!(
        !fixture
            .run("false", "refs/heads/release/v2.0.1")
            .status
            .success()
    );
    assert!(!fixture.run("true", "refs/heads/main").status.success());
    git(
        &fixture.source,
        &[
            "-c",
            "user.name=fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "tag.gpgsign=false",
            "tag",
            "-a",
            "v2.0.1",
            "-m",
            "tag",
        ],
    );
    git(&fixture.source, &["push", "origin", "refs/tags/v2.0.1"]);
    let retired = fixture.run("false", "refs/heads/release/v2.0.1");
    assert!(!retired.status.success(), "{retired:?}");
    assert!(
        String::from_utf8_lossy(&retired.stderr)
            .contains("legacy clean-source publication is retired"),
        "{retired:?}"
    );
    assert!(
        fixture
            .run("true", "refs/heads/release/v2.0.1")
            .status
            .success()
    );
}
