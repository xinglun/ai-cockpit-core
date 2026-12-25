#![cfg(unix)]

use std::{fs, path::Path, process::Command};

fn copy_policy_fixture(source: &Path, destination: &Path) {
    let kind = fs::symlink_metadata(source).unwrap().file_type();
    if kind.is_dir() {
        fs::create_dir_all(destination).unwrap();
        for entry in fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            copy_policy_fixture(&entry.path(), &destination.join(entry.file_name()));
        }
    } else {
        assert!(kind.is_file(), "not a regular source input: {source:?}");
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(source, destination).unwrap();
    }
}

fn prepare_policy_fixture(source: &Path, repository: &Path) {
    for relative in [
        ".github/workflows/release.yml",
        "crates/cockpit-cli/src",
        "tests/ci/repository_gate_manifest.json",
        "tests/ci/gate-plan-artifact/src",
        "tests/ci/repository-prechecks/src",
    ] {
        copy_policy_fixture(&source.join(relative), &repository.join(relative));
    }
}

fn assert_missing_close_writer_is_rejected(
    repository: &Path,
    run: &impl Fn() -> std::process::Output,
) {
    let close_writer = repository.join("tests/ci/gate-plan-artifact/src/release_close.rs");
    let original_writer = fs::read(&close_writer).unwrap();
    fs::remove_file(&close_writer).unwrap();
    let output = run();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(
        diagnostic.contains("cannot read source policy input"),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains(close_writer.to_str().unwrap()),
        "{diagnostic}"
    );
    assert!(diagnostic.ends_with(
        "release gate policy failure: release close must fail when lifecycle binding is absent or mismatched\n"
    ), "{diagnostic}");
    fs::write(&close_writer, original_writer).unwrap();
}

#[test]
fn local_release_source_checks_package_scheduling_without_text_tools() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scratch = tempfile::tempdir().expect("isolated package scheduling fixture");
    let tools = scratch.path().join("tools");
    fs::create_dir(&tools).unwrap();
    let repository = scratch.path().join("repository");
    prepare_policy_fixture(&source, &repository);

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
            .expect("run registered source policy without external tools")
    };
    let staged = || {
        Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
            .args(["workflow-version-policy", "--workflow"])
            .arg(&workflow)
            .args(["--check", "staged-source-plan"])
            .env("PATH", &tools)
            .output()
            .unwrap()
    };
    let display = "      - name: Verify and join all five native Release inventories";
    let dispatch = "        run: target/release/ai-cockpit __repository-gate-execute --release-join --repo release-source";
    let folded = "        run: >-\n          target/release/ai-cockpit __repository-gate-execute\n          --release-join --repo release-source";
    let equivalent = canonical
        .replace(display, "      - name: Dispatch verified source quality")
        .replace(dispatch, folded);
    assert_ne!(equivalent, canonical);
    fs::write(&workflow, &equivalent).unwrap();
    let output = run();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"release gate policy passed\n");
    assert_eq!(fs::read_to_string(&workflow).unwrap(), equivalent);
    let staged_output = staged();
    assert!(staged_output.status.success(), "{staged_output:?}");

    let id = "        id: native_release_join";
    let budget = "          WORKSPACE_TEST_WORKERS: '3'\n";
    let before_dispatch = "      - name: Verify source workspace versions\n        env:\n";
    let only_comment = canonical.replace(dispatch, &format!("        # {}", dispatch.trim_start()));
    let (workflow_prefix, source_job) = canonical.split_once("\n  source_quality:\n").unwrap();
    let (runner, job_remainder) = source_job.split_once("    timeout-minutes: ").unwrap();
    let (_, job_steps) = job_remainder.split_once('\n').unwrap();
    let wrong_job = format!(
        "{workflow_prefix}\n  unrelated_quality:\n{runner}    timeout-minutes: 90\n{job_steps}"
    );
    let persist = "      - name: Persist source quality failure evidence\n";
    let upload = "      - name: Upload source gate receipts\n";
    let (_, suffix) = canonical.split_once(persist).unwrap();
    let (body, _) = suffix.split_once(upload).unwrap();
    let intact_persist_step = format!("{persist}{body}");
    let reordered_persist = canonical
        .replace(&intact_persist_step, "")
        .replace(display, &format!("{intact_persist_step}{display}"));
    for (mutated, diagnostic) in [
        (
            canonical.replace(dispatch, "        run: false"),
            "native step",
        ),
        (
            canonical.replace(
                dispatch,
                &format!("{dispatch}\n      - {}", dispatch.trim_start()),
            ),
            "native step",
        ),
        (
            reordered_persist,
            "release source quality must dispatch before persisting failure evidence and then uploading receipts",
        ),
        (only_comment.clone(), "native step"),
        (wrong_job.clone(), "IndexError: list index out of range"),
        (
            canonical.replace(id, "        id: different_source_gates"),
            "native_release_join",
        ),
        (
            canonical.replace(id, "        id: different_source_gates").replace(
                before_dispatch,
                "      - name: Verify source workspace versions\n        id: native_release_join\n        env:\n",
            ),
            "native_release_join",
        ),
        (
            canonical.replace("WORKSPACE_TEST_WORKERS: '3'", "WORKSPACE_TEST_WORKERS: '4'"),
            "WORKSPACE_TEST_WORKERS",
        ),
        (
            canonical
                .replace(budget, "")
                .replace(before_dispatch, &format!("{before_dispatch}{budget}")),
            "HCI binding has an unexpected number of fields",
        ),
    ] {
        assert_ne!(mutated, canonical);
        fs::write(&workflow, &mutated).unwrap();
        let output = run();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(output.stdout.is_empty(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(diagnostic),
            "{diagnostic}: {output:?}"
        );
        assert_eq!(fs::read_to_string(&workflow).unwrap(), mutated);
    }
    for invalid in [
        canonical.replace(dispatch, "        run: false"),
        canonical.replace(
            dispatch,
            &format!("{dispatch}\n      - {}", dispatch.trim_start()),
        ),
        only_comment,
        wrong_job,
    ] {
        assert_ne!(invalid, canonical);
        fs::write(&workflow, &invalid).unwrap();
        let output = staged();
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr)
                .contains("source quality must run the canonical repository gate manifest"),
            "{output:?}"
        );
    }
    fs::write(&workflow, &canonical).unwrap();

    let one_shot = "cargo test --workspace --all-targets --all-features --quiet";
    let next_step = "      - name: Verify source workspace versions\n";
    assert_eq!(canonical.matches(next_step).count(), 1);
    for (addition, expected_error) in [
        (String::new(), None),
        (format!("      # {one_shot}\n"), None),
        (
            format!("      - name: Forbidden workspace test\n        run: {one_shot}\n"),
            Some("one-shot workspace tests are not deterministic"),
        ),
        (
            format!(
                "      - name: Forbidden package schedule\n        run: |\n          for package in example; do\n            {one_shot}\n          done\n"
            ),
            Some("hard-coded package loop is forbidden"),
        ),
    ] {
        let contents = canonical.replacen(next_step, &format!("{addition}{next_step}"), 1);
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

    let (before_native, native) = canonical
        .split_once("\n  native_release_quality:\n")
        .unwrap();
    let (native_job, after_native) = native.split_once("\n  source_quality:\n").unwrap();
    for (key, setting) in [
        ("CARGO_PROFILE_DEV_DEBUG", "'0'"),
        ("CARGO_PROFILE_TEST_DEBUG", "'0'"),
        ("WORKSPACE_TEST_WORKERS", "'3'"),
        ("WORKSPACE_TEST_SCHEDULE", "independent"),
    ] {
        let line = format!("          {key}: {setting}\n");
        assert_eq!(native_job.matches(&line).count(), 1);
        for (alternative, expected) in [
            (
                String::new(),
                "HCI binding has an unexpected number of fields\n".to_owned(),
            ),
            (
                line.repeat(2),
                format!("release gate policy failure: duplicate workflow key: {key}\n"),
            ),
        ] {
            let mutated_native = native_job.replacen(&line, &alternative, 1);
            let mutated = format!(
                "{before_native}\n  native_release_quality:\n{mutated_native}\n  source_quality:\n{after_native}"
            );
            fs::write(&workflow, mutated).unwrap();
            let output = run();
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            assert!(output.stdout.is_empty(), "{output:?}");
            assert_eq!(output.stderr, expected.as_bytes());
        }
    }

    fs::write(
        &workflow,
        canonical.replacen(
            "helper_artifact: macos-x86_64",
            "helper_artifact: macos-arm64",
            1,
        ),
    )
    .unwrap();
    let output = run();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        output.stderr,
        format!("release gate policy failure: build must bind one aarch64-apple-darwin lane to {} and macos-arm64\n", cockpit_verification::workflow_structure::workflow_profile::PROFILE.platform("aarch64-apple-darwin").runner_image).as_bytes()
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

    assert_missing_close_writer_is_rejected(&repository, &run);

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

#[test]
fn release_source_gates_require_typed_downstream_mode_conditions() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let scratch = tempfile::tempdir().unwrap();
    let root = scratch.path().join("repository");
    prepare_policy_fixture(&source, &root);
    let workflow = root.join(".github/workflows/release.yml");
    let canonical = fs::read_to_string(&workflow).unwrap();
    let job = "  smoke_windows:\n    if: needs.release_input_preflight.outputs.plan_mode == 'normal_release' || needs.release_input_preflight.outputs.plan_mode == 'source_only_release'";
    assert_eq!(canonical.matches(job).count(), 1);
    let step = "      - name: Verify and run Windows archive";
    assert_eq!(canonical.matches(step).count(), 1);
    let step_index = canonical
        .split_once(job)
        .unwrap()
        .1
        .split_once(step)
        .unwrap()
        .0
        .lines()
        .filter(|line| line.starts_with("      - "))
        .count()
        + 1;
    let before = "downstream release jobs must not re-infer mode from raw dispatch flags";
    for (source, diagnostic) in [
        (canonical.clone(), None),
        (
            canonical.replacen(
                job,
                &format!("{job} && github['event'].repository.private && github.actor != ''"),
                1,
            ),
            None,
        ),
        (
            canonical.replacen(
                job,
                &format!("{job} && contains('toJSON(github.event)', 'data')"),
                1,
            ),
            None,
        ),
        (
            canonical.replacen(job, &format!("{job} && contains(toJSON(github), 'tag')"), 1),
            Some(format!("{before}: smoke_windows.if reads github without a statically named key")),
        ),
        (
            canonical.replacen(
                job,
                &format!("{job} && github[format('{{0}}', 'event')].inputs.close_only != ''"),
                1,
            ),
            Some(format!("{before}: smoke_windows.if reads github without a statically named key")),
        ),
        (
            canonical.replacen(job, &format!("{job} && contains(toJSON(github.event), 'tag')"), 1),
            Some(format!("{before}: smoke_windows.if reads github.event without a statically named key")),
        ),
        (
            canonical.replacen(
                job,
                &format!("{job} && github['event'][format('{{0}}', 'inputs')].close_only != ''"),
                1,
            ),
            Some(format!("{before}: smoke_windows.if reads github.event without a statically named key")),
        ),
        (
            canonical.replacen(job, &format!("{job} && inputs['to_tag'] != ''"), 1),
            None,
        ),
        (
            canonical.replacen(
                job,
                &format!("{job} && needs.release_input_preflight.outputs.close_only == 'false'"),
                1,
            ),
            None,
        ),
        (
            canonical.replacen(
                job,
                &format!("{job} && contains('github.event.inputs.close_only', 'label')"),
                1,
            ),
            None,
        ),
        (
            canonical.replacen(
                job,
                &format!("{job} && github.event.inputs.close_only == 'false'"),
                1,
            ),
            Some(format!("{before}: smoke_windows.if reads close_only")),
        ),
        (
            canonical.replacen(job, &format!("{job} && contains(toJSON(inputs), 'tag')"), 1),
            Some(format!("{before}: smoke_windows.if reads raw dispatch inputs without a statically named key")),
        ),
        (
            canonical.replacen(
                job,
                &format!("{job} && github['event']['inputs'][format('{{0}}', 'close_only')] != ''"),
                1,
            ),
            Some(format!("{before}: smoke_windows.if reads raw dispatch inputs without a statically named key")),
        ),
        (
            canonical.replacen(
                job,
                "  smoke_windows:\n    if: >-\n      inputs['post_release_acceptance'] != true &&\n      needs.release_input_preflight.outputs.plan_mode != 'post_release_acceptance'",
                1,
            ),
            Some(format!("{before}: smoke_windows.if reads post_release_acceptance")),
        ),
        (
            canonical.replacen(
                step,
                &format!("{step}\n        if: github['event'].inputs['close_only'] == 'false'"),
                1,
            ),
            Some(format!("{before}: smoke_windows.steps[{step_index}].if reads close_only")),
        ),
    ] {
        fs::write(&workflow, &source).unwrap();
        for (args, prefix) in [
            (
                ["workflow-source-policy", "--workflow", ".github/workflows/release.yml"],
                "policy failure: ",
            ),
            (
                ["release-gate-source-policy", "--repo", "."],
                "release gate policy failure: ",
            ),
        ] {
            let output = Command::new(env!("CARGO_BIN_EXE_cockpit-release"))
                .current_dir(&root)
                .args(args)
                .env("PATH", scratch.path().join("no-external-tools"))
                .env_remove("AI_COCKPIT_REPOSITORY_GATE_INVENTORY_BIN")
                .output()
                .unwrap();
            match &diagnostic {
                Some(message) => {
                    assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
                    assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
                    assert_eq!(output.stderr, format!("{prefix}{message}\n").as_bytes());
                }
                None => {
                    assert!(output.status.success(), "{args:?}: {output:?}");
                    assert!(output.stderr.is_empty(), "{args:?}: {output:?}");
                }
            }
            assert_eq!(fs::read_to_string(&workflow).unwrap(), source);
        }
    }
}
