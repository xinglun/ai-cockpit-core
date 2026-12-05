use std::fs;

use cockpit_release::version_consistency::validate_source;

const SOURCE_VERSION_STEP: &str = "  source_quality:\n    steps:\n      - run: |\n          target/release/ai-cockpit __release-source-quality-preflight workspace-versions\n";
const PUBLIC_VERSION_STEP: &str = concat!(
    "  post_release_version_consistency:\n    steps:\n      - name: Verify public version\n",
    r#"        run: '"$RUNNER_TEMP/release-version-evidence-writer/release/cockpit-ci-release-close" verify-version'"#,
    "\n",
);

fn write_file(root: &std::path::Path, relative: &str, contents: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    write_file(
        root.path(),
        "Cargo.toml",
        "[workspace]\nmembers = [\"cli\"]\nresolver = \"2\"\n",
    );
    write_file(
        root.path(),
        "Cargo.lock",
        "version = 3\n\n[[package]]\nname = \"cockpit-cli\"\nversion = \"1.2.3\"\n",
    );
    write_file(
        root.path(),
        "cli/Cargo.toml",
        "[package]\nname = \"cockpit-cli\"\nversion = \"1.2.3\"\nedition = \"2021\"\n",
    );
    write_file(root.path(), "cli/src/lib.rs", "pub fn fixture() {}\n");
    for path in [
        "docs/release/distribution.md",
        "docs/release/distribution.ja.md",
        "docs/release/distribution.zh-CN.md",
    ] {
        write_file(
            root.path(),
            path,
            "Current installation baseline: v1.2.3\nai-cockpit-v1.2.3-x86_64-unknown-linux-gnu\n",
        );
    }
    for path in [
        "docs/architecture/release-distribution.md",
        "docs/architecture/release-distribution.ja.md",
        "docs/architecture/release-distribution.zh-CN.md",
    ] {
        write_file(
            root.path(),
            path,
            "Release baseline v1.2.3\nCurrent immutable public baseline: v1.2.3\n",
        );
    }
    for path in [
        "docs/architecture/versioning.md",
        "docs/architecture/versioning.ja.md",
        "docs/architecture/versioning.zh-CN.md",
    ] {
        write_file(root.path(), path, "The current version is 1.2.3.\n");
    }
    for path in [
        "docs/operations/README.md",
        "docs/operations/README.ja.md",
        "docs/operations/README.zh-CN.md",
    ] {
        write_file(
            root.path(),
            path,
            "Current operator target: x86_64-unknown-linux-gnu\n",
        );
    }
    write_file(
        root.path(),
        ".github/workflows/release.yml",
        &format!("jobs:\n{SOURCE_VERSION_STEP}{PUBLIC_VERSION_STEP}"),
    );
    root
}

fn candidate_fixture() -> tempfile::TempDir {
    let root = fixture();
    write_file(
        root.path(),
        "cli/Cargo.toml",
        "[package]\nname = \"cockpit-cli\"\nversion = \"1.2.4-rc.2\"\nedition = \"2021\"\n",
    );
    write_file(
        root.path(),
        "Cargo.lock",
        "version = 3\n\n[[package]]\nname = \"cockpit-cli\"\nversion = \"1.2.4-rc.2\"\n",
    );
    write_file(
        root.path(),
        "docs/release/candidate.json",
        "{\"schemaVersion\":1,\"channel\":\"prerelease\",\"candidateVersion\":\"1.2.4-rc.2\",\"stableBaselineVersion\":\"1.2.3\",\"target\":\"aarch64-apple-darwin\"}\n",
    );
    write_file(
        root.path(),
        "docs/reference/reference-comparison-metadata.json",
        "{\"workspaceCandidateVersion\":\"1.2.4-rc.2\"}\n",
    );
    for path in [
        "docs/architecture/versioning.md",
        "docs/architecture/versioning.ja.md",
        "docs/architecture/versioning.zh-CN.md",
    ] {
        write_file(
            root.path(),
            path,
            "Stable v1.2.3; candidate 1.2.4-rc.2 is prerelease.\n",
        );
    }
    root
}

#[test]
fn validates_candidate_without_promoting_it_to_stable_installation() {
    let root = candidate_fixture();
    let report = validate_source(root.path()).expect("strict prerelease candidate");
    assert_eq!(report.version, "1.2.4-rc.2");
    assert_eq!(report.tag, "v1.2.4-rc.2");
    assert_eq!(report.checked_document_count, 12);
}

#[test]
fn rejects_candidate_metadata_drift_and_stable_projection() {
    let root = candidate_fixture();
    write_file(
        root.path(),
        "docs/release/candidate.json",
        "{\"schemaVersion\":1,\"channel\":\"prerelease\",\"candidateVersion\":\"1.2.4-rc.1\",\"stableBaselineVersion\":\"1.2.3\",\"target\":\"aarch64-apple-darwin\"}\n",
    );
    assert!(
        validate_source(root.path()).is_err(),
        "candidate metadata drift must fail"
    );

    let root = candidate_fixture();
    write_file(
        root.path(),
        "docs/reference/reference-comparison-metadata.json",
        "{\"workspaceCandidateVersion\":\"1.2.4-rc.1\"}\n",
    );
    assert!(
        validate_source(root.path()).is_err(),
        "reference candidate drift must fail"
    );

    let root = candidate_fixture();
    write_file(
        root.path(),
        "docs/release/candidate.json",
        "{\"schemaVersion\":1,\"channel\":\"stable\",\"candidateVersion\":\"1.2.4-rc.2\",\"stableBaselineVersion\":\"1.2.3\",\"target\":\"aarch64-apple-darwin\"}\n",
    );
    assert!(
        validate_source(root.path()).is_err(),
        "prerelease metadata cannot claim stable"
    );

    let root = candidate_fixture();
    write_file(
        root.path(),
        "docs/release/distribution.md",
        "Current installation baseline: v1.2.4-rc.2\nai-cockpit-v1.2.4-rc.2-aarch64-apple-darwin\n",
    );
    assert!(
        validate_source(root.path()).is_err(),
        "candidate cannot become stable default"
    );

    let root = candidate_fixture();
    write_file(
        root.path(),
        "Cargo.lock",
        "version = 3\n\n[[package]]\nname = \"cockpit-cli\"\nversion = \"1.2.4-rc.1\"\n",
    );
    assert!(
        validate_source(root.path()).is_err(),
        "locked package drift must fail"
    );
}

#[test]
fn rejects_noncanonical_or_unsupported_candidate_syntax() {
    for version in ["1.2.4-rc.02", "1.2.4+local", "1.2.4-preview.2"] {
        let root = candidate_fixture();
        write_file(
            root.path(),
            "cli/Cargo.toml",
            &format!(
                "[package]\nname = \"cockpit-cli\"\nversion = \"{version}\"\nedition = \"2021\"\n"
            ),
        );
        assert!(
            validate_source(root.path()).is_err(),
            "invalid candidate {version} must fail"
        );
    }
}

#[test]
fn validates_source_version_identity_and_document_baselines() {
    let root = fixture();
    let report = validate_source(root.path()).unwrap();
    assert_eq!(report.version, "1.2.3");
    assert_eq!(report.tag, "v1.2.3");
    assert_eq!(report.workspace_package_count, 1);
    assert_eq!(report.checked_document_count, 12);
}

#[test]
fn rejects_versioned_operations_baseline() {
    let root = fixture();
    write_file(
        root.path(),
        "docs/operations/README.md",
        "Current operator target: x86_64-unknown-linux-gnu\nSee v1.2.3 for details.\n",
    );
    let error = validate_source(root.path()).unwrap_err().to_string();
    assert!(error.contains("operations/README.md"));
    assert!(error.contains("hard-codes a release version"));
}

#[test]
fn rejects_stale_current_baseline() {
    let root = fixture();
    write_file(
        root.path(),
        "docs/release/distribution.md",
        "Current installation baseline: v1.2.2\nai-cockpit-v1.2.3-x86_64-unknown-linux-gnu\n",
    );
    let error = validate_source(root.path()).unwrap_err().to_string();
    assert!(error.contains("stale current baseline"), "{error}");
}

#[test]
fn local_version_gate_checks_workflow_and_every_generated_region() {
    use cockpit_release::version_consistency::validate_local_source_gate;

    let root = fixture();
    let path = root.path();
    let manifest = fs::read_to_string(path.join("Cargo.toml")).unwrap();
    write_file(
        path,
        "Cargo.toml",
        &format!("{manifest}\n[workspace.package]\nversion = \"1.2.3\"\n"),
    );
    let document = "<!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN one -->\n- Runtime: `1.2.3`\n\
                    <!-- AI_COCKPIT_INTERFACE_FACTS:BEGIN two -->\n- Runtime: `1.2.3`\n";
    for relative in [
        "docs/reference/commands.md",
        "docs/reference/commands.zh-CN.md",
        "docs/reference/commands.ja.md",
    ] {
        write_file(path, relative, document);
    }
    assert_eq!(
        validate_local_source_gate(path).unwrap(),
        ("1.2.3".into(), "1.2.3".into())
    );
    let relative = "docs/reference/commands.ja.md";
    for (text, expected) in [
        (
            document.replacen("- Runtime: `1.2.3`", "- Runtime: `1.2.2`", 1),
            "Runtime version is not 1.2.3",
        ),
        (
            document.replacen("- Runtime: `1.2.3`\n", "", 1),
            "2 generated regions but 1 Runtime version lines",
        ),
        ("no regions\n".to_owned(), "no generated interface regions"),
    ] {
        write_file(path, relative, &text);
        let error = validate_local_source_gate(path).unwrap_err().to_string();
        assert!(
            error.contains(relative) && error.contains(expected),
            "{error}"
        );
    }
    write_file(path, relative, document);
    fs::remove_file(path.join(relative)).unwrap();
    assert!(validate_local_source_gate(path).is_err());
    write_file(path, relative, document);
    for (workflow, missing_job) in [
        (
            format!(
                "jobs:\n{PUBLIC_VERSION_STEP}  unrelated:\n    steps:\n      - run: |\n          target/release/ai-cockpit __release-source-quality-preflight workspace-versions\n"
            ),
            "source_quality",
        ),
        (
            format!(
                "jobs:\n{SOURCE_VERSION_STEP}  post_release_version_consistency:\n    steps:\n      - run: echo verify-version\n"
            ),
            "post_release_version_consistency",
        ),
        (
            format!(
                "jobs:\n{PUBLIC_VERSION_STEP}  source_quality:\n    steps:\n      - run: |\n          # target/release/ai-cockpit __release-source-quality-preflight workspace-versions\n"
            ),
            "source_quality",
        ),
    ] {
        write_file(path, ".github/workflows/release.yml", &workflow);
        let error = validate_local_source_gate(path).unwrap_err().to_string();
        assert!(
            error.contains(&format!("{missing_job} does not invoke")),
            "{error}"
        );
    }
}

#[test]
fn snapshot_cli_reports_version_problems_without_changing_local_git() {
    use serde_json::{Value, json};
    use std::process::Command;

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let git = |args: &[&str]| {
        let result = Command::new("git")
            .current_dir(root)
            .args([
                "-c",
                "user.name=Version Fixture",
                "-c",
                "user.email=version@example.invalid",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(result.status.success(), "{args:?}: {result:?}");
        String::from_utf8(result.stdout).unwrap()
    };
    git(&["init", "-q"]);
    let mismatch = "candidate software version is 1.2.2 but the target tag v1.2.3 requires 1.2.3; update the candidate version (and re-verify the affected checks) before tagging";
    let mut cases = Vec::new();
    for (version, lock_version, problems) in [
        ("1.2.3", "1.2.3", json!([])),
        ("1.2.2", "1.2.3", json!([mismatch])),
        (
            "1.2.2",
            "1.2.1",
            json!([
                mismatch,
                "Cargo.lock workspace packages not at 1.2.3: cockpit-alpha, cockpit-zeta"
            ]),
        ),
    ] {
        write_file(
            root,
            "Cargo.toml",
            &format!("[workspace.package]\nversion = \"{version}\"\n"),
        );
        write_file(
            root,
            "Cargo.lock",
            &format!(
                "[[package]]\nname = \"cockpit-zeta\"\nversion = \"{lock_version}\"\n\n[[package]]\nname = \"cockpit-alpha\"\nversion = \"{lock_version}\"\n"
            ),
        );
        git(&["add", "."]);
        git(&["commit", "-qm", "Version fixture"]);
        cases.push((
            git(&["rev-parse", "HEAD"]),
            json!({"version": version, "problems": problems}),
        ));
    }
    let accepted_manifest = fs::read(root.join("Cargo.toml")).unwrap();
    let accepted_lock = fs::read(root.join("Cargo.lock")).unwrap();
    write_file(root, "Cargo.toml", "[workspace.package\n");
    git(&["add", "Cargo.toml"]);
    git(&["commit", "-qm", "Malformed manifest fixture"]);
    let malformed_revision = git(&["rev-parse", "HEAD"]);
    fs::write(root.join("Cargo.toml"), &accepted_manifest).unwrap();
    write_file(
        root,
        "Cargo.lock",
        "[[package]]\nname = \"cockpit-alpha\"\nversion = 123\n",
    );
    git(&["add", "Cargo.toml", "Cargo.lock"]);
    git(&["commit", "-qm", "Malformed package version fixture"]);
    let malformed_lock_revision = git(&["rev-parse", "HEAD"]);
    fs::write(root.join("Cargo.lock"), &accepted_lock).unwrap();
    git(&["rm", "-q", "Cargo.toml"]);
    git(&["commit", "-qm", "Candidate with no workspace manifest"]);
    let missing_manifest_revision = git(&["rev-parse", "HEAD"]);
    cases.push((
        missing_manifest_revision.clone(),
        json!({
            "version": null,
            "problems": ["candidate has no workspace Cargo.toml to carry the software version"]
        }),
    ));
    fs::remove_file(root.join("Cargo.lock")).unwrap();
    git(&["add", "-u", "Cargo.lock"]);
    write_file(root, "Cargo.toml", "[workspace]\nmembers = []\n");
    git(&["add", "Cargo.toml"]);
    git(&["commit", "-qm", "Candidate with no workspace version"]);
    cases.push((
        git(&["rev-parse", "HEAD"]),
        json!({
            "version": null,
            "problems": ["candidate Cargo.toml declares no [workspace.package] version"]
        }),
    ));
    write_file(
        root,
        "Cargo.toml",
        "[workspace.package]\nversion = \"1.2.2\"\n",
    );
    git(&["add", "Cargo.toml"]);
    git(&["commit", "-qm", "Candidate before version bump"]);
    let before_bump = git(&["rev-parse", "HEAD"]);
    cases.push((
        before_bump.clone(),
        json!({"version": "1.2.2", "problems": [mismatch]}),
    ));
    let bumped_manifest = "[workspace.package]\nversion = \"1.2.3\"\n";
    write_file(root, "Cargo.toml", bumped_manifest);
    git(&["add", "Cargo.toml"]);
    git(&["commit", "-qm", "Candidate after version bump"]);
    let bumped_revision = git(&["rev-parse", "HEAD"]);
    cases.push((
        bumped_revision.clone(),
        json!({"version": "1.2.3", "problems": []}),
    ));
    fs::write(root.join("Cargo.lock"), &accepted_lock).unwrap();
    let before_status = git(&["status", "--porcelain"]);
    let before_refs = git(&["show-ref"]);
    let before_config = fs::read(root.join(".git/config")).unwrap();
    assert!(git(&["remote"]).is_empty());
    assert!(git(&["tag", "--list"]).is_empty());

    let run = |revision: &str, tag: &str| {
        Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["version-consistency", "--repo"])
            .arg(root)
            .args(["--candidate", revision.trim(), "--tag", tag])
            .output()
            .unwrap()
    };
    for (revision, expected) in cases {
        let output = run(&revision, "v1.2.3");
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert!(output.stderr.is_empty());
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            expected
        );
    }
    let old_target = run(&before_bump, "v1.2.2");
    assert_eq!(old_target.status.code(), Some(0), "{old_target:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&old_target.stdout).unwrap(),
        json!({"version": "1.2.2", "problems": []})
    );
    let output = run(&malformed_revision, "v1.2.3");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("Cargo.toml: TOML parse error")
    );
    let output = run(&malformed_lock_revision, "v1.2.3");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("Cargo.lock: package #1 requires a nonempty string version")
    );
    assert_eq!(git(&["rev-parse", "HEAD"]), bumped_revision);
    assert_eq!(git(&["show-ref"]), before_refs);
    assert_eq!(git(&["status", "--porcelain"]), before_status);
    assert_eq!(fs::read(root.join(".git/config")).unwrap(), before_config);
    assert_eq!(
        fs::read(root.join("Cargo.toml")).unwrap(),
        bumped_manifest.as_bytes()
    );
    assert_eq!(fs::read(root.join("Cargo.lock")).unwrap(), accepted_lock);
}

#[test]
fn worktree_cli_reports_the_existing_source_consistency_result() {
    let root = fixture();
    let expected = serde_json::to_value(validate_source(root.path()).unwrap()).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
        .args(["version-consistency", "--repo"])
        .arg(root.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout).unwrap(),
        expected
    );
}
