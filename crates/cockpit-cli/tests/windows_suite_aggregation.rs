use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::Write,
    path::Path,
    process::{Command, Output},
};
use tempfile::TempDir;
use zip::{ZipWriter, write::SimpleFileOptions};

const SUITES: [&str; 3] = [
    "boundaries",
    "repository-library-lifecycle",
    "repository-library-remaining",
];
const TESTED: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SOURCE: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const BASE: &str = "cccccccccccccccccccccccccccccccccccccccc";

#[path = "../src/windows_workflow_commands.rs"]
mod windows_workflow_commands;
use windows_workflow_commands::{
    WINDOWS_WORKFLOW_COMMANDS, windows_workflow_cargo_command, windows_workflow_suite,
};

fn check_windows_workflow(workflow: &str) -> Result<(), String> {
    let workflow = workflow.replace("\r\n", "\n").replace('\r', "\n");
    let (_, jobs) = workflow.split_once("jobs:\n").ok_or("CI jobs missing")?;
    let (_, suites) = jobs
        .split_once("  windows-runtime-suites:\n")
        .ok_or("Windows suites job missing")?;
    let suites = suites
        .lines()
        .take_while(|line| {
            !line
                .strip_prefix("  ")
                .and_then(|line| line.trim_end().strip_suffix(':'))
                .is_some_and(|job| {
                    !job.is_empty()
                        && job
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
                })
        })
        .collect::<Vec<_>>()
        .join("\n");
    for required in [
        "suite: ${{ fromJSON(needs.platform-impact.result == 'success' && needs.platform-impact.outputs.windows || '[\"boundaries\",\"repository-library-lifecycle\",\"repository-library-remaining\"]') }}",
        "fail-fast: false",
        "max-parallel: 3",
    ] {
        if !suites.contains(required) {
            return Err(format!("Windows suites must declare {required}"));
        }
    }

    let mut commands = Vec::new();
    for step in suites.split("\n      - ") {
        let mut matches = step.lines().filter_map(|line| {
            let command = line.strip_prefix("        run: ")?;
            (command.contains(" check-command ") && command.contains(" -- cargo "))
                .then_some(command)
        });
        if let Some(command) = matches.next() {
            let suite = windows_workflow_suite(
                windows_workflow_cargo_command(command).ok_or("expected native warning runner")?,
            );
            if !step.contains(&format!("if: matrix.suite == '{suite}'")) {
                return Err(format!(
                    "Windows command is outside suite {suite}: {command}"
                ));
            }
            for command in std::iter::once(command).chain(matches) {
                let cargo = windows_workflow_cargo_command(command)
                    .ok_or("expected native warning runner")?;
                commands.push(cargo);
            }
        }
    }
    let mut expected = WINDOWS_WORKFLOW_COMMANDS;
    expected.sort_unstable();
    commands.sort_unstable();
    if commands != expected {
        return Err("Windows command coverage changed".into());
    }
    for required in [
        "name: ci-revision-binding-windows-${{ matrix.suite }}-${{ github.run_attempt }}",
        "name: Record successful Windows suite",
        "target/windows-suite-result.json",
    ] {
        if !suites.contains(required) {
            return Err(format!("Windows suites must declare {required}"));
        }
    }
    Ok(())
}

const CI_WORKFLOW: &str = include_str!("../../../.github/workflows/ci.yml");

#[test]
fn windows_cognitive_evaluator_selects_existing_exact_tests() {
    let source = include_str!("cognitive_benefit.rs");
    let mut scheduled = WINDOWS_WORKFLOW_COMMANDS.into_iter().filter_map(|command| {
        command
            .split_once(" --test cognitive_benefit -- --exact --test-threads=1 ")
            .map(|pair| pair.1)
    });
    let selectors = scheduled
        .next()
        .expect("Windows cognitive evaluator command");
    assert!(scheduled.next().is_none());
    let selected: std::collections::BTreeSet<_> = selectors.split_whitespace().collect();
    assert_eq!(selectors.split_whitespace().count(), 3);
    assert_eq!(
        selected,
        std::collections::BTreeSet::from([
            "explicit_invalid_regular_binary_fails_without_fallback_or_artifact_writes",
            "evaluation_writes_generic_report_paths_and_configured_selectors",
            "check_mode_preserves_existing_evidence_for_synthetic_archive_selectors",
        ])
    );
    for selector in selected {
        assert!(
            source.contains(&format!("\n#[test]\nfn {selector}()")),
            "Windows cognitive evaluator target does not exist: {selector}"
        );
    }
}

#[test]
fn windows_workflow_keeps_the_bounded_sibling_matrix() {
    assert_eq!(check_windows_workflow(CI_WORKFLOW), Ok(()));
}

#[test]
fn windows_workflow_rejects_command_and_result_contract_drift() {
    let line = CI_WORKFLOW
        .split_inclusive('\n')
        .find(|line| {
            line.contains("check-command -- cargo test --locked -p cockpit-agent --all-targets")
        })
        .expect("Windows agent command");
    let cases = [
        (
            CI_WORKFLOW.replacen(
                " explicit_invalid_regular_binary_fails_without_fallback_or_artifact_writes",
                "",
                1,
            ),
            "Windows command coverage changed",
        ),
        (
            CI_WORKFLOW.replacen(line, "", 1),
            "Windows command coverage changed",
        ),
        (
            CI_WORKFLOW.replacen(line, &line.repeat(2), 1),
            "Windows command coverage changed",
        ),
        (
            CI_WORKFLOW.replacen(
                "if: matrix.suite == 'repository-library-lifecycle'",
                "if: matrix.suite == 'boundaries'",
                1,
            ),
            "cockpit-repository --lib",
        ),
        (
            CI_WORKFLOW.replacen(
                "name: Record successful Windows suite",
                "name: Record result",
                1,
            ),
            "Record successful Windows suite",
        ),
        (
            CI_WORKFLOW.replacen(
                "name: ci-revision-binding-windows-${{ matrix.suite }}-${{ github.run_attempt }}",
                "name: renamed-artifact",
                1,
            ),
            "name: ci-revision-binding-windows-${{ matrix.suite }}-${{ github.run_attempt }}",
        ),
        (
            CI_WORKFLOW.replace(
                "target/windows-suite-result.json",
                "target/renamed-result.json",
            ),
            "target/windows-suite-result.json",
        ),
    ];
    for (workflow, expected) in cases {
        let error = check_windows_workflow(&workflow).expect_err(expected);
        assert!(error.contains(expected), "{error}");
    }
}

fn binding(event: &str) -> Value {
    let (source, event_base, parents) = if event == "push" {
        (TESTED, "", json!([BASE]))
    } else {
        (SOURCE, BASE, json!([BASE, SOURCE]))
    };
    json!({
        "schemaVersion": 1,
        "kind": "ci_revision_binding",
        "eventName": event,
        "sourceHeadRevision": source,
        "routeHeadRevision": source,
        "testedRevision": TESTED,
        "eventBaseRevision": event_base,
        "testedBaseRevision": BASE,
        "testedParents": parents
    })
}

fn result(suite: &str, event: &str, actual_binding: &Value) -> Value {
    json!({
        "schemaVersion": 1,
        "state": "passed",
        "suite": suite,
        "binding": actual_binding,
        "repository": "fixture/repo",
        "runId": "1234",
        "runAttempt": "1",
        "event": event
    })
}

fn write_archive(
    path: &Path,
    actual_binding: &Value,
    actual_result: Option<&Value>,
    extra_entry: bool,
    symlink_result: bool,
) {
    fs::create_dir_all(path.parent().expect("archive parent")).expect("archive directory");
    let file = File::create(path).expect("archive file");
    let mut archive = ZipWriter::new(file);
    let options = SimpleFileOptions::default();
    archive
        .start_file("ci-revision-binding.json", options)
        .expect("binding member");
    archive
        .write_all(&serde_json::to_vec(actual_binding).expect("binding JSON"))
        .expect("binding bytes");
    if let Some(actual_result) = actual_result {
        let options = if symlink_result {
            options.unix_permissions(0o120777)
        } else {
            options
        };
        archive
            .start_file("windows-suite-result.json", options)
            .expect("result member");
        archive
            .write_all(&serde_json::to_vec(actual_result).expect("result JSON"))
            .expect("result bytes");
    }
    if extra_entry {
        archive
            .start_file("unrelated.json", options)
            .expect("extra member");
        archive.write_all(b"{}").expect("extra bytes");
    }
    archive.finish().expect("finish archive");
    if symlink_result {
        mark_member_symlink(path, "windows-suite-result.json");
    }
}

fn mark_member_symlink(path: &Path, member: &str) {
    let mut bytes = fs::read(path).expect("read archive for symlink metadata");
    let mut offset = 0;
    let mut found = false;
    while offset + 46 <= bytes.len() {
        if bytes.get(offset..offset + 4) != Some(&[0x50, 0x4b, 0x01, 0x02]) {
            offset += 1;
            continue;
        }
        let name_len = u16::from_le_bytes([bytes[offset + 28], bytes[offset + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[offset + 30], bytes[offset + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[offset + 32], bytes[offset + 33]]) as usize;
        let name_start = offset + 46;
        let record_end = name_start + name_len + extra_len + comment_len;
        if record_end > bytes.len() {
            break;
        }
        if bytes.get(name_start..name_start + name_len) == Some(member.as_bytes()) {
            bytes[offset + 38..offset + 42].copy_from_slice(&((0o120777u32) << 16).to_le_bytes());
            found = true;
            break;
        }
        offset = record_end;
    }
    assert!(found, "archive member to mark as symlink");
    fs::write(path, bytes).expect("write symlink metadata");
}

fn corrupt_member_crc(path: &Path, member: &str) {
    let mut bytes = fs::read(path).expect("read archive to corrupt CRC");
    let mut offset = 0;
    let mut found = false;
    while offset + 46 <= bytes.len() {
        if bytes.get(offset..offset + 4) != Some(&[0x50, 0x4b, 0x01, 0x02]) {
            offset += 1;
            continue;
        }
        let name_len = u16::from_le_bytes([bytes[offset + 28], bytes[offset + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[offset + 30], bytes[offset + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[offset + 32], bytes[offset + 33]]) as usize;
        let name_start = offset + 46;
        let record_end = name_start + name_len + extra_len + comment_len;
        if record_end > bytes.len() {
            break;
        }
        if bytes.get(name_start..name_start + name_len) == Some(member.as_bytes()) {
            bytes[offset + 16] ^= 0xff;
            found = true;
            break;
        }
        offset = record_end;
    }
    assert!(found, "archive member whose CRC will be changed");
    fs::write(path, bytes).expect("write altered CRC");
}

fn fixture(event: &str) -> TempDir {
    let root = tempfile::tempdir().expect("fixture root");
    for suite in SUITES {
        let actual_binding = binding(event);
        let actual_result = result(suite, event, &actual_binding);
        write_archive(
            &root
                .path()
                .join("target/windows-results")
                .join(suite)
                .join("artifact.zip"),
            &actual_binding,
            Some(&actual_result),
            false,
            false,
        );
    }
    root
}

fn run(root: &Path, event: &str, suites_result: &str) -> Output {
    run_selected(root, event, suites_result, None)
}

fn run_selected(root: &Path, event: &str, suites_result: &str, selection: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    if let Some(selection) = selection {
        command.env("WINDOWS_SELECTED_SUITES", selection);
    } else {
        command.env_remove("WINDOWS_SELECTED_SUITES");
    }
    command
        .arg("__windows-suite-aggregate")
        .current_dir(root)
        .env("SUITES_RESULT", suites_result)
        .env("EVENT_NAME", event)
        .env("GITHUB_SHA", TESTED)
        .env("PR_HEAD_SHA", SOURCE)
        .env("PR_BASE_SHA", BASE)
        .env("GITHUB_REPOSITORY", "fixture/repo")
        .env("GITHUB_RUN_ID", "1234")
        .env("GITHUB_RUN_ATTEMPT", "1")
        .output()
        .expect("run Rust Windows suite aggregation")
}

fn replace_member(root: &Path, suite: &str, binding_value: Value, result_value: Value) {
    let path = root
        .join("target/windows-results")
        .join(suite)
        .join("artifact.zip");
    write_archive(&path, &binding_value, Some(&result_value), false, false);
}

fn assert_single_failure(output: Output, expected: &str) {
    assert!(!output.status.success(), "unexpected success");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(expected), "{stderr}");
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
    assert!(output.stdout.is_empty());
}

#[test]
fn complete_pr_and_push_receipts_are_accepted() {
    for event in ["pull_request", "push"] {
        let root = fixture(event);
        let output = run(root.path(), event, "success");
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(
            String::from_utf8(output.stdout).expect("success output"),
            "all selected Windows suites passed for this exact run, source and tested revision\n"
        );
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn failed_or_incomplete_matrix_and_archives_emit_one_failure() {
    for state in ["failure", "cancelled", "skipped", ""] {
        let root = fixture("pull_request");
        assert_single_failure(
            run(root.path(), "pull_request", state),
            "Windows matrix did not complete successfully",
        );
    }

    let root = tempfile::tempdir().expect("missing suite fixture");
    assert_single_failure(
        run(root.path(), "pull_request", "success"),
        "missing Windows suite artifacts",
    );

    let root = fixture("pull_request");
    fs::remove_file(
        root.path()
            .join("target/windows-results/boundaries/artifact.zip"),
    )
    .expect("remove archive");
    assert_single_failure(
        run(root.path(), "pull_request", "success"),
        "one regular Windows suite archive is required",
    );

    let root = fixture("pull_request");
    let path = root
        .path()
        .join("target/windows-results/boundaries/artifact.zip");
    let actual_binding = binding("pull_request");
    write_archive(&path, &actual_binding, None, false, false);
    assert_single_failure(
        run(root.path(), "pull_request", "success"),
        "Windows suite archive identities differ",
    );

    for (extra, symlink, expected) in [
        (true, false, "Windows suite archive identities differ"),
        (false, true, "unsafe Windows suite archive"),
    ] {
        let root = fixture("pull_request");
        let path = root
            .path()
            .join("target/windows-results/boundaries/artifact.zip");
        let actual_binding = binding("pull_request");
        let actual_result = result("boundaries", "pull_request", &actual_binding);
        write_archive(&path, &actual_binding, Some(&actual_result), extra, symlink);
        assert_single_failure(run(root.path(), "pull_request", "success"), expected);
    }

    let root = fixture("pull_request");
    corrupt_member_crc(
        &root
            .path()
            .join("target/windows-results/boundaries/artifact.zip"),
        "windows-suite-result.json",
    );
    assert_single_failure(
        run(root.path(), "pull_request", "success"),
        "Windows suite archive checksum failed",
    );

    let root = fixture("pull_request");
    let actual_binding = binding("pull_request");
    let mut oversized_result = result("boundaries", "pull_request", &actual_binding);
    oversized_result["padding"] = json!("x".repeat(16_500));
    replace_member(root.path(), "boundaries", actual_binding, oversized_result);
    assert_single_failure(
        run(root.path(), "pull_request", "success"),
        "unsafe Windows suite archive",
    );
}

#[test]
fn mismatched_result_binding_and_run_identity_are_rejected() {
    for (field, value, expected) in [
        (
            "state",
            json!("failed"),
            "Windows suite completion or binding differs",
        ),
        (
            "repository",
            json!("foreign/repo"),
            "another repository, run or attempt",
        ),
        ("runId", json!("old"), "another repository, run or attempt"),
        (
            "runAttempt",
            json!("2"),
            "another repository, run or attempt",
        ),
        (
            "suite",
            json!("foreign"),
            "Windows suite completion or binding differs",
        ),
    ] {
        let root = fixture("pull_request");
        let actual_binding = binding("pull_request");
        let mut actual_result = result("boundaries", "pull_request", &actual_binding);
        actual_result[field] = value;
        replace_member(root.path(), "boundaries", actual_binding, actual_result);
        assert_single_failure(run(root.path(), "pull_request", "success"), expected);
    }

    for (field, value, expected) in [
        (
            "sourceHeadRevision",
            json!("dddddddddddddddddddddddddddddddddddddddd"),
            "Windows source/tested/event binding differs",
        ),
        (
            "testedRevision",
            json!("dddddddddddddddddddddddddddddddddddddddd"),
            "Windows source/tested/event binding differs",
        ),
        (
            "eventBaseRevision",
            json!("dddddddddddddddddddddddddddddddddddddddd"),
            "Windows source/tested/event binding differs",
        ),
        (
            "testedParents",
            json!([BASE]),
            "Windows PR merge lineage differs",
        ),
        (
            "testedBaseRevision",
            json!("dddddddddddddddddddddddddddddddddddddddd"),
            "Windows tested base does not match its parent",
        ),
    ] {
        let root = fixture("pull_request");
        let mut actual_binding = binding("pull_request");
        actual_binding[field] = value;
        let actual_result = result("boundaries", "pull_request", &actual_binding);
        replace_member(root.path(), "boundaries", actual_binding, actual_result);
        assert_single_failure(run(root.path(), "pull_request", "success"), expected);
    }

    let root = fixture("pull_request");
    let mut different_binding = binding("pull_request");
    different_binding["additionalSuiteFact"] = json!("synthetic");
    let different_result = result("boundaries", "pull_request", &different_binding);
    replace_member(
        root.path(),
        "boundaries",
        different_binding,
        different_result,
    );
    assert_single_failure(
        run(root.path(), "pull_request", "success"),
        "Windows suites tested different revisions",
    );
}

#[test]
fn suite_result_writer_binds_the_current_pr_and_workflow_attempt() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target");
    fs::create_dir(&target).unwrap();
    fs::write(
        target.join("ci-revision-binding.json"),
        serde_json::to_vec(&binding("pull_request")).unwrap(),
    )
    .unwrap();
    let write = |attempt: &str, tested: &str| {
        Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__windows-suite-aggregate", "--record-success"])
            .current_dir(root.path())
            .env("SUITE", "boundaries")
            .env("WINDOWS_REPOSITORY_LIBRARY_FIRST", "skipped")
            .env("WINDOWS_REPOSITORY_LIBRARY_SECOND", "skipped")
            .env("EVENT_NAME", "pull_request")
            .env("GITHUB_SHA", tested)
            .env("PR_HEAD_SHA", SOURCE)
            .env("PR_BASE_SHA", BASE)
            .env("GITHUB_REPOSITORY", "fixture/repo")
            .env("GITHUB_RUN_ID", "1234")
            .env("GITHUB_RUN_ATTEMPT", attempt)
            .output()
            .unwrap()
    };
    assert_single_failure(
        write("1", SOURCE),
        "Windows source/tested/event binding differs",
    );
    let output = target.join("windows-suite-result.json");
    assert!(!output.exists());
    let recorded = write("1", TESTED);
    assert!(recorded.status.success(), "{recorded:?}");
    let bytes = fs::read(&output).unwrap();
    let result: Value = serde_json::from_slice(&bytes).unwrap();
    let mut expected = self::result("boundaries", "pull_request", &binding("pull_request"));
    expected.as_object_mut().unwrap().remove("event");
    assert_eq!(result, expected);
    assert!(!write("2", TESTED).status.success());
    assert_eq!(fs::read(output).unwrap(), bytes);
}

#[test]
fn repository_receipt_requires_both_actual_shard_outcomes_before_any_write() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("target");
    fs::create_dir(&target).unwrap();
    fs::write(
        target.join("ci-revision-binding.json"),
        serde_json::to_vec(&binding("pull_request")).unwrap(),
    )
    .unwrap();
    let write = |suite: &str, first: Option<&str>, second: Option<&str>, tested: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
        command
            .args(["__windows-suite-aggregate", "--record-success"])
            .current_dir(root.path())
            .env("SUITE", suite)
            .env("EVENT_NAME", "pull_request")
            .env("GITHUB_SHA", tested)
            .env("PR_HEAD_SHA", SOURCE)
            .env("PR_BASE_SHA", BASE)
            .env("GITHUB_REPOSITORY", "fixture/repo")
            .env("GITHUB_RUN_ID", "1234")
            .env("GITHUB_RUN_ATTEMPT", "1");
        for (key, value) in [
            ("WINDOWS_REPOSITORY_LIBRARY_FIRST", first),
            ("WINDOWS_REPOSITORY_LIBRARY_SECOND", second),
        ] {
            if let Some(value) = value {
                command.env(key, value);
            } else {
                command.env_remove(key);
            }
        }
        command.output().unwrap()
    };
    let receipt = target.join("windows-suite-result.json");
    for (suite, valid) in [
        (SUITES[1], (Some("success"), Some("skipped"))),
        (SUITES[2], (Some("skipped"), Some("success"))),
    ] {
        for bad in [
            (None, valid.1),
            (valid.0, None),
            (Some("failure"), valid.1),
            (valid.0, Some("cancelled")),
            (Some("success"), Some("success")),
            (Some("skipped"), Some("skipped")),
        ] {
            assert_single_failure(
                write(suite, bad.0, bad.1, TESTED),
                "Windows suite did not execute exactly its assigned native repository-library shard",
            );
            assert!(!receipt.exists());
        }
        assert_single_failure(
            write(suite, valid.0, valid.1, SOURCE),
            "Windows source/tested/event binding differs",
        );
        let accepted = write(suite, valid.0, valid.1, TESTED);
        assert!(accepted.status.success(), "{accepted:?}");
        let record: Value = serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
        assert_eq!(record["state"], "passed");
        assert_eq!(record["suite"], suite);
        fs::remove_file(&receipt).unwrap();
    }
    for suite in &SUITES[1..] {
        let state = fixture("pull_request");
        let archive = state.path().join("target/windows-results").join(suite);
        fs::remove_dir_all(&archive).unwrap();
        assert_single_failure(
            run(state.path(), "pull_request", "success"),
            "missing Windows suite artifacts",
        );
    }
    let state = fixture("pull_request");
    let binding = binding("pull_request");
    replace_member(
        state.path(),
        SUITES[2],
        binding.clone(),
        result(SUITES[1], "pull_request", &binding),
    );
    assert_single_failure(
        run(state.path(), "pull_request", "success"),
        "Windows suite completion or binding differs",
    );
    assert_single_failure(
        run_selected(
            state.path(),
            "pull_request",
            "success",
            Some(r#"["repository-library-lifecycle"]"#),
        ),
        "Windows repository-library selection must include both native shards",
    );
}

#[test]
fn windows_selected_suites_require_exact_same_run_evidence_without_counting_omissions() {
    let root = fixture("pull_request");
    let ignored = root.path().join("target/windows-results").join(SUITES[1]);
    let selected = Some(r#"["boundaries"]"#);
    assert_single_failure(
        run_selected(root.path(), "pull_request", "success", selected),
        "unexpected receipt for an unselected Windows suite",
    );
    fs::remove_dir_all(ignored).unwrap();
    fs::remove_dir_all(root.path().join("target/windows-results").join(SUITES[2])).unwrap();
    let one = run_selected(root.path(), "pull_request", "success", selected);
    assert!(one.status.success(), "{one:?}");
    assert!(String::from_utf8_lossy(&one.stdout).contains("the selected Windows suite passed"));
    assert_single_failure(
        run_selected(root.path(), "pull_request", "skipped", selected),
        "Windows matrix did not complete successfully",
    );
    assert_single_failure(
        run_selected(
            root.path(),
            "pull_request",
            "success",
            Some(r#"["boundaries","boundaries"]"#),
        ),
        "invalid selected Windows suites",
    );
    let no_receipts = tempfile::tempdir().unwrap();
    let none = run_selected(no_receipts.path(), "pull_request", "skipped", Some("[]"));
    assert!(none.status.success(), "{none:?}");
    assert!(String::from_utf8_lossy(&none.stdout).contains("not applicable"));
    assert_single_failure(
        run_selected(no_receipts.path(), "pull_request", "success", Some("[]")),
        "Windows matrix did not complete successfully",
    );
}
