#[path = "common/promotion_files.rs"]
mod promotion_files;
use promotion_files::{promotion_files, regular_file_bytes};

use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
    process::{Command, Output},
};

#[path = "common/synthetic_promotion_documents.rs"]
mod synthetic_promotion_documents;
use synthetic_promotion_documents::{WORK_ITEM, fixture};

#[path = "common/synthetic_terminal_cli.rs"]
mod synthetic_terminal_cli;

#[path = "common/synthetic_handoff_cli.rs"]
mod synthetic_handoff_cli;

#[path = "common/synthetic_legacy_terminal_matrix.rs"]
mod synthetic_legacy_terminal_matrix;

fn run_native_promotion_command(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-promotion-evidence-input"))
        .arg(root)
        .args(args)
        .env("PATH", "")
        .output()
        .expect("run native document promotion command")
}

fn run_promotion_case(root: &Path, args: &[&str]) -> Output {
    match args {
        ["--work-item", work_item] => {
            run_native_promotion_command(root, &[*work_item, "--promote"])
        }
        ["--work-item", work_item, "--check"] => {
            run_native_promotion_command(root, &[*work_item, "--check"])
        }
        ["--check-all"] => run_native_promotion_command(root, &["--check-all"]),
        _ => panic!("unsupported promotion fixture arguments: {args:?}"),
    }
}

fn run_native_document_check(root: &Path, work_item: &str) -> Output {
    run_native_promotion_command(root, &[work_item, "--check"])
}

fn run_native_check_all(root: &Path) -> Output {
    run_native_promotion_command(root, &["--check-all"])
}

fn run_native_document_promotion(root: &Path, work_item: &str) -> Output {
    run_native_promotion_command(root, &[work_item, "--promote"])
}

fn run_native_selection(root: &Path) -> Output {
    run_native_promotion_command(root, &["--closed-selection"])
}

fn run_native_terminal_check(root: &Path, work_item: &str) -> Output {
    run_native_promotion_command(root, &[work_item, "--terminal"])
}

#[test]
fn native_promotion_writes_exact_documents_then_reports_current() {
    let fixture = fixture();
    let work_item = fixture.write_report["workItemId"].as_str().unwrap();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    for (relative, contents) in fixture.files {
        assert!(
            relative
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        );
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let before = regular_file_bytes(root);
    let native_stale = run_native_document_check(root, work_item);
    assert_eq!(native_stale.status.code(), Some(1), "{native_stale:?}");
    assert!(native_stale.stdout.is_empty(), "{native_stale:?}");
    assert!(
        String::from_utf8_lossy(&native_stale.stderr).contains("promotion required"),
        "{native_stale:?}"
    );
    assert_eq!(regular_file_bytes(root), before);
    for args in [
        &["--work-item", work_item, "--check"][..],
        &["--check-all"][..],
    ] {
        let stale = run_promotion_case(root, args);
        assert_eq!(stale.status.code(), Some(1), "{stale:?}");
        assert!(stale.stdout.is_empty(), "{stale:?}");
        assert!(
            String::from_utf8_lossy(&stale.stderr).contains("promotion required"),
            "{stale:?}"
        );
        assert_eq!(regular_file_bytes(root), before);
    }

    let written = run_promotion_case(root, &["--work-item", work_item]);
    assert_eq!(written.status.code(), Some(0), "{written:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&written.stdout).unwrap(),
        fixture.write_report
    );
    let mut expected = before;
    expected.extend(
        fixture
            .expected_documents
            .into_iter()
            .map(|(path, text)| (path, text.into_bytes())),
    );
    assert_eq!(regular_file_bytes(root), expected);

    let mut current_report = fixture.write_report.clone();
    current_report["state"] = json!("current");
    current_report["changedPaths"] = json!([]);
    let mut check_report = current_report.clone();
    check_report["mode"] = json!("check");
    let native_current = run_native_document_check(root, work_item);
    assert_eq!(native_current.status.code(), Some(0), "{native_current:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&native_current.stdout).unwrap(),
        check_report
    );
    assert_eq!(regular_file_bytes(root), expected);
    for (args, expected_report) in [
        (&["--work-item", work_item][..], current_report),
        (
            &["--work-item", work_item, "--check"][..],
            check_report.clone(),
        ),
        (
            &["--check-all"][..],
            json!({
                "checked": 1, "excludedBeforePolicyEffectiveAt": 0,
                "reports": [check_report], "state": "current"
            }),
        ),
    ] {
        let output = run_promotion_case(root, args);
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            expected_report
        );
        assert_eq!(regular_file_bytes(root), expected);
    }

    let verification = fixture.write_report["terminalEvidence"]["verification"]
        .as_str()
        .unwrap();
    fs::remove_file(root.join(verification)).unwrap();
    let incomplete = regular_file_bytes(root);
    let rejected = run_promotion_case(root, &["--check-all"]);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(rejected.stdout.is_empty(), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains(verification),
        "{rejected:?}"
    );
    assert_eq!(regular_file_bytes(root), incomplete);
}

#[test]
fn native_check_all_reports_an_empty_configured_repository() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join(".ai/decisions")).unwrap();
    fs::write(
        root.path().join(".ai/project.json"),
        r#"{"repositoryId":"synthetic-repository"}"#,
    )
    .unwrap();
    let before = regular_file_bytes(root.path());
    let output = run_promotion_case(root.path(), &["--check-all"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({"checked": 0, "excludedBeforePolicyEffectiveAt": 0,
               "reports": [], "state": "current"})
    );
    assert_eq!(regular_file_bytes(root.path()), before);
}

#[test]
fn empty_check_all_needs_no_cargo_and_preserves_invalid_project_failure() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join(".ai/decisions")).unwrap();
    let project = root.path().join(".ai/project.json");
    fs::write(&project, r#"{"repositoryId":"synthetic-repository"}"#).unwrap();
    let before = regular_file_bytes(root.path());
    let output = run_native_check_all(root.path());
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"{\n  \"checked\": 0,\n  \"excludedBeforePolicyEffectiveAt\": 0,\n  \"reports\": [],\n  \"state\": \"current\"\n}\n");
    assert!(output.stderr.is_empty());
    assert_eq!(regular_file_bytes(root.path()), before);

    fs::write(project, r#"{"repositoryId":null}"#).unwrap();
    let before = regular_file_bytes(root.path());
    let output = run_native_check_all(root.path());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("repositoryId"));
    assert_eq!(regular_file_bytes(root.path()), before);
}

#[test]
fn native_check_all_reports_an_empty_batch_without_writes() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join(".ai/decisions")).unwrap();
    fs::write(
        root.path().join(".ai/project.json"),
        r#"{"repositoryId":"synthetic-repository"}"#,
    )
    .unwrap();
    let before = regular_file_bytes(root.path());

    let output = run_native_check_all(root.path());
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        output.stdout,
        b"{\n  \"checked\": 0,\n  \"excludedBeforePolicyEffectiveAt\": 0,\n  \"reports\": [],\n  \"state\": \"current\"\n}\n"
    );
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(regular_file_bytes(root.path()), before);
}

#[test]
fn native_check_all_propagates_the_first_sorted_candidate_error() {
    let root = tempfile::tempdir().unwrap();
    let decisions = root.path().join(".ai/decisions");
    fs::create_dir_all(&decisions).unwrap();
    fs::write(
        root.path().join(".ai/project.json"),
        r#"{"repositoryId":"synthetic-repository"}"#,
    )
    .unwrap();
    for work_item in ["WI-2-later", "WI-11-first"] {
        fs::write(decisions.join(format!("{work_item}.close.json")), "{}\n").unwrap();
    }

    let output = run_native_check_all(root.path());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        format!(
            "closed Work Item promotion failed: {}: must be a regular non-symlink file\n",
            root.path()
                .join(".ai/work-items/archive/WI-11-first.archive.json")
                .display()
        )
    );
}

#[test]
fn native_check_all_emits_a_current_receipt_compatible_report() {
    let fixture = fixture();
    let root = tempfile::tempdir().unwrap();
    for (relative, contents) in fixture.files {
        let path = root.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let project = root.path().join(".ai/project.json");
    let mut project_contents = fs::read_to_string(&project).unwrap();
    let closing_brace = project_contents.rfind('}').unwrap();
    project_contents.insert_str(closing_brace, ",\n  \"legacyMetadata\": NaN\n");
    fs::write(project, project_contents).unwrap();
    for (relative, contents) in &fixture.expected_documents {
        let path = root.path().join(relative);
        fs::write(path, contents).unwrap();
    }
    let before = regular_file_bytes(root.path());
    let mut item_report = fixture.write_report;
    item_report["changedPaths"] = json!([]);
    item_report["mode"] = json!("check");
    item_report["state"] = json!("current");

    let output = run_native_check_all(root.path());
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({
            "checked": 1,
            "excludedBeforePolicyEffectiveAt": 0,
            "reports": [item_report],
            "state": "current"
        })
    );
    assert_eq!(regular_file_bytes(root.path()), before);
}

#[test]
fn native_promotion_writes_exact_projection_documents_and_preserves_modes() {
    let fixture = fixture();
    let work_item = fixture.write_report["workItemId"].as_str().unwrap();
    let root = tempfile::tempdir().unwrap();
    for (relative, contents) in &fixture.files {
        let path = root.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    #[cfg(unix)]
    let modes: BTreeMap<_, _> = fixture
        .expected_documents
        .keys()
        .map(|relative| {
            use std::os::unix::fs::PermissionsExt;
            let path = root.path().join(relative);
            fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
            (
                relative.clone(),
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
            )
        })
        .collect();
    let before = regular_file_bytes(root.path());

    let output = run_native_document_promotion(root.path(), work_item);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        fixture.write_report
    );
    let mut expected = before;
    expected.extend(
        fixture
            .expected_documents
            .into_iter()
            .map(|(path, text)| (path, text.into_bytes())),
    );
    assert_eq!(regular_file_bytes(root.path()), expected);
    #[cfg(unix)]
    for (relative, mode) in modes {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(root.path().join(relative))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            mode
        );
    }
}

#[test]
fn native_promotion_is_idempotent_and_does_not_replace_current_files() {
    let fixture = fixture();
    let work_item = fixture.write_report["workItemId"].as_str().unwrap();
    let root = tempfile::tempdir().unwrap();
    for (relative, contents) in &fixture.files {
        let path = root.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let output = run_native_document_promotion(root.path(), work_item);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let before = regular_file_bytes(root.path());
    #[cfg(unix)]
    let inodes: BTreeMap<_, _> = fixture
        .expected_documents
        .keys()
        .map(|relative| {
            use std::os::unix::fs::MetadataExt;
            let inode = fs::metadata(root.path().join(relative)).unwrap().ino();
            (relative.clone(), inode)
        })
        .collect();

    let second = run_native_document_promotion(root.path(), work_item);
    assert_eq!(second.status.code(), Some(0), "{second:?}");
    let report: Value = serde_json::from_slice(&second.stdout).unwrap();
    assert_eq!(report["mode"], "write");
    assert_eq!(report["state"], "current");
    assert_eq!(report["changedPaths"], json!([]));
    assert_eq!(regular_file_bytes(root.path()), before);
    #[cfg(unix)]
    for (relative, inode) in inodes {
        use std::os::unix::fs::MetadataExt;
        assert_eq!(
            fs::metadata(root.path().join(relative)).unwrap().ino(),
            inode
        );
    }
}

#[test]
fn native_promotion_rejects_missing_bound_evidence_without_writing() {
    let fixture = fixture();
    let work_item = fixture.write_report["workItemId"].as_str().unwrap();
    let root = tempfile::tempdir().unwrap();
    for (relative, contents) in &fixture.files {
        let path = root.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let verification = fixture.write_report["terminalEvidence"]["verification"]
        .as_str()
        .unwrap();
    fs::remove_file(root.path().join(verification)).unwrap();
    let before = regular_file_bytes(root.path());

    let output = run_native_document_promotion(root.path(), work_item);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(verification),
        "{output:?}"
    );
    assert_eq!(regular_file_bytes(root.path()), before);
}

#[cfg(unix)]
#[test]
fn native_promotion_cleans_staged_files_when_a_later_target_cannot_be_staged() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = fixture();
    let work_item = fixture.write_report["workItemId"].as_str().unwrap();
    let root = tempfile::tempdir().unwrap();
    for (relative, contents) in &fixture.files {
        let path = root.path().join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }
    let directory = root.path().join("docs/reference");
    let original_mode = fs::metadata(&directory).unwrap().permissions().mode() & 0o777;
    let before = regular_file_bytes(root.path());
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o555)).unwrap();

    let output = run_native_document_promotion(root.path(), work_item);
    fs::set_permissions(&directory, fs::Permissions::from_mode(original_mode)).unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Permission denied"),
        "{output:?}"
    );
    assert_eq!(regular_file_bytes(root.path()), before);
}

#[test]
fn terminal_promotion_handles_null_and_absent_resource_context() {
    for resource_context in [Some(Value::Null), None] {
        let mut seed = fixture();
        let evidence = &seed.write_report["terminalEvidence"];
        let contract_path = PathBuf::from(evidence["archive"].as_str().unwrap());
        let close_path = PathBuf::from(evidence["close"].as_str().unwrap());
        let verification = evidence["verification"].clone();
        let mut contract: Value = serde_json::from_str(&seed.files[&contract_path]).unwrap();
        if let Some(context) = resource_context {
            contract["resourceContext"] = context;
        } else {
            contract.as_object_mut().unwrap().remove("resourceContext");
        }
        let contract = format!("{}\n", serde_json::to_string_pretty(&contract).unwrap());
        let contract_digest = cockpit_core::Digest::sha256_bytes(contract.as_bytes());
        seed.files.insert(contract_path, contract);

        let manifest_path =
            PathBuf::from(format!(".ai/work-items/archive/{WORK_ITEM}.archive.json"));
        let mut manifest: Value = serde_json::from_str(&seed.files[&manifest_path]).unwrap();
        manifest["files"]["contractDigest"] = json!(contract_digest);
        seed.files.insert(
            manifest_path,
            serde_json::to_string_pretty(&manifest).unwrap(),
        );

        let mut close: Value = serde_json::from_str(&seed.files[&close_path]).unwrap();
        for key in [
            "resourceFinalizationHeadDigest",
            "resourceFinalizationHeadPath",
            "resourceFinalizationSequence",
        ] {
            close.as_object_mut().unwrap().remove(key);
        }
        close["structuredDecision"]["evidenceRefs"] = json!([verification]);
        seed.files
            .insert(close_path, serde_json::to_string_pretty(&close).unwrap());
        seed.files.retain(|path, _| {
            !path
                .to_string_lossy()
                .starts_with(&format!(".ai/decisions/{WORK_ITEM}.finalize."))
        });
        without_finalization_projection(&mut seed);

        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        for (relative, contents) in seed.files {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }
        let mut expected = regular_file_bytes(root);
        expected.extend(
            seed.expected_documents
                .into_iter()
                .map(|(path, text)| (path, text.into_bytes())),
        );
        let promoted = run_promotion_case(root, &["--work-item", WORK_ITEM]);
        assert_eq!(promoted.status.code(), Some(0), "{promoted:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&promoted.stdout).unwrap(),
            seed.write_report
        );
        let actual = promotion_files(root);
        assert_eq!(actual.regular, expected);
        assert!(actual.links.is_empty());

        let mut report = seed.write_report;
        report["mode"] = json!("check");
        report["state"] = json!("current");
        report["changedPaths"] = json!([]);
        let checked = run_promotion_case(root, &["--work-item", WORK_ITEM, "--check"]);
        assert_eq!(checked.status.code(), Some(0), "{checked:?}");
        assert_eq!(
            serde_json::from_slice::<Value>(&checked.stdout).unwrap(),
            report
        );
        let actual = promotion_files(root);
        assert_eq!(actual.regular, expected);
        assert!(actual.links.is_empty());
    }
}

fn without_finalization_projection(
    seed: &mut synthetic_promotion_documents::PromotionDocumentFixture,
) {
    let finalization = seed.write_report["terminalEvidence"]["finalization"]
        .as_str()
        .unwrap()
        .to_owned();
    for document in seed.expected_documents.values_mut() {
        *document = document
            .replace(&format!("terminalFinalization: {finalization}\n"), "")
            .replace(&format!("; finalization `{finalization}`"), "");
    }
    seed.write_report["terminalEvidence"]["finalization"] = Value::Null;
}

#[test]
fn native_cli_legacy_context_matrix_preserves_reports_and_files() {
    use synthetic_legacy_terminal_matrix::{Case, cases, materialize};

    let mut count = 0;
    for case in cases() {
        let (mut files, _) = materialize(case);
        let mut seed = fixture();
        without_finalization_projection(&mut seed);
        files.extend(
            seed.files
                .into_iter()
                .filter(|(path, _)| path.starts_with("docs")),
        );
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        write_synthetic_inputs(root, &files);
        let before = regular_file_bytes(root);
        let output = run_promotion_case(root, &["--work-item", WORK_ITEM]);
        count += 1;
        if !case.accepts() {
            let diagnostic = legacy_context_diagnostic(case, root);
            assert_eq!(output.status.code(), Some(1), "{case:?}: {output:?}");
            assert!(output.stdout.is_empty(), "{case:?}");
            let actual = String::from_utf8(output.stderr).unwrap();
            let mut lines = actual.lines();
            assert_eq!(lines.next(), Some(diagnostic.as_str()), "{case:?}");
            if case == Case::UnconfirmedClose {
                let binding: Value = serde_json::from_str(lines.next().unwrap()).unwrap();
                assert_eq!(
                    binding,
                    json!({
                        "diagnostic": {"actual": "pending", "expected": "confirmed", "field": "decisionState",
                            "file": format!(".ai/decisions/{WORK_ITEM}.close.json")},
                        "failureCode": "documentation_promotion_invalid",
                        "remediation": "repair the bound close or recovery evidence, then rerun this promotion gate",
                        "state": "failed",
                    })
                );
            }
            assert!(lines.next().is_none(), "{case:?}");
            let after = promotion_files(root);
            assert_eq!(after.regular, before, "{case:?}");
            assert!(after.links.is_empty(), "{case:?}");
            continue;
        }

        let mut expected = before;
        expected.extend(
            seed.expected_documents
                .into_iter()
                .map(|(path, text)| (path, text.into_bytes())),
        );
        let mut report = seed.write_report;
        for mode in ["write", "check", "write"] {
            let output = if report["state"] == "promoted" {
                output.clone()
            } else if mode == "check" {
                run_promotion_case(root, &["--work-item", WORK_ITEM, "--check"])
            } else {
                run_promotion_case(root, &["--work-item", WORK_ITEM])
            };
            assert_eq!(output.status.code(), Some(0), "{case:?}: {output:?}");
            assert_eq!(
                serde_json::from_slice::<Value>(&output.stdout).unwrap(),
                report,
                "{case:?}"
            );
            let after = promotion_files(root);
            assert_eq!(after.regular, expected, "{case:?}");
            assert!(after.links.is_empty(), "{case:?}");
            if report["state"] == "promoted" {
                report["state"] = json!("current");
                report["changedPaths"] = json!([]);
                report["mode"] = json!("check");
            } else {
                report["mode"] = json!("write");
                count += 1;
            }
            if case == Case::RootHeadAdvances && mode == "check" {
                break;
            }
        }
    }
    assert_eq!(count, 49);
}

fn legacy_context_diagnostic(case: synthetic_legacy_terminal_matrix::Case, root: &Path) -> String {
    use synthetic_legacy_terminal_matrix::Case::*;
    let message = match case {
        BooleanSchema
        | MergeBlocked
        | CleanupRetained
        | MergeBeforeAlreadyMerged
        | MissingTransitionId => "legacy finalization transition state or result mismatch",
        BooleanSequence => "finalization transition sequence is invalid",
        ForeignRootRepository => "finalization repository identity mismatch",
        ForeignMergeWorkItem => "finalization Work Item identity mismatch",
        ForeignCleanupContract => "finalization Contract digest mismatch",
        ForeignMergeProvider => "finalization resource context identity mismatch",
        ForeignCleanupWorktree => "finalization concrete resource identity mismatch",
        RootDeleted
        | RootAlreadyMerged
        | RootUnknown
        | ReceiptSchema(0, _)
        | UnsupportedReceiptSchema(0) => {
            "no-resource legacy root must preserve its blocked unmerged observation"
        }
        RevisionMismatch(..) | ReceiptSchema(..) | UnsupportedReceiptSchema(..) => {
            "legacy finalization receipt schema or head revision mismatch"
        }
        ChangedCleanupHead => "legacy cleanup source revision mismatch",
        DuplicateSequence => "finalization chain is ambiguous",
        MissingCloseReference => {
            "legacy close must reference the exact terminal finalization envelope"
        }
        MissingRoot => {
            return format!(
                "closed Work Item promotion failed: {}: must be a regular non-symlink file",
                root.join(format!(".ai/decisions/{WORK_ITEM}.finalize.json"))
                    .display()
            );
        }
        MissingMerge | MissingCleanup | WrongSequence => {
            "legacy finalization requires unique sequences 1 and 2"
        }
        UnconfirmedClose => "close decisionState is not confirmed",
        WrongPredecessor => "finalization predecessor digest mismatch",
        NullResourceContext | AbsentResourceContext | RootHeadAdvances => unreachable!(),
    };
    format!("closed Work Item promotion failed: {message}")
}

#[test]
fn native_cli_preserves_recovery_supersession_and_terminal_branches() {
    use synthetic_terminal_cli::Variant::*;
    use synthetic_terminal_cli::materialize;

    let mut cases = 0;
    for variant in [
        Abandoned,
        Direct,
        FinalReport,
        PostClose,
        PreClose,
        SeparateBase,
        Superseded,
    ] {
        let seed = materialize(variant);
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        write_synthetic_inputs(root, &seed.files);
        let before = regular_file_bytes(root);
        if !matches!(variant, SeparateBase | Superseded) {
            let output = run_promotion_case(root, &["--work-item", WORK_ITEM, "--check"]);
            assert_promotion_rejected(
                &output,
                &stale_promotion_diagnostic(&seed.write_report),
                variant,
            );
            assert_eq!(regular_file_bytes(root), before, "{variant:?}");
            assert!(promotion_files(root).links.is_empty(), "{variant:?}");
            cases += 1;
        }
        let promoted = run_promotion_case(root, &["--work-item", WORK_ITEM]);
        assert_promotion_report(&promoted, &seed.write_report, variant);
        let mut expected = before;
        expected.extend(
            seed.expected_documents
                .into_iter()
                .map(|(path, text)| (path, text.into_bytes())),
        );
        let after = promotion_files(root);
        assert_eq!(after.regular, expected, "{variant:?}");
        assert!(after.links.is_empty(), "{variant:?}");
        let mut report = seed.write_report;
        report["changedPaths"] = json!([]);
        report["mode"] = json!("check");
        report["state"] = json!("current");
        let checked = run_promotion_case(root, &["--work-item", WORK_ITEM, "--check"]);
        assert_promotion_report(&checked, &report, variant);
        let after = promotion_files(root);
        assert_eq!(after.regular, expected, "{variant:?}");
        assert!(after.links.is_empty(), "{variant:?}");
        cases += 2;
    }

    for variant in [
        ConfirmedRecovery,
        HistoricalRecovery,
        InvalidRecovery,
        RetriedRecovery,
        MissingFinalization,
    ] {
        let seed = materialize(variant);
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        write_synthetic_inputs(root, &seed.files);
        let before = regular_file_bytes(root);
        let output = if variant == MissingFinalization {
            run_promotion_case(root, &["--work-item", WORK_ITEM])
        } else {
            run_promotion_case(root, &["--check-all"])
        };
        match variant {
            InvalidRecovery => {
                assert_promotion_rejected(&output, "recovery identity mismatch", variant)
            }
            MissingFinalization => assert_promotion_rejected(
                &output,
                &format!(
                    "{}: must be a regular non-symlink file",
                    root.join(format!(".ai/decisions/{WORK_ITEM}.finalize.json"))
                        .display()
                ),
                variant,
            ),
            _ => assert_promotion_report(
                &output,
                &json!({
                    "checked": 0, "excludedBeforePolicyEffectiveAt": 0, "reports": [], "state": "current",
                }),
                variant,
            ),
        }
        assert_eq!(regular_file_bytes(root), before, "{variant:?}");
        assert!(promotion_files(root).links.is_empty(), "{variant:?}");
        cases += 1;
    }

    let seed = materialize(SelfTerminal);
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    write_synthetic_inputs(root, &seed.files);
    let before = regular_file_bytes(root);
    let mut item = seed.write_report;
    item["mode"] = json!("check");
    item["state"] = json!("self_terminal");
    let output = run_promotion_case(root, &["--check-all"]);
    assert_promotion_report(
        &output,
        &json!({
            "checked": 1, "excludedBeforePolicyEffectiveAt": 0, "reports": [item], "state": "current",
        }),
        SelfTerminal,
    );
    assert_eq!(regular_file_bytes(root), before);
    assert!(promotion_files(root).links.is_empty());
    let output = run_promotion_case(root, &["--work-item", WORK_ITEM, "--check"]);
    assert_promotion_report(&output, &item, SelfTerminal);
    assert_eq!(regular_file_bytes(root), before);
    assert!(promotion_files(root).links.is_empty());
    let work_document = root.join(format!("docs/work-items/{WORK_ITEM}.md"));
    let text = fs::read_to_string(&work_document).unwrap();
    fs::write(
        &work_document,
        text.replace("status: in_progress", "status: implemented"),
    )
    .unwrap();
    let before = regular_file_bytes(root);
    let output = run_promotion_case(root, &["--check-all"]);
    assert_promotion_rejected(&output, &stale_promotion_diagnostic(&item), SelfTerminal);
    assert_eq!(regular_file_bytes(root), before);
    assert!(promotion_files(root).links.is_empty());
    assert_eq!(cases + 3, 27);
}

fn write_synthetic_inputs(root: &Path, inputs: &BTreeMap<PathBuf, String>) {
    for (relative, text) in inputs {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

fn assert_promotion_report(output: &Output, expected: &Value, variant: impl std::fmt::Debug) {
    assert_eq!(output.status.code(), Some(0), "{variant:?}: {output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        *expected,
        "{variant:?}"
    );
}

fn assert_promotion_rejected(output: &Output, expected: &str, variant: impl std::fmt::Debug) {
    assert_eq!(output.status.code(), Some(1), "{variant:?}: {output:?}");
    assert!(output.stdout.is_empty(), "{variant:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        format!("closed Work Item promotion failed: {expected}\n"),
        "{variant:?}"
    );
}

fn stale_promotion_diagnostic(report: &Value) -> String {
    let paths = report["changedPaths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|path| path.as_str().unwrap())
        .collect::<Vec<_>>()
        .join(", ");
    format!("{WORK_ITEM}: promotion required for {paths}")
}

#[test]
fn synthetic_cli_covers_repository_projection_cycle() {
    let seed = fixture();
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    write_synthetic_inputs(root, &seed.files);
    let before = regular_file_bytes(root);
    let output = run_native_document_check(root, WORK_ITEM);
    assert_promotion_rejected(
        &output,
        &stale_promotion_diagnostic(&seed.write_report),
        "stale",
    );
    assert_eq!(promotion_files(root).regular, before);
    assert!(promotion_files(root).links.is_empty());

    let output = run_native_document_promotion(root, WORK_ITEM);
    assert_promotion_report(&output, &seed.write_report, "promoted");
    let mut expected = before;
    expected.extend(
        seed.expected_documents
            .into_iter()
            .map(|(path, text)| (path, text.into_bytes())),
    );
    assert_eq!(promotion_files(root).regular, expected);
    assert!(promotion_files(root).links.is_empty());

    let mut item = seed.write_report;
    item["changedPaths"] = json!([]);
    item["state"] = json!("current");
    item["mode"] = json!("check");
    let report = run_native_document_check(root, WORK_ITEM);
    assert_promotion_report(&report, &item, "current check");
    assert_eq!(promotion_files(root).regular, expected);
    assert!(promotion_files(root).links.is_empty());

    let mut write = item.clone();
    write["mode"] = json!("write");
    let output = run_native_document_promotion(root, WORK_ITEM);
    assert_promotion_report(&output, &write, "current write");
    assert_eq!(promotion_files(root).regular, expected);
    assert!(promotion_files(root).links.is_empty());

    let output = run_native_check_all(root);
    assert_promotion_report(&output, &batch_report(1, 0, json!([item])), "current batch");
    assert_eq!(promotion_files(root).regular, expected);
    assert!(promotion_files(root).links.is_empty());
}

fn batch_report(checked: u32, excluded: u32, reports: Value) -> Value {
    json!({
        "checked": checked, "excludedBeforePolicyEffectiveAt": excluded,
        "reports": reports, "state": "current",
    })
}

fn update_synthetic_json(
    files: &mut BTreeMap<PathBuf, String>,
    path: impl AsRef<Path>,
    edit: impl FnOnce(&mut Value),
) {
    let text = files.get_mut(path.as_ref()).unwrap();
    let mut value: Value = serde_json::from_str(text).unwrap();
    edit(&mut value);
    *text = serde_json::to_string_pretty(&value).unwrap() + "\n";
}

fn missing_regular_file(root: &Path, relative: impl AsRef<Path>) -> String {
    format!(
        "{}: must be a regular non-symlink file",
        root.join(relative).display()
    )
}

#[test]
fn synthetic_cli_covers_terminal_evidence_and_document_rejections() {
    for scenario in [
        "close-head",
        "contract-digest",
        "duplicate-row",
        "malformed-close",
        "missing-language",
        "nondeleted",
        "wrong-repository",
        "wrong-work-item",
        #[cfg(unix)]
        "symlink-evidence",
    ] {
        let mut seed = fixture();
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let refs = &seed.write_report["terminalEvidence"];
        let close = refs["close"].as_str().unwrap();
        let verification = refs["verification"].as_str().unwrap();
        let manifest = format!(".ai/work-items/archive/{WORK_ITEM}.archive.json");
        let missing_work_doc = format!("docs/work-items/{WORK_ITEM}.ja.md");
        let reason = match scenario {
            "close-head" => {
                update_synthetic_json(&mut seed.files, close, |json| {
                    json["resourceFinalizationHeadDigest"] = json!("sha256:bad")
                });
                "close finalization head binding mismatch".to_owned()
            }
            "contract-digest" => {
                update_synthetic_json(&mut seed.files, &manifest, |json| {
                    json["files"]["contractDigest"] = json!("sha256:bad")
                });
                "archive Contract digest mismatch".to_owned()
            }
            "duplicate-row" => {
                seed.files
                    .get_mut(Path::new("docs/reference/reference-parity.md"))
                    .unwrap()
                    .push_str("| WI-990110 — duplicate | Implemented | duplicate |\n");
                "expected exactly one parity row for WI-990110".to_owned()
            }
            "malformed-close" => {
                seed.files
                    .insert(PathBuf::from(close), "{\"state\":".to_owned());
                format!("{}: malformed JSON:", root.join(close).display())
            }
            "missing-language" => {
                seed.files.remove(Path::new(&missing_work_doc)).unwrap();
                missing_regular_file(root, missing_work_doc)
            }
            "nondeleted" => {
                update_synthetic_json(
                    &mut seed.files,
                    refs["finalization"].as_str().unwrap(),
                    |json| json["receipt"]["result"]["disposition"] = json!("retained"),
                );
                "finalization chain digest or filename mismatch".to_owned()
            }
            "wrong-repository" => {
                update_synthetic_json(&mut seed.files, ".ai/project.json", |json| {
                    json["repositoryId"] = json!(cockpit_core::Digest::sha256_bytes(
                        b"synthetic foreign repository"
                    ))
                });
                "repository identity mismatch in archived Contract".to_owned()
            }
            "wrong-work-item" => {
                update_synthetic_json(&mut seed.files, verification, |json| {
                    json["receipt"]["workItemId"] = json!("WI-990111-synthetic-other")
                });
                "verification receipt identity or result mismatch".to_owned()
            }
            #[cfg(unix)]
            "symlink-evidence" => {
                let original = seed.files.remove(Path::new(verification)).unwrap();
                seed.files.insert(
                    PathBuf::from(".ai/evidence/synthetic-receipt.json"),
                    original,
                );
                missing_regular_file(root, verification)
            }
            _ => unreachable!(),
        };
        write_synthetic_inputs(root, &seed.files);
        #[cfg(unix)]
        if scenario == "symlink-evidence" {
            std::os::unix::fs::symlink("synthetic-receipt.json", root.join(verification)).unwrap();
        }
        let before = promotion_files(root);
        let output = run_native_document_promotion(root, WORK_ITEM);
        if scenario == "malformed-close" {
            assert_eq!(output.status.code(), Some(1), "{output:?}");
            assert!(output.stdout.is_empty(), "{output:?}");
            let diagnostic = String::from_utf8_lossy(&output.stderr);
            assert!(
                diagnostic.starts_with(&format!("closed Work Item promotion failed: {reason}")),
                "{diagnostic}"
            );
        } else {
            assert_promotion_rejected(&output, &reason, scenario);
        }
        let actual = promotion_files(root);
        assert_eq!(actual.regular, before.regular, "{scenario}");
        assert_eq!(actual.links, before.links, "{scenario}");
    }
}

#[test]
fn synthetic_cli_covers_document_policy_selection() {
    #[derive(Clone, Copy, Debug)]
    enum PolicyCase {
        Ordinary,
        BeforePolicy,
        RequiredMode,
        RequiredOperation,
        DeclaredDocs,
    }
    use PolicyCase::*;
    let english = format!("docs/work-items/{WORK_ITEM}.md");
    let japanese = format!("docs/work-items/{WORK_ITEM}.ja.md");
    let batch: &[&str] = &["--check-all"];
    let write: &[&str] = &["--work-item", WORK_ITEM];
    let check: &[&str] = &["--work-item", WORK_ITEM, "--check"];
    for (case, args, missing, excluded) in [
        (Ordinary, batch, None, 0),
        (Ordinary, write, Some(english.as_str()), 0),
        (BeforePolicy, batch, None, 1),
        (BeforePolicy, check, Some(english.as_str()), 0),
        (RequiredMode, batch, Some(english.as_str()), 0),
        (RequiredOperation, batch, Some(english.as_str()), 0),
        (DeclaredDocs, write, Some(japanese.as_str()), 0),
        (DeclaredDocs, batch, Some(japanese.as_str()), 0),
    ] {
        let mut seed = fixture();
        seed.files
            .retain(|path, _| !path.to_string_lossy().contains(".finalize"));
        if matches!(case, DeclaredDocs) {
            seed.files.remove(Path::new(&japanese)).unwrap();
        } else {
            seed.files
                .retain(|path, _| !path.starts_with("docs/work-items"));
            for (path, text) in &mut seed.files {
                if path.starts_with("docs/reference") {
                    *text = "# Synthetic parity\n".to_owned();
                }
            }
        }
        let refs = &seed.write_report["terminalEvidence"];
        update_synthetic_json(&mut seed.files, refs["close"].as_str().unwrap(), |json| {
            for key in [
                "resourceFinalizationHeadDigest",
                "resourceFinalizationHeadPath",
                "resourceFinalizationSequence",
            ] {
                json.as_object_mut().unwrap().remove(key);
            }
            json["structuredDecision"]["evidenceRefs"] = json!([refs["verification"]]);
        });
        let archive = refs["archive"].as_str().unwrap();
        let date = match case {
            BeforePolicy => "2000-02-02T00:00:00Z",
            RequiredOperation => "2000-02-03T00:00:00Z",
            _ => "2000-02-04T00:00:00Z",
        };
        update_synthetic_json(&mut seed.files, archive, |json| {
            json["resourceContext"] = Value::Null;
            json["createdAt"] = json!(date);
            json["mode"] = json!(match case {
                Ordinary => "implementation",
                DeclaredDocs => "docs",
                _ => "release",
            });
            match case {
                Ordinary => json["operation"] = json!("implementation.modify"),
                RequiredOperation => json["operation"] = json!("release.publish"),
                _ => {}
            }
            json["scope"] = match case {
                BeforePolicy => json!(["docs/reference/**"]),
                DeclaredDocs => seed.write_report["changedPaths"].clone(),
                _ => json!(["crates/example/src/lib.rs"]),
            };
        });
        let digest = cockpit_core::Digest::sha256_bytes(seed.files[Path::new(archive)].as_bytes());
        let manifest = format!(".ai/work-items/archive/{WORK_ITEM}.archive.json");
        update_synthetic_json(&mut seed.files, manifest, |json| {
            json["files"]["contractDigest"] = json!(digest)
        });
        if !matches!(case, DeclaredDocs) {
            let project: Value =
                serde_json::from_str(&seed.files[Path::new(".ai/project.json")]).unwrap();
            let repository = &project["repositoryId"];
            seed.files.insert(PathBuf::from(".ai/project/documentation-policy.json"), json!({
                "schemaVersion": 2, "repositoryId": repository, "defaultProjection": "derived",
                "effectiveFromContractCreatedAt": "2000-02-03T00:00:00Z",
                "requiredModes": ["docs", "documentation", "release"],
                "requiredOperations": ["documentation.modify", "release.publish"], "preserveExistingRegistrations": true,
            }).to_string());
            seed.files.insert(PathBuf::from(".ai/project/capabilities.json"), json!({
                "repositoryId": repository,
                "operationMappings": {"documentation.modify": ["documentation"], "implementation.modify": ["rust_implementation"], "release.publish": ["release_supply_chain"]},
            }).to_string());
        }
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        write_synthetic_inputs(root, &seed.files);
        let before = promotion_files(root);
        let output = run_promotion_case(root, args);
        if let Some(path) = missing {
            assert_promotion_rejected(&output, &missing_regular_file(root, path), case);
        } else {
            assert_promotion_report(&output, &batch_report(0, excluded, json!([])), case);
        }
        let actual = promotion_files(root);
        assert_eq!(actual.regular, before.regular, "{case:?}");
        assert_eq!(actual.links, before.links, "{case:?}");
    }
}

#[test]
fn native_selection_and_terminal_validation_cover_synthetic_records() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    fs::create_dir_all(root.join(".ai/decisions")).unwrap();
    fs::write(
        root.join(".ai/project.json"),
        r#"{"repositoryId":"synthetic-repository"}"#,
    )
    .unwrap();
    let empty = run_native_selection(root);
    assert_eq!(empty.status.code(), Some(0), "{empty:?}");
    let empty: Value = serde_json::from_slice(&empty.stdout).unwrap();
    assert_eq!(empty["value"]["workItems"], json!([]));

    let fixture = fixture();
    for (relative, text) in fixture.files {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let before = regular_file_bytes(root);
    let selected = run_native_selection(root);
    assert_eq!(selected.status.code(), Some(0), "{selected:?}");
    let selected: Value = serde_json::from_slice(&selected.stdout).unwrap();
    assert_eq!(selected["value"]["workItems"], json!([WORK_ITEM]));
    let terminal = run_native_terminal_check(root, WORK_ITEM);
    assert_eq!(terminal.status.code(), Some(0), "{terminal:?}");
    assert_eq!(regular_file_bytes(root), before);
    let evidence = fixture.write_report["terminalEvidence"]["verification"]
        .as_str()
        .unwrap();
    fs::remove_file(root.join(evidence)).unwrap();
    let before = regular_file_bytes(root);
    let rejected = run_native_terminal_check(root, WORK_ITEM);
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(rejected.stdout.is_empty(), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains(evidence),
        "{rejected:?}"
    );
    assert_eq!(regular_file_bytes(root), before);
}

#[test]
fn native_policy_preserves_default_explicit_and_foreign_binding_behavior() {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let identity = format!("sha256:{}", "a".repeat(64));
    let read = || run_native_promotion_command(root, &["--projection-policy"]);
    fs::create_dir_all(root.join(".ai/project")).unwrap();
    fs::write(
        root.join(".ai/project.json"),
        json!({"repositoryId": identity}).to_string(),
    )
    .unwrap();
    let defaults = read();
    assert!(defaults.status.success(), "{defaults:?}");
    let value: Value = serde_json::from_slice(&defaults.stdout).unwrap();
    assert!(
        value["value"]["requiredModes"]
            .as_array()
            .unwrap()
            .contains(&json!("release"))
    );
    assert!(
        value["value"]["requiredOperations"]
            .as_array()
            .unwrap()
            .contains(&json!("release.publish"))
    );
    assert_eq!(value["value"]["preserveExistingRegistrations"], true);
    let path = root.join(".ai/project/documentation-policy.json");
    let mut policy = json!({
        "schemaVersion": 1, "repositoryId": identity, "defaultProjection": "derived",
        "requiredModes": ["release"], "requiredOperations": ["release.publish"],
        "preserveExistingRegistrations": true
    });
    fs::write(&path, policy.to_string()).unwrap();
    fs::write(
        root.join(".ai/project/capabilities.json"),
        json!({
            "repositoryId": identity, "operationMappings": {"release.publish": ["release"]}
        })
        .to_string(),
    )
    .unwrap();
    let explicit = read();
    assert!(explicit.status.success(), "{explicit:?}");
    let value: Value = serde_json::from_slice(&explicit.stdout).unwrap();
    assert_eq!(value["value"]["requiredModes"], json!(["release"]));
    assert_eq!(
        value["value"]["requiredOperations"],
        json!(["release.publish"])
    );
    assert_eq!(value["value"]["preserveExistingRegistrations"], true);
    policy["repositoryId"] = json!("foreign");
    fs::write(path, policy.to_string()).unwrap();
    let rejected = read();
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("identity mismatch"),
        "{rejected:?}"
    );
}
