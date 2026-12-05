#![cfg(unix)]

use std::{env, fs, os::unix::fs::symlink, path::Path, process::Command};

#[test]
fn local_release_source_checks_package_scheduling_without_text_tools() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scratch = tempfile::tempdir().expect("isolated package scheduling fixture");
    let tools = scratch.path().join("tools");
    fs::create_dir(&tools).unwrap();
    let path = env::var_os("PATH").expect("tool path");
    let bash = env::split_paths(&path)
        .map(|directory| directory.join("bash"))
        .find(|path| path.is_file())
        .expect("missing local Bash syntax checker");
    symlink(bash.canonicalize().unwrap(), tools.join("bash")).unwrap();
    let repository = scratch.path().join("repository");
    for relative in [
        ".github/workflows/release.yml",
        "crates/cockpit-cli/src/bin/cockpit-release/adopter_receipt.rs",
        "tests/ci/repository_gate_manifest.json",
        "crates/cockpit-cli/src/release_plan_resolution.rs",
        "crates/cockpit-cli/src/release_plan_resolution/preflight.rs",
        "crates/cockpit-cli/src/work_item_selection/release.rs",
        "tests/ci/gate-plan-artifact/src/verify_release_helper.rs",
        "tests/ci/gate-plan-artifact/src/release_preflight.rs",
        "tests/ci/repository-prechecks/src/release_input.rs",
        "tests/ci/gate-plan-artifact/src/release_handoff.rs",
    ] {
        let destination = repository.join(relative);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(source.join(relative), destination).unwrap();
    }

    let workflow = repository.join(".github/workflows/release.yml");
    let canonical = fs::read_to_string(&workflow).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["release-gate-source-policy", "--repo"])
            .arg(&repository)
            .env("PATH", &tools)
            .env_remove("AI_COCKPIT_REPOSITORY_GATE_INVENTORY_BIN")
            .env_remove("BASH_ENV")
            .env_remove("ENV")
            .output()
            .expect("run registered source policy with local tools")
    };
    let one_shot = "cargo test --workspace --all-targets --all-features --quiet";
    for (addition, expected_error) in [
        (String::new(), None),
        (format!("\n  # {one_shot}\n"), None),
        (
            format!("\n    {one_shot}\n"),
            Some("one-shot workspace tests are not deterministic"),
        ),
        (
            format!("\n\tfor package in example\n    {one_shot}\n"),
            Some("hard-coded package loop is forbidden"),
        ),
    ] {
        let contents = format!("{canonical}{addition}");
        fs::write(&workflow, &contents).unwrap();
        let output = run();
        assert_eq!(fs::read_to_string(&workflow).unwrap(), contents);
        match expected_error {
            Some(diagnostic) => {
                assert_eq!(output.status.code(), Some(1), "{output:?}");
                assert!(output.stdout.is_empty(), "{output:?}");
                assert_eq!(
                    String::from_utf8(output.stderr).unwrap(),
                    format!("release gate policy failure: {diagnostic}\n")
                );
            }
            None => {
                assert!(output.status.success(), "{output:?}");
                assert_eq!(output.stdout, b"release gate policy passed\n");
                assert!(output.stderr.is_empty(), "{output:?}");
            }
        }
    }

    fs::write(
        &workflow,
        canonical.replacen("artifact: macos-x86_64", "artifact: macos-arm64", 1),
    )
    .unwrap();
    let output = run();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        output.stderr,
        b"release gate policy failure: release_tools must bind one aarch64-apple-darwin lane to macos-15 and macos-arm64\n"
    );
    fs::write(&workflow, canonical).unwrap();

    let release_input = repository.join("tests/ci/repository-prechecks/src/release_input.rs");
    let canonical_input = fs::read_to_string(&release_input).unwrap();
    let incomplete_scope = canonical_input.replacen(
        "[stage_intel, stage_apple_silicon, publish_intel]",
        "[stage_intel, publish_intel]",
        1,
    );
    assert_ne!(incomplete_scope, canonical_input);
    fs::write(&release_input, incomplete_scope).unwrap();
    let output = run();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(
        output.stderr,
        b"release gate policy failure: publication tag guard must include all scoped macOS routes\n"
    );
    fs::write(&release_input, canonical_input).unwrap();

    let manifest = repository.join("tests/ci/repository_gate_manifest.json");
    let registered = fs::read_to_string(&manifest).unwrap();
    for (marker, diagnostic) in [
        (
            "__workspace-package-tests",
            "canonical manifest must derive workspace packages from cargo metadata",
        ),
        (
            r#""workspace_clippy""#,
            "canonical manifest must retain Clippy",
        ),
        (
            r#""workspace_format""#,
            "canonical manifest must retain rustfmt",
        ),
    ] {
        assert!(registered.contains(marker));
        fs::write(&manifest, registered.replace(marker, "")).unwrap();
        let output = run();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            format!("release gate policy failure: {diagnostic}\n")
        );
    }
    fs::remove_file(&manifest).unwrap();
    let output = run();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(
        diagnostic.contains("cannot read source policy input"),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains(manifest.to_str().unwrap()),
        "{diagnostic}"
    );
    assert!(diagnostic.ends_with(
        "release gate policy failure: canonical manifest must derive workspace packages from cargo metadata\n"
    ));
}
