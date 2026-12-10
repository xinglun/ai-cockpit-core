const WORKFLOW: &str = include_str!("../../../../.github/workflows/release.yml");

#[test]
fn native_candidate_workflow_delegates_each_multicommand_step_to_rust() {
    let staged = WORKFLOW
        .split_once("\n  staged_intel_candidate:\n")
        .expect("native staging job")
        .1
        .split_once("\n  attest_intel_candidate:\n")
        .expect("following attestation job")
        .0;
    for (title, mode) in [
        (
            "Build and package the verified macOS source",
            "scoped-macos-build",
        ),
        (
            "Stage and inspect the digest-bound macOS distribution",
            "scoped-macos-stage",
        ),
        (
            "Run native macOS staged install and N-1 acceptance",
            "scoped-macos-staged-acceptance",
        ),
    ] {
        let body = staged
            .split_once(title)
            .expect("native step retained")
            .1
            .split("\n      - ")
            .next()
            .unwrap();
        assert!(
            body.lines()
                .any(|line| line.contains("cockpit-ci-release-close")
                    && line.trim_end_matches('\'').ends_with(mode)),
            "{title} must route through the previously compiled immutable driver"
        );
        assert!(
            !body.contains("run: |"),
            "{title} still contains an inline script"
        );
    }
}

#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
#[test]
fn scoped_driver_runs_only_for_the_native_runner_and_exact_git_source() {
    use serde_json::json;
    use std::{env, fs, os::unix::fs::symlink, process::Command};

    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let source = root.join("release-source");
    let tools = root.join("target/release");
    let programs = root.join("bin");
    for directory in [&source, &tools, &programs, &root.join("scoped-plan")] {
        fs::create_dir_all(directory).unwrap();
    }
    for candidate in [
        tools.join("cockpit-release"),
        tools.join("ai-cockpit"),
        programs.join("cargo"),
    ] {
        symlink("/usr/bin/true", candidate).unwrap();
    }
    let git = |arguments: &[&str]| {
        let output = Command::new("git")
            .current_dir(&source)
            .args(arguments)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    git(&["init", "-q"]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "fixture",
        "--allow-empty",
    ]);
    let commit = git(&["rev-parse", "HEAD"]).trim().to_owned();
    let path = env::join_paths(
        [programs]
            .into_iter()
            .chain(env::split_paths(&env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let run = |operation: &str, target: &str, revision: &str| {
        fs::write(
            root.join("scoped-plan/release-input-preflight.json"),
            serde_json::to_vec(&json!({
                "planDigest": "fixture-plan",
                "plan": {
                    "request": {
                        "sourceRevision": revision, "publishTarget": target,
                        "publishSelectedPlatform": false, "fromTag": "v1.0.0", "tag": "v1.0.1",
                    },
                    "allowedStages": ["resolve", "preflight", "build", "candidate_acceptance"],
                },
            }))
            .unwrap(),
        )
        .unwrap();
        Command::new(env!("CARGO_BIN_EXE_cockpit-ci-release-close"))
            .current_dir(root)
            .arg(operation)
            .env("PATH", &path)
            .env("RUNNER_TEMP", root)
            .env("RELEASE_PLAN_DIGEST", "fixture-plan")
            .env("RELEASE_SOURCE_REVISION", revision)
            .env("RELEASE_ACCEPTANCE_TARGET", target)
            .env("ALLOWS_SELECTED_PUBLISH", "false")
            .env("GITHUB_REPOSITORY", "fixture/project")
            .env("FROM_TAG", "v1.0.0")
            .env("TO_TAG", "v1.0.1")
            .output()
            .unwrap()
    };
    for operation in [
        "scoped-macos-build",
        "scoped-macos-stage",
        "scoped-macos-staged-acceptance",
    ] {
        let output = run(operation, "x86_64-apple-darwin", &commit);
        assert!(output.status.success(), "{output:?}");
    }

    let foreign = run("scoped-macos-build", "aarch64-apple-darwin", &commit);
    assert!(!foreign.status.success(), "{foreign:?}");
    assert!(String::from_utf8_lossy(&foreign.stderr).contains("requires native Darwin arm64"));

    let stale = run("scoped-macos-stage", "x86_64-apple-darwin", &"f".repeat(40));
    assert!(!stale.status.success(), "{stale:?}");
    assert!(
        String::from_utf8_lossy(&stale.stderr)
            .contains("checkout differs from the ReleasePlan source")
    );
}
