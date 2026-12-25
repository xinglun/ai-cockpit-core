#[allow(dead_code)]
#[path = "../../cockpit-repository/tests/support/declared_verification_fixture.rs"]
mod declared_verification_fixture;
use cockpit_repository as repository;
#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, path::Path, process::Command};

#[allow(dead_code)]
#[path = "../src/native_gate_host_capability.rs"]
mod native_gate_host_capability;
#[path = "../src/repository_gate_report/platform_requirement.rs"]
mod platform_requirement;

#[path = "support/governance_ordinary_regression.rs"]
mod ordinary;
#[path = "support/governance_ordinary_event_cases.rs"]
mod ordinary_event_cases;
#[path = "support/governance_provider_event_cases.rs"]
mod provider_event_cases;
#[path = "support/governance_recovery_report.rs"]
mod recovery_report;

mod fixture {
    include!("support/governance_integrity_fixture.rs");
    mod pending_parity {
        include!("support/pending_parity_fixture.rs");
    }
    pub(crate) fn prepare_pending_parity(
        spec: &std::path::Path,
        layout: &std::path::Path,
        output: &std::path::Path,
        renderer: &std::path::Path,
    ) -> Result<(), String> {
        pending_parity::prepare(spec, layout, output, renderer)
            .map_err(|error| format!("{error:#}"))
    }
}

fn main() {
    if std::env::args_os().skip(1).eq([
        "--exact",
        "pinned_fixture_cli::isolated_executable_copy::copy_child",
        "--ignored",
        "--test-threads=1",
        "--nocapture",
    ]) {
        pinned_fixture_cli::isolated_executable_copy::copy_child_from_environment()
            .expect("isolated executable copy");
        return;
    }
    let result = run();
    stable_fixture_cli::FIXTURE.with(|slot| drop(slot.borrow_mut().take()));
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
    let mut original = std::env::args_os().skip(1);
    if let (Some(mode), None) = (original.next(), original.next())
        && let Some(mode) = mode.to_str()
        && mode != "--pending-parity-regression"
    {
        println!("native governance fixture executed: {mode}");
    }
}

fn run() -> Result<(), String> {
    let mut arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if let [option] = arguments.as_slice()
        && option
            .to_str()
            .and_then(|value| value.strip_prefix("--test-threads="))
            .is_some_and(|value| value.parse::<std::num::NonZeroUsize>().is_ok())
    {
        arguments.clear();
    }
    if arguments.is_empty() {
        arguments.push("--pending-parity-regression".into());
    }
    if let [mode] = arguments.as_slice()
        && mode == native_gate_host_capability::EVENT_METADATA_MODE
    {
        if !native_gate_host_capability::NATIVE_HOSTED_SESSION_SUPPORTED {
            return Err(format!(
                "{}: this fixture requires the native hosted session on Linux or Windows",
                platform_requirement::NATIVE_HOSTED_SESSION_UNAVAILABLE,
            ));
        }
        return native_event_metadata_regression();
    }
    if let [mode] = arguments.as_slice()
        && mode == "--native-retirement-history-report-regression"
    {
        return native_retirement_history_report_regression();
    }
    if let [mode] = arguments.as_slice()
        && mode == "--native-late-parity-recovery-regression"
    {
        return recovery_report::runtime_late_parity_recovery();
    }
    if let [mode] = arguments.as_slice()
        && mode == "--native-retry-history-regression"
    {
        return recovery_report::runtime_trial_history_regression();
    }
    if let [mode] = arguments.as_slice()
        && mode == "--native-pending-recovery-regression"
    {
        return recovery_report::runtime_pending_lineage();
    }
    if let [mode] = arguments.as_slice()
        && mode == "--native-recovery-report-regression"
    {
        return recovery_report::run();
    }
    if let [mode, spec, layout, output, renderer] = arguments.as_slice()
        && mode == "--prepare-pending-parity"
    {
        let renderer = if renderer.is_empty() {
            std::path::Path::new(env!("CARGO_BIN_EXE_ai-cockpit"))
        } else {
            std::path::Path::new(renderer)
        };
        return fixture::prepare_pending_parity(
            spec.as_ref(),
            layout.as_ref(),
            output.as_ref(),
            renderer,
        );
    }
    if let Some((mode, options)) = arguments.split_first()
        && mode == "--pending-parity-regression"
    {
        let (source, options) = match options {
            [flag, source, options @ ..] if flag == "--fixture-source" => {
                (std::path::PathBuf::from(source), options)
            }
            _ => (
                std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
                options,
            ),
        };
        let renderer = match options {
            [] => std::path::Path::new(env!("CARGO_BIN_EXE_ai-cockpit")),
            [flag, binary] if flag == "--fixture-renderer" => std::path::Path::new(binary),
            _ => return Err("invalid pending parity regression arguments".into()),
        };
        let workspace = tempfile::Builder::new()
            .prefix("pending-parity-registry.")
            .tempdir()
            .map_err(|error| format!("create pending parity fixture workspace: {error}"))?;
        std::fs::write(
            workspace.path().join(".cockpit-test-fixture-root"),
            "cockpit synthetic fixture workspace v1\n",
        )
        .map_err(|error| format!("mark pending parity fixture workspace: {error}"))?;
        let fixtures = source.join("tests/ci/fixtures/governance-integrity");
        fixture::prepare_pending_parity(
            &fixtures.join("awaiting-merge-close.json"),
            &fixtures.join("parity_layout.json"),
            &workspace.path().join("valid-pending"),
            renderer,
        )?;
        check_pending_parity(workspace.path(), true)?;
        println!("pending parity registry regression passed");
        println!("native governance fixture executed: --pending-parity-regression");
        return Ok(());
    }
    if let [mode] = arguments.as_slice()
        && mode == "--native-lifecycle-regression"
    {
        return native_lifecycle_regression();
    }
    if let [mode] = arguments.as_slice()
        && mode == "--native-trilingual-projection-regression"
    {
        return native_trilingual_projection_regression();
    }
    if let [mode] = arguments.as_slice()
        && mode == "--native-trilingual-ledger-regression"
    {
        return native_trilingual_ledger_regression();
    }
    if let [mode] = arguments.as_slice()
        && mode == "--native-trilingual-ledger-recovery-regression"
    {
        return native_trilingual_ledger_recovery_regression();
    }
    if let [mode, workspace] = arguments.as_slice()
        && mode == "--check-pending-parity-schema"
    {
        return check_pending_parity(workspace.as_ref(), false);
    }
    fixture::run_from_args(arguments)
}

fn native_event_metadata_regression() -> Result<(), String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixtures = source.join("tests/ci/fixtures/governance-integrity");
    let workspace = tempfile::Builder::new()
        .prefix("governance-event-metadata.")
        .tempdir()
        .map_err(|error| format!("create governance event metadata workspace: {error}"))?;
    let workspace_root = workspace
        .path()
        .canonicalize()
        .map_err(|error| format!("resolve governance event metadata workspace: {error}"))?;
    fs::write(
        workspace_root.join(fixture::TEST_WORKSPACE_MARKER),
        fixture::TEST_WORKSPACE_MARKER_CONTENTS,
    )
    .map_err(|error| format!("mark governance event metadata workspace: {error}"))?;

    provider_event_cases::check_selected_release_finalization(&source, &fixtures, &workspace_root)?;

    let work_item = "WI-901-corrective-after-baseline";
    let ordinary_repository = workspace_root.join("ordinary-main-merge");
    let (first_parent, archive_commit, merge_head) =
        build_ordinary_merge_event_fixture(&fixtures, &ordinary_repository, work_item)?;

    check_ordinary_merge_event_case(
        &source,
        &ordinary_repository,
        work_item,
        "exact-merge",
        (Some(&first_parent), Some(&merge_head), "refs/heads/main"),
        ("awaiting_merge_close", false),
    )?;
    check_ordinary_merge_event_case(
        &source,
        &ordinary_repository,
        work_item,
        "archive-already-in-before",
        (Some(&archive_commit), Some(&merge_head), "refs/heads/main"),
        ("closure_missing", true),
    )?;
    check_ordinary_merge_event_case(
        &source,
        &ordinary_repository,
        work_item,
        "missing-before",
        (None, Some(&merge_head), "refs/heads/main"),
        ("closure_missing", true),
    )?;
    check_ordinary_merge_event_case(
        &source,
        &ordinary_repository,
        work_item,
        "empty-before",
        (Some(""), Some(&merge_head), "refs/heads/main"),
        ("closure_missing", true),
    )?;
    check_ordinary_merge_event_case(
        &source,
        &ordinary_repository,
        work_item,
        "mismatched-sha",
        (
            Some(&first_parent),
            Some(&"0".repeat(40)),
            "refs/heads/main",
        ),
        ("closure_missing", true),
    )?;
    check_ordinary_merge_event_case(
        &source,
        &ordinary_repository,
        work_item,
        "missing-sha",
        (Some(&first_parent), None, "refs/heads/main"),
        ("closure_missing", true),
    )?;
    check_ordinary_merge_event_case(
        &source,
        &ordinary_repository,
        work_item,
        "empty-sha",
        (Some(&first_parent), Some(""), "refs/heads/main"),
        ("closure_missing", true),
    )?;
    check_ordinary_merge_event_case(
        &source,
        &ordinary_repository,
        work_item,
        "wrong-default-branch",
        (Some(&first_parent), Some(&merge_head), "refs/heads/release"),
        ("closure_missing", true),
    )?;
    ordinary_event_cases::check_push_topologies(
        &source,
        &ordinary_repository,
        work_item,
        &first_parent,
        &archive_commit,
        &merge_head,
    )?;
    ordinary_event_cases::check_pull_request_events(&source, &fixtures, &workspace_root)?;
    provider_event_cases::check_provider_event_cases(&source, &fixtures, &workspace_root)?;

    println!("native release-tag, push and pull-request governance regression passed");
    Ok(())
}

fn build_ordinary_merge_event_fixture(
    fixtures: &Path,
    repository: &Path,
    work_item: &str,
) -> Result<(String, String, String), String> {
    fixture::build_fixture(
        &fixtures.join("awaiting-merge-close.json"),
        &fixtures.join("parity_layout.json"),
        repository,
    )?;
    run_fixture_git(repository, &["checkout", "main"])?;

    let contract_path = repository
        .join(".ai/work-items/archive")
        .join(format!("{work_item}.contract.json"));
    let mut contract = read_json_value(&contract_path, "read ordinary archived Contract")?;
    contract
        .as_object_mut()
        .ok_or_else(|| "ordinary archived Contract must be an object".to_owned())?
        .remove("resourceContext");
    write_json_value(
        &contract_path,
        &contract,
        "write ordinary archived Contract",
    )?;
    remove_projection_if_present(
        &repository
            .join(".ai/decisions")
            .join(format!("{work_item}.finalize.json")),
    )?;
    for id in ["WI-900-release-v9-9-9", work_item] {
        provider_event_cases::bind_provider_fixture_archive(repository, id)?;
    }
    commit_fixture_changes(repository, "fixture ordinary archived contract")?;
    let archive_commit = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;

    for relative in [
        format!(".ai/work-items/archive/{work_item}.archive.json"),
        format!(".ai/work-items/archive/{work_item}.contract.json"),
        format!(".ai/work-items/archive/{work_item}.outcome.json"),
        format!(".ai/work-items/archive/{work_item}.summary.json"),
        format!(".ai/evidence/{work_item}.verification.json"),
        format!("docs/work-items/{work_item}.md"),
        format!("docs/work-items/{work_item}.zh-CN.md"),
        format!("docs/work-items/{work_item}.ja.md"),
    ] {
        remove_projection_if_present(&repository.join(relative))?;
    }
    remove_parity_projection_rows(repository, "WI-901")?;
    commit_fixture_changes(repository, "fixture base without ordinary archive")?;
    let first_parent = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;

    run_fixture_git(repository, &["checkout", "-qb", "codex/ordinary-archive"])?;
    let restore_paths = [
        format!(".ai/work-items/archive/{work_item}.archive.json"),
        format!(".ai/work-items/archive/{work_item}.contract.json"),
        format!(".ai/work-items/archive/{work_item}.outcome.json"),
        format!(".ai/work-items/archive/{work_item}.summary.json"),
        format!(".ai/evidence/{work_item}.verification.json"),
        format!("docs/work-items/{work_item}.md"),
        format!("docs/work-items/{work_item}.zh-CN.md"),
        format!("docs/work-items/{work_item}.ja.md"),
        "docs/reference/reference-parity.md".to_owned(),
        "docs/reference/reference-parity.zh-CN.md".to_owned(),
        "docs/reference/reference-parity.ja.md".to_owned(),
    ];
    let mut checkout = vec![
        "checkout".to_owned(),
        archive_commit.clone(),
        "--".to_owned(),
    ];
    checkout.extend(restore_paths.iter().cloned());
    run_fixture_git_owned(repository, &checkout)?;
    let mut add = vec!["add".to_owned()];
    add.extend(restore_paths);
    run_fixture_git_owned(repository, &add)?;
    run_fixture_git(
        repository,
        &["commit", "-qm", "fixture adds ordinary archived Work Item"],
    )?;
    run_fixture_git(repository, &["checkout", "main"])?;
    run_fixture_git(
        repository,
        &[
            "merge",
            "--no-ff",
            "-m",
            "fixture ordinary archive merge",
            "codex/ordinary-archive",
        ],
    )?;
    let merge_line = run_fixture_git_output(repository, &["rev-list", "--parents", "-n1", "HEAD"])?;
    let parents = merge_line.split_whitespace().collect::<Vec<_>>();
    if parents.len() != 3 || parents[1] != first_parent {
        return Err(format!(
            "ordinary fixture expected two-parent merge from {first_parent}, got {merge_line}"
        ));
    }
    Ok((first_parent, archive_commit, parents[0].to_owned()))
}

fn check_ordinary_merge_event_case(
    source: &Path,
    repository: &Path,
    work_item: &str,
    case: &str,
    (before, advertised_sha, reference): (Option<&str>, Option<&str>, &str),
    (expected_lifecycle, expects_missing_terminal): (&str, bool),
) -> Result<(), String> {
    let merge_head = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;
    let first_parent = run_fixture_git_output(repository, &["rev-parse", "HEAD^1"])?;
    let report_path = repository
        .join("target")
        .join(format!("{case}-native.json"));
    let mut command = provider_event_cases::native_provider_push_command(
        source,
        repository,
        &report_path,
        &first_parent,
        &merge_head,
    )?;
    if let Some(revision) = advertised_sha {
        command.env("GITHUB_SHA", revision);
    } else {
        command.env_remove("GITHUB_SHA");
    }
    command.env("GITHUB_REF", reference);
    if before != Some(first_parent.as_str()) {
        let event_file = repository.join("target/provider-event.json");
        let mut event = read_json_value(&event_file, "read bound fixture event")?;
        if let Some(before) = before {
            event["before"] = json!(before);
        } else {
            event
                .as_object_mut()
                .ok_or("expected a fixture event object")?
                .remove("before");
        }
        write_json_value(&event_file, &event, "write incomplete fixture event")?;
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if before != Some(first_parent.as_str())
        || advertised_sha != Some(merge_head.as_str())
        || reference != "refs/heads/main"
    {
        if output.status.code() != Some(1)
            || !String::from_utf8_lossy(&output.stderr)
                .contains("hosted archive event and tested commits are inconsistent")
            || report_path.exists()
        {
            return Err(format!(
                "{case}: unbound event must fail before reporting: {output:?}"
            ));
        }
        return Ok(());
    }
    let expected_code = if expects_missing_terminal { 1 } else { 0 };
    if output.status.code() != Some(expected_code) {
        return Err(format!(
            "ordinary merge event {case} expected exit {expected_code}, got {:?}: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let report = read_governance_report(&report_path).map_err(|error| {
        format!(
            "{case}: {error}: {}",
            String::from_utf8_lossy(&output.stderr)
        )
    })?;
    let expected_finding = expects_missing_terminal.then_some("missing_terminal_decision");
    check_governance_findings(&report, expected_finding, case)?;
    let expected_report_state = if expects_missing_terminal {
        "failed"
    } else {
        "passed"
    };
    if report["state"] != expected_report_state {
        return Err(format!(
            "ordinary merge event {case} expected report state {expected_report_state}, got {}",
            report["state"]
        ));
    }
    check_report_lifecycle_state(&report, work_item, expected_lifecycle, case)?;
    let has_missing_terminal = report["findings"].as_array().is_some_and(|findings| {
        findings.iter().any(|finding| {
            finding["workItemId"] == work_item && finding["code"] == "missing_terminal_decision"
        })
    });
    if has_missing_terminal != expects_missing_terminal {
        return Err(format!(
            "ordinary merge event {case} missing-terminal finding expected {expects_missing_terminal}, got {has_missing_terminal}"
        ));
    }
    Ok(())
}

fn native_retirement_history_report_regression() -> Result<(), String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixtures = source.join("tests/ci/fixtures/governance-integrity");
    let workspace = tempfile::Builder::new()
        .prefix("governance-retirement-history-report.")
        .tempdir()
        .map_err(|error| format!("create retirement history fixture workspace: {error}"))?;
    fs::write(
        workspace.path().join(fixture::TEST_WORKSPACE_MARKER),
        fixture::TEST_WORKSPACE_MARKER_CONTENTS,
    )
    .map_err(|error| format!("mark retirement history fixture workspace: {error}"))?;

    let work_item = "WI-900-release-v9-9-9";
    for (disposition, lifecycle) in [("integrated", "retired"), ("replaced", "replaced")] {
        let repository = workspace.path().join(disposition);
        fixture::build_fixture(
            &fixtures.join("valid.json"),
            &fixtures.join("parity_layout.json"),
            &repository,
        )?;
        configure_retirement_fixture(&repository, work_item, disposition)?;
        bind_fixture_prior_archive(&repository)?;
        let report_name = "target/retirement-governance.json";
        let report_path = repository.join(report_name);
        let output = native_archived_governance_command(&repository, report_name)
            .output()
            .map_err(|error| format!("run native retirement governance: {error}"))?;
        if output.status.code() != Some(0) {
            return Err(format!(
                "valid {disposition} retirement expected exit 0, got {:?}: {}",
                output.status.code(),
                String::from_utf8_lossy(&output.stderr)
            ));
        }
        let report = read_governance_report(&report_path)?;
        check_governance_findings(&report, None, disposition)?;
        check_report_lifecycle_state(&report, work_item, lifecycle, disposition)?;
        let item = find_governance_inventory_item(&report, work_item)?;
        if item["classification"] != "current_release_cycle"
            || item["decisionPath"] != format!(".ai/decisions/{work_item}.retirement.json")
        {
            return Err(format!(
                "valid {disposition} retirement report has incorrect classification or decision path: {item}"
            ));
        }
        let documents = read_retirement_parity_documents(&repository, work_item)?;
        if disposition == "replaced" {
            check_retirement_parity_failures(&repository, work_item, &documents)?;
        }
    }

    check_retirement_receipt_failures(workspace.path(), &fixtures, work_item)?;

    let current_repository = workspace.path().join("current-archive-classification");
    fixture::build_fixture(
        &fixtures.join("archive-timestamp-current.json"),
        &fixtures.join("parity_layout.json"),
        &current_repository,
    )?;
    check_fixture_pending_registry(&current_repository, "archive-timestamp-current")?;
    let current_report = "target/current-archive-classification-report.json";
    let current_report_path = current_repository.join(current_report);
    let current_output = native_archived_governance_command(&current_repository, current_report)
        .output()
        .map_err(|error| format!("launch current archive classification: {error}"))?;
    if current_output.status.code() != Some(0) {
        return Err(format!(
            "current archive classification expected exit 0, got {:?}: {}",
            current_output.status.code(),
            String::from_utf8_lossy(&current_output.stderr)
        ));
    }
    let current_report = read_governance_report(&current_report_path)?;
    check_governance_findings(&current_report, None, "current archive classification")?;
    let current_item =
        find_governance_inventory_item(&current_report, "WI-901-corrective-after-baseline")?;
    if current_item["classification"] != "current_release_cycle" {
        return Err(format!(
            "archive timestamp in current release cycle was classified as {}",
            current_item["classification"]
        ));
    }

    let historical_repository = workspace.path().join("historical-exemption");
    fixture::build_fixture(
        &fixtures.join("historical-exemption.json"),
        &fixtures.join("parity_layout.json"),
        &historical_repository,
    )?;
    check_fixture_pending_registry(&historical_repository, "historical-exemption")?;
    let historical_report = "target/historical-exemption-report.json";
    let historical_output =
        native_archived_governance_command(&historical_repository, historical_report)
            .output()
            .map_err(|error| format!("launch historical archive classification: {error}"))?;
    if historical_output.status.code() != Some(1) {
        return Err(format!(
            "unverifiable historical archives expected exit 1: {historical_output:?}"
        ));
    }
    let historical_report = read_governance_report(&historical_repository.join(historical_report))?;
    check_governance_findings(
        &historical_report,
        Some("historical_archive_evidence_unavailable"),
        "unverifiable historical archives",
    )?;
    for historical_item in ["WI-100-release-v1-0-0", "WI-100-release-v1-0-0-retry"] {
        let item = find_governance_inventory_item(&historical_report, historical_item)?;
        if item["classification"] != "historical" || item["lifecycleState"] != "unknown" {
            return Err(format!(
                "unverifiable archive must remain historical and unknown: {item}"
            ));
        }
        check_trilingual_findings_present(
            &historical_report,
            historical_item,
            &[(
                "historical_archive_evidence_unavailable",
                &format!(".ai/work-items/archive/{historical_item}.contract.json"),
            )],
            "unverifiable historical archive",
        )?;
    }

    let work_item = "WI-901-corrective-after-baseline";
    let enrichment_repository = workspace.path().join("postarchive-enrichment");
    let staged = workspace.path().join("postarchive-enrichment-staged");
    prepare_current_prearchive_fixture(&fixtures, &enrichment_repository, &staged, work_item)?;
    append_prearchive_parity_rows(&enrichment_repository, work_item)?;
    commit_fixture_changes(&enrichment_repository, "register parity before archive")?;
    advance_current_prearchive_fixture(&enrichment_repository, &staged, work_item)?;
    append_fixture_close_decision(&enrichment_repository, work_item)?;
    commit_fixture_changes(&enrichment_repository, "close registered parity Work Item")?;
    append_archived_parity_supplement(&enrichment_repository, work_item)?;
    commit_fixture_changes(&enrichment_repository, "supplement archived parity row")?;

    let enrichment_report = run_registered_attached_governance_gate(
        &enrichment_repository,
        "postarchive-enrichment",
        0,
    )?;
    check_governance_findings(&enrichment_report, None, "postarchive parity supplement")?;
    check_report_lifecycle_state(
        &enrichment_report,
        work_item,
        "closed",
        "postarchive parity supplement",
    )?;
    for suffix in ["", ".zh-CN", ".ja"] {
        let path = enrichment_repository
            .join("docs/reference")
            .join(format!("reference-parity{suffix}.md"));
        let text = fs::read_to_string(&path).map_err(|error| {
            format!(
                "read enriched parity projection {}: {error}",
                path.display()
            )
        })?;
        if !text.lines().any(|line| {
            line.starts_with("| WI-901 ")
                && line.contains("post-archive evidence projection enrichment")
        }) {
            return Err(format!(
                "postarchive supplement is missing from {}",
                path.display()
            ));
        }
    }

    println!("native retirement and historical report regression passed");
    Ok(())
}

const RETIREMENT_PARITY_DOCUMENTS: [&str; 3] = [
    "docs/reference/reference-parity.md",
    "docs/reference/reference-parity.zh-CN.md",
    "docs/reference/reference-parity.ja.md",
];

fn read_retirement_parity_documents(
    repository: &Path,
    work_item: &str,
) -> Result<Vec<(&'static str, String)>, String> {
    let evidence = format!(".ai/evidence/{work_item}.verification.json");
    let close = format!(".ai/decisions/{work_item}.close.json");
    let retirement = format!(".ai/decisions/{work_item}.retirement.json");
    RETIREMENT_PARITY_DOCUMENTS
        .into_iter()
        .map(|relative| {
            let text = fs::read_to_string(repository.join(relative))
                .map_err(|error| format!("read retirement projection {relative}: {error}"))?;
            let row = retirement_parity_row(&text, relative, work_item)?;
            if !row.contains(&retirement)
                || !row.contains("not_verified")
                || row.contains(&evidence)
                || row.contains(&close)
            {
                return Err(format!(
                    "incorrect retirement projection in {relative}: {row}"
                ));
            }
            Ok((relative, text))
        })
        .collect()
}

fn retirement_parity_row<'a>(
    text: &'a str,
    relative: &str,
    work_item: &str,
) -> Result<&'a str, String> {
    let short_id = work_item.split('-').take(2).collect::<Vec<_>>().join("-");
    let row_prefix = format!("| {short_id} ");
    let mut rows = text.lines().filter(|line| line.starts_with(&row_prefix));
    match (rows.next(), rows.next()) {
        (Some(row), None) => Ok(row),
        _ => Err(format!("expected exactly one {short_id} row in {relative}")),
    }
}

fn check_retirement_parity_failures(
    repository: &Path,
    work_item: &str,
    documents: &[(&str, String)],
) -> Result<(), String> {
    let evidence = format!(".ai/evidence/{work_item}.verification.json");
    for (relative, original) in documents {
        let row = retirement_parity_row(original, relative, work_item)?;
        let prefix = row
            .strip_suffix('|')
            .ok_or_else(|| format!("retirement row in {relative} is incomplete"))?;
        let contradiction = format!("{prefix}; `{evidence}` |");
        fs::write(
            repository.join(relative),
            original.replacen(row, &contradiction, 1),
        )
        .map_err(|error| format!("add contradictory evidence to {relative}: {error}"))?;
    }
    let case = "retired-claims-verification";
    let report = retirement_failure_report(repository, case)?;
    let expected = RETIREMENT_PARITY_DOCUMENTS.map(|relative| {
        (
            "retirement_projection_claims_verification_evidence",
            relative,
        )
    });
    check_trilingual_findings_present(&report, work_item, &expected, case)?;

    for (case, missing_documents) in [
        ("retired-missing-en", &RETIREMENT_PARITY_DOCUMENTS[0..1]),
        ("retired-missing-zh", &RETIREMENT_PARITY_DOCUMENTS[1..2]),
        ("retired-missing-ja", &RETIREMENT_PARITY_DOCUMENTS[2..3]),
        ("retired-missing-all", &RETIREMENT_PARITY_DOCUMENTS[..]),
    ] {
        for (relative, original) in documents {
            let path = repository.join(relative);
            let write = if missing_documents.contains(relative) {
                let row = retirement_parity_row(original, relative, work_item)?;
                let retained = original
                    .lines()
                    .filter(|line| *line != row)
                    .collect::<Vec<_>>()
                    .join("\n");
                fs::write(path, format!("{retained}\n"))
            } else {
                fs::write(path, original)
            };
            write.map_err(|error| format!("prepare {relative} for {case}: {error}"))?;
        }
        let report = retirement_failure_report(repository, case)?;
        let expected = missing_documents
            .iter()
            .map(|&relative| ("missing_parity_entry", relative))
            .collect::<Vec<_>>();
        check_trilingual_findings_present(&report, work_item, &expected, case)?;
    }
    Ok(())
}

fn check_retirement_receipt_failures(
    workspace: &Path,
    fixtures: &Path,
    work_item: &str,
) -> Result<(), String> {
    let spec = fixtures.join("valid.json");
    let layout = fixtures.join("parity_layout.json");
    let relative = format!(".ai/decisions/{work_item}.retirement.json");
    let close = format!(".ai/decisions/{work_item}.close.json");
    let case = "retired-invalid";
    let invalid = workspace.join(case);
    fixture::build_fixture(&spec, &layout, &invalid)?;
    configure_retirement_records(&invalid, work_item, "integrated")?;
    let receipt_path = invalid.join(&relative);
    let mut receipt = read_json_value(&receipt_path, "read fixture retirement receipt")?;
    receipt["repositoryId"] = json!(format!("sha256:{}", "f".repeat(64)));
    write_json_value(&receipt_path, &receipt, "write misbound retirement receipt")?;
    let report = retirement_failure_report(&invalid, case)?;
    check_trilingual_findings_present(
        &report,
        work_item,
        &[("invalid_retirement_receipt", &relative)],
        case,
    )?;
    let findings = report["findings"]
        .as_array()
        .ok_or_else(|| format!("governance {case} report has no findings array"))?;
    if findings
        .iter()
        .any(|finding| finding["code"] == "missing_terminal_decision")
    {
        return Err(format!(
            "misbound retirement must report its receipt failure without requiring ordinary closure: {findings:?}"
        ));
    }

    let case = "retired-missing-receipt";
    let missing = workspace.join(case);
    fixture::build_fixture(&spec, &layout, &missing)?;
    write_retirement_manifest(&missing, work_item, "integrated")?;
    let evidence = format!(".ai/evidence/{work_item}.verification.json");
    if !missing.join(&evidence).is_file()
        || !missing.join(&close).is_file()
        || missing.join(&relative).exists()
    {
        return Err(format!(
            "{case} must retain verification and close evidence without a retirement receipt"
        ));
    }
    let report = retirement_failure_report(&missing, case)?;
    check_trilingual_findings_present(
        &report,
        work_item,
        &[("missing_retirement_receipt", &relative)],
        case,
    )
}

fn retirement_failure_report(repository: &Path, case: &str) -> Result<Value, String> {
    let relative = format!("target/{case}-report.json");
    let report_path = repository.join(&relative);
    let output = native_archived_governance_command(repository, &relative)
        .output()
        .map_err(|error| format!("launch native retirement check {case}: {error}"))?;
    if output.status.code() != Some(1) {
        return Err(format!(
            "governance {case} expected exit 1, got {:?}: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    read_governance_report(&report_path)
}

fn native_lifecycle_regression() -> Result<(), String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixtures = source.join("tests/ci/fixtures/governance-integrity");
    let workspace = tempfile::Builder::new()
        .prefix("governance-lifecycle.")
        .tempdir()
        .map_err(|error| format!("create governance lifecycle fixture workspace: {error}"))?;
    fs::write(
        workspace.path().join(fixture::TEST_WORKSPACE_MARKER),
        fixture::TEST_WORKSPACE_MARKER_CONTENTS,
    )
    .map_err(|error| format!("mark governance lifecycle fixture workspace: {error}"))?;

    let cases = [
        ("valid", None),
        ("missing-work-item", Some("missing_work_item")),
        ("missing-evidence", Some("missing_evidence")),
        ("missing-close", Some("missing_terminal_decision")),
        ("unknown-issue", Some("unknown_problem")),
        ("ambiguous-current", Some("ambiguous_short_id")),
        ("invalid-outcome", Some("invalid_outcome")),
    ];
    let mut valid_repository = None;
    let mut valid_report = None;
    for (name, expected_finding) in cases {
        let repository = workspace.path().join(name);
        fixture::build_fixture(
            &fixtures.join(format!("{name}.json")),
            &fixtures.join("parity_layout.json"),
            &repository,
        )?;
        if name == "valid" {
            bind_fixture_prior_archive(&repository)?;
        }
        check_fixture_pending_registry(&repository, name)?;
        let report = check_lifecycle_case(&repository, name, expected_finding)?;
        if name == "valid" {
            if report["state"] != "passed"
                || !report["inventory"].as_array().is_some_and(|inventory| {
                    inventory
                        .iter()
                        .any(|item| item["workItemId"] == "WI-900-release-v9-9-9")
                })
            {
                return Err(format!(
                    "valid governance lifecycle report is incomplete: {report}"
                ));
            }
            valid_report = Some(repository.join("target/governance-integrity-report.json"));
            valid_repository = Some(repository);
        }
    }

    let valid_repository = valid_repository.ok_or("valid lifecycle fixture was not run")?;
    let valid_report = valid_report.ok_or("valid lifecycle report was not written")?;
    let repeated_relative = "target/valid-report-repeat.json";
    let repeated_report = valid_repository.join(repeated_relative);
    let repeated = native_archived_governance_command(&valid_repository, repeated_relative)
        .output()
        .map_err(|error| format!("repeat native governance report: {error}"))?;
    if repeated.status.code() != Some(0) {
        return Err(format!(
            "repeated valid governance lifecycle expected exit 0, got {:?}: {}",
            repeated.status.code(),
            String::from_utf8_lossy(&repeated.stderr)
        ));
    }
    let first = fs::read(&valid_report)
        .map_err(|error| format!("read first valid governance report: {error}"))?;
    let second = fs::read(&repeated_report)
        .map_err(|error| format!("read repeated valid governance report: {error}"))?;
    if first != second {
        return Err("identical governance snapshots produced different report bytes".into());
    }
    ordinary::check_default_writer_expectations(&first)?;

    let close_path = valid_repository.join(".ai/decisions/WI-900-release-v9-9-9.close.json");
    let mut close = read_json_value(&close_path, "read fixture close decision")?;
    close["humanDecision"] = json!("confirmed");
    close["structuredDecision"]["decision"] = json!("confirmed");
    write_json_value(
        &close_path,
        &close,
        "write confirmed fixture close decision",
    )?;
    let confirmed = check_lifecycle_case(&valid_repository, "confirmed-decision", None)?;
    check_report_lifecycle_state(
        &confirmed,
        "WI-900-release-v9-9-9",
        "closed",
        "confirmed-decision",
    )?;

    let dynamic_id = "WI-999-release-v9-9-9-extra";
    let mut dynamic = read_json_value(&fixtures.join("valid.json"), "read dynamic fixture base")?;
    dynamic["workItems"]
        .as_array_mut()
        .ok_or("dynamic fixture base must contain Work Items")?
        .push(json!({"id": dynamic_id, "classification": "current_release"}));
    let dynamic_spec = workspace.path().join("dynamic.json");
    write_json_value(&dynamic_spec, &dynamic, "write dynamic Work Item fixture")?;
    let dynamic_repository = workspace.path().join("dynamic");
    fixture::build_fixture(
        &dynamic_spec,
        &fixtures.join("parity_layout.json"),
        &dynamic_repository,
    )?;
    bind_fixture_prior_archive(&dynamic_repository)?;
    let dynamic = check_lifecycle_case(&dynamic_repository, "dynamic-inventory", None)?;
    find_governance_inventory_item(&dynamic, dynamic_id)?;

    ordinary::check(&fixtures, workspace.path())?;
    println!("native governance lifecycle and report regression passed");
    Ok(())
}

fn bind_fixture_prior_archive(repository: &Path) -> Result<(), String> {
    let id = "WI-100-release-v1-0-0";
    let relative = format!(".ai/work-items/archive/{id}.contract.json");
    let contract_path = repository.join(&relative);
    let contract = read_json_value(&contract_path, "read earlier-cycle fixture Contract")?;
    let bytes = fs::read(&contract_path).map_err(|error| error.to_string())?;
    write_json_value(
        &repository.join(format!(".ai/work-items/archive/{id}.archive.json")),
        &json!({
            "workItemId": id, "repositoryId": contract["repositoryId"],
            "createdAt": contract["createdAt"], "state": "archived",
            "files": {"contractPath": relative, "contractDigest": sha256_digest(&bytes)},
        }),
        "bind the earlier-cycle fixture archive",
    )
}

fn check_fixture_pending_registry(repository: &Path, name: &str) -> Result<(), String> {
    let registry = repository.join("docs/reference/pending-parity-registry.json");
    let metadata = fs::symlink_metadata(&registry)
        .map_err(|error| format!("{name}: inspect registry: {error}"))?;
    if !metadata.is_file()
        || read_json_value(&registry, "read fixture registry")?
            != json!({"schemaVersion": 1, "entries": []})
    {
        return Err(format!(
            "{name}: expected an empty regular pending-parity registry"
        ));
    }
    Ok(())
}

fn check_lifecycle_case(
    repository: &Path,
    name: &str,
    expected_finding: Option<&str>,
) -> Result<Value, String> {
    let expected_exit = i32::from(expected_finding.is_some());
    let relative = "target/governance-integrity-report.json";
    let output = native_archived_governance_command(repository, relative)
        .output()
        .map_err(|error| format!("launch native governance lifecycle check: {error}"))?;
    let report_path = repository.join(relative);
    if output.status.code() != Some(expected_exit) {
        return Err(format!(
            "governance lifecycle {name}: expected exit {expected_exit}, got {:?}: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    let report = read_governance_report(&report_path)?;
    check_governance_findings(&report, expected_finding, name)?;
    Ok(report)
}

fn native_archived_governance_command(repository: &Path, report: &str) -> Command {
    native_governance_command(repository, report, "archived-attached")
}

fn native_governance_command(repository: &Path, report: &str, scope: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ai-cockpit"));
    command
        .args([
            "__governance-integrity-source-only",
            "--scope",
            scope,
            "--repo",
        ])
        .arg(repository)
        .args(["--report", report]);
    clear_governance_event_context(&mut command);
    command
}

fn native_trilingual_projection_regression() -> Result<(), String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixtures = source.join("tests/ci/fixtures/governance-integrity");
    let workspace = tempfile::Builder::new()
        .prefix("governance-trilingual-projection.")
        .tempdir()
        .map_err(|error| format!("create trilingual projection workspace: {error}"))?;
    fs::write(
        workspace.path().join(fixture::TEST_WORKSPACE_MARKER),
        fixture::TEST_WORKSPACE_MARKER_CONTENTS,
    )
    .map_err(|error| format!("mark trilingual projection workspace: {error}"))?;

    let work_item = "WI-900-release-v9-9-9";
    let active_spec = workspace.path().join("active-projection.json");
    write_json_value(
        &active_spec,
        &json!({
            "currentRelease": "9.9.9",
            "workItems": [{ "classification": "current_release", "id": work_item }],
        }),
        "write active projection fixture specification",
    )?;
    let mixed_repository = workspace.path().join("mixed-projection");
    fixture::build_fixture(
        &fixtures.join("valid.json"),
        &fixtures.join("parity_layout.json"),
        &mixed_repository,
    )?;
    prepare_active_parity_projection(&mixed_repository, work_item)?;
    write_active_work_item_documents(&mixed_repository, work_item)?;
    let report = "target/mixed-projection-report.json";
    let output = native_archived_governance_command(&mixed_repository, report)
        .output()
        .map_err(|error| format!("launch mixed trilingual projection check: {error}"))?;
    if output.status.code() != Some(1) {
        return Err(format!(
            "unverifiable historical projection expected exit 1: {output:?}"
        ));
    }
    check_trilingual_findings(
        &read_governance_report(&mixed_repository.join(report))?,
        "WI-100-release-v1-0-0",
        &[(
            "historical_archive_evidence_unavailable",
            ".ai/work-items/archive/WI-100-release-v1-0-0.contract.json",
        )],
        "mixed projection with unverifiable archive",
    )?;

    let repository = workspace.path().join("active-parity");
    fixture::build_fixture(
        &active_spec,
        &fixtures.join("parity_layout.json"),
        &repository,
    )?;
    prepare_active_parity_projection(&repository, work_item)?;

    let check_projection = |repository: &Path, report: &str, expected, case: &str| {
        let output = native_governance_command(repository, report, "active-attached")
            .output()
            .map_err(|error| format!("launch native trilingual projection check: {error}"))?;
        if output.status.code() != Some(expected) {
            return Err(format!("{case} expected exit {expected}: {output:?}"));
        }
        read_governance_report(&repository.join(report))
            .map_err(|error| format!("{case}: {error}: {output:?}"))
    };

    let missing = check_projection(
        &repository,
        "target/missing-documents-report.json",
        1,
        "missing trilingual projections",
    )?;
    check_trilingual_findings(
        &missing,
        work_item,
        &[
            (
                "missing_work_item_document",
                "docs/work-items/WI-900-release-v9-9-9.ja.md",
            ),
            (
                "missing_work_item_document",
                "docs/work-items/WI-900-release-v9-9-9.md",
            ),
            (
                "missing_work_item_document",
                "docs/work-items/WI-900-release-v9-9-9.zh-CN.md",
            ),
        ],
        "missing trilingual documents",
    )?;

    write_active_work_item_documents(&repository, work_item)?;
    let valid = check_projection(
        &repository,
        "target/valid-documents-report.json",
        0,
        "valid trilingual projections",
    )?;
    check_trilingual_findings(&valid, work_item, &[], "valid trilingual documents")?;

    let chinese_document = work_item_document_path(&repository, work_item, ".zh-CN");
    fs::write(&chinese_document, "malformed projection\n")
        .map_err(|error| format!("write malformed Chinese Work Item projection: {error}"))?;
    let malformed = check_projection(
        &repository,
        "target/malformed-document-report.json",
        1,
        "malformed Chinese projection",
    )?;
    check_trilingual_findings(
        &malformed,
        work_item,
        &[(
            "invalid_work_item_document",
            "docs/work-items/WI-900-release-v9-9-9.zh-CN.md",
        )],
        "malformed Chinese document",
    )?;

    #[cfg(any(unix, windows))]
    {
        write_active_work_item_documents(&repository, work_item)?;
        let chinese_document = work_item_document_path(&repository, work_item, ".zh-CN");
        fs::remove_file(&chinese_document)
            .map_err(|error| format!("remove Chinese Work Item projection: {error}"))?;
        let target = format!("{work_item}.md");
        #[cfg(unix)]
        let link = std::os::unix::fs::symlink(&target, &chinese_document);
        #[cfg(windows)]
        let link = std::os::windows::fs::symlink_file(&target, &chinese_document);
        link.map_err(|error| format!("create synthetic Chinese projection symlink: {error}"))?;
        let symlink = check_projection(
            &repository,
            "target/symlink-document-report.json",
            1,
            "symlinked Chinese projection",
        )?;
        check_trilingual_findings(
            &symlink,
            work_item,
            &[(
                "missing_work_item_document",
                "docs/work-items/WI-900-release-v9-9-9.zh-CN.md",
            )],
            "symlinked Chinese document",
        )?;
    }

    let nonparity_repository = workspace.path().join("active-code");
    fixture::build_fixture(
        &active_spec,
        &fixtures.join("parity_layout.json"),
        &nonparity_repository,
    )?;
    prepare_active_parity_projection(&nonparity_repository, work_item)?;
    set_active_work_item_scope(
        &nonparity_repository,
        work_item,
        "crates/example/src/lib.rs",
        "The bounded code change passes its tests.",
    )?;
    remove_parity_projection_rows(&nonparity_repository, "WI-900")?;
    let nonparity = check_projection(
        &nonparity_repository,
        "target/nonparity-document-report.json",
        0,
        "ordinary active code Work Item",
    )?;
    check_trilingual_findings(&nonparity, work_item, &[], "ordinary active code Work Item")?;
    let nonparity_item = nonparity["inventory"]
        .as_array()
        .and_then(|inventory| {
            inventory
                .iter()
                .find(|item| item["workItemId"] == work_item)
        })
        .ok_or("ordinary active code Work Item is missing from the report inventory")?;
    if nonparity_item["lifecycleState"] != "active_non_parity" {
        return Err(format!(
            "ordinary active code Work Item has lifecycle state {}",
            nonparity_item["lifecycleState"]
        ));
    }

    println!("native trilingual document projection regression passed");
    Ok(())
}

fn native_trilingual_ledger_regression() -> Result<(), String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixtures = source.join("tests/ci/fixtures/governance-integrity");
    let workspace = tempfile::Builder::new()
        .prefix("governance-trilingual-ledger.")
        .tempdir()
        .map_err(|error| format!("create trilingual ledger workspace: {error}"))?;
    fs::write(
        workspace.path().join(fixture::TEST_WORKSPACE_MARKER),
        fixture::TEST_WORKSPACE_MARKER_CONTENTS,
    )
    .map_err(|error| format!("mark trilingual ledger workspace: {error}"))?;

    let work_item = "WI-901-corrective-after-baseline";
    let repository = workspace.path().join("prearchive");
    let staged = workspace.path().join("staged");
    prepare_current_prearchive_fixture(&fixtures, &repository, &staged, work_item)?;

    let missing_report = "target/missing-prearchive-rows-report.json";
    let missing = native_archived_governance_command(&repository, missing_report)
        .output()
        .map_err(|error| format!("launch missing parity registration check: {error}"))?;
    if missing.status.code() != Some(1) {
        return Err(format!(
            "missing prearchive parity rows expected exit 1, got {:?}: {}",
            missing.status.code(),
            String::from_utf8_lossy(&missing.stderr)
        ));
    }
    let missing = read_governance_report(&repository.join(missing_report))?;
    check_trilingual_findings(
        &missing,
        work_item,
        &[
            (
                "missing_prearchive_parity_entry",
                "docs/reference/reference-parity.ja.md",
            ),
            (
                "missing_prearchive_parity_entry",
                "docs/reference/reference-parity.md",
            ),
            (
                "missing_prearchive_parity_entry",
                "docs/reference/reference-parity.zh-CN.md",
            ),
        ],
        "missing prearchive parity rows",
    )?;

    append_prearchive_parity_rows(&repository, work_item)?;
    commit_fixture_changes(&repository, "register all parity locales before archive")?;
    let registered_report = "target/registered-prearchive-rows-report.json";
    let registered = native_archived_governance_command(&repository, registered_report)
        .output()
        .map_err(|error| format!("launch complete parity registration check: {error}"))?;
    if registered.status.code() != Some(0) {
        return Err(format!(
            "complete prearchive parity rows expected exit 0, got {:?}: {}",
            registered.status.code(),
            String::from_utf8_lossy(&registered.stderr)
        ));
    }
    let registered = read_governance_report(&repository.join(registered_report))?;
    check_governance_findings(&registered, None, "registered prearchive parity rows")?;
    check_report_lifecycle_state(
        &registered,
        work_item,
        "prearchive_parity_registered",
        "registered prearchive parity rows",
    )?;

    let parity_snapshot = staged.join("parity");
    snapshot_parity_documents(&repository, &parity_snapshot)?;
    advance_current_prearchive_fixture(&repository, &staged, work_item)?;

    let finalize_report = "target/finalize-projection-report.json";
    let finalize = native_archived_governance_command(&repository, finalize_report)
        .output()
        .map_err(|error| format!("launch current finalization projection: {error}"))?;
    if finalize.status.code() != Some(0) {
        return Err(format!(
            "finalized trilingual projection expected exit 0, got {:?}: {}",
            finalize.status.code(),
            String::from_utf8_lossy(&finalize.stderr)
        ));
    }
    let finalized = read_governance_report(&repository.join(finalize_report))?;
    check_governance_findings(&finalized, None, "finalized trilingual projection")?;
    check_report_lifecycle_state(
        &finalized,
        work_item,
        "awaiting_merge_close",
        "finalized trilingual projection",
    )?;

    append_fixture_close_decision(&repository, work_item)?;
    commit_fixture_changes(&repository, "close registered parity Work Item")?;
    let closed_report = "target/closed-projection-report.json";
    let closed = native_archived_governance_command(&repository, closed_report)
        .output()
        .map_err(|error| format!("launch closed parity projection: {error}"))?;
    if closed.status.code() != Some(0) {
        return Err(format!(
            "closed trilingual projection expected exit 0, got {:?}: {}",
            closed.status.code(),
            String::from_utf8_lossy(&closed.stderr)
        ));
    }
    let closed = read_governance_report(&repository.join(closed_report))?;
    check_governance_findings(&closed, None, "closed trilingual projection")?;
    check_report_lifecycle_state(&closed, work_item, "closed", "closed trilingual projection")?;
    compare_parity_document_bytes(&repository, &parity_snapshot)?;
    check_trilingual_ledger_exemptions(&fixtures, workspace.path(), work_item)?;
    check_invalid_trilingual_ledger_rows(&fixtures, workspace.path(), work_item)?;
    check_trilingual_merge_ref_decisions(&fixtures, workspace.path(), work_item)?;

    println!("native trilingual ledger registration regression passed");
    Ok(())
}

fn prepare_current_prearchive_fixture(
    fixtures: &Path,
    repository: &Path,
    staged: &Path,
    work_item: &str,
) -> Result<(), String> {
    let spec_path = staged.with_extension("json");
    let mut spec = read_json_value(
        &fixtures.join("awaiting-merge-close.json"),
        "read parity fixture specification",
    )?;
    spec.as_object_mut()
        .ok_or("expected parity fixture specification")?
        .remove("repositoryPhase");
    write_json_value(&spec_path, &spec, "write fixture before Git history")?;
    fixture::build_fixture(&spec_path, &fixtures.join("parity_layout.json"), repository)?;
    prepare_active_prearchive_work_item(repository, staged, work_item)?;
    remove_parity_projection_rows(repository, "WI-901")?;
    run_fixture_git(repository, &["init", "-q", "-b", "main"])?;
    run_fixture_git(repository, &["config", "user.name", "Fixture"])?;
    run_fixture_git(
        repository,
        &["config", "user.email", "fixture@example.invalid"],
    )?;
    fs::write(repository.join(".git/info/exclude"), "/target/\n")
        .map_err(|error| format!("ignore synthetic gate reports: {error}"))?;
    commit_fixture_changes(
        repository,
        "prepare active parity Work Item before verification",
    )?;
    run_fixture_git(
        repository,
        &["update-ref", "refs/remotes/origin/main", "HEAD"],
    )?;
    run_fixture_git(
        repository,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    )?;
    run_fixture_git(repository, &["checkout", "-qb", "codex/fixture"])?;
    Ok(())
}

fn advance_current_prearchive_fixture(
    repository: &Path,
    staged: &Path,
    work_item: &str,
) -> Result<(), String> {
    restore_prearchive_fixture_archive(repository, staged, work_item)?;
    let finalization = format!(".ai/decisions/{work_item}.finalize.json");
    fs::copy(staged.join(&finalization), repository.join(&finalization))
        .map_err(|error| format!("seed the current finalization fixture: {error}"))?;
    provider_event_cases::bind_current_local_provider_finalization(repository, work_item)?;
    Ok(())
}

fn check_trilingual_ledger_exemptions(
    fixtures: &Path,
    workspace: &Path,
    work_item: &str,
) -> Result<(), String> {
    let case = "ordinary-active-code-without-ledger";
    let repository = workspace.join(case);
    let staged = workspace.join("ordinary-active-code-staged");
    prepare_current_prearchive_fixture(fixtures, &repository, &staged, work_item)?;
    let contract_path = repository
        .join(".ai/work-items/active")
        .join(format!("{work_item}.contract.json"));
    let mut contract = read_json_value(&contract_path, "read active non-parity Contract")?;
    contract["scope"] = json!(["crates/example/src/lib.rs"]);
    contract["acceptanceCriteria"] = json!(["The bounded code change passes its tests."]);
    write_json_value(&contract_path, &contract, "declare non-parity active item")?;
    commit_fixture_changes(&repository, "declare non-parity active work item")?;
    let report = run_registered_attached_governance_gate(&repository, case, 0)?;
    check_trilingual_findings(&report, work_item, &[], case)?;
    check_report_lifecycle_state(&report, work_item, "active_non_parity", case)
}

fn check_invalid_trilingual_ledger_rows(
    fixtures: &Path,
    workspace: &Path,
    work_item: &str,
) -> Result<(), String> {
    enum InvalidRow {
        MissingJapanese,
        TerminalEnglish,
        ForeignChineseDecision,
    }

    let [english, chinese, japanese] = TRILINGUAL_LEDGER_PATHS;
    let close = format!(".ai/decisions/{work_item}.close.json");
    for (invalid, case, relative, expected_code) in [
        (
            InvalidRow::MissingJapanese,
            "partial-prearchive-row",
            japanese,
            "missing_prearchive_parity_entry",
        ),
        (
            InvalidRow::TerminalEnglish,
            "prearchive-terminal-status",
            english,
            "invalid_prearchive_parity_registration",
        ),
        (
            InvalidRow::ForeignChineseDecision,
            "prearchive-foreign-path",
            chinese,
            "invalid_prearchive_parity_registration",
        ),
    ] {
        let repository = workspace.join(case);
        let staged = workspace.join(format!("{case}-staged"));
        prepare_current_prearchive_fixture(fixtures, &repository, &staged, work_item)?;
        append_prearchive_parity_rows(&repository, work_item)?;
        commit_fixture_changes(&repository, "register all parity locales before archive")?;
        let document_path = repository.join(relative);
        match invalid {
            InvalidRow::MissingJapanese => {
                let text = fs::read_to_string(&document_path)
                    .map_err(|error| format!("read Japanese fixture ledger: {error}"))?;
                let row = text
                    .split_inclusive('\n')
                    .find(|line| line.starts_with("| WI-901 "))
                    .ok_or("Japanese fixture ledger must contain the registered row")?;
                replace_trilingual_fixture_text(&document_path, row, "")?;
            }
            InvalidRow::TerminalEnglish => replace_trilingual_fixture_text(
                &document_path,
                "In progress → Implemented after verified close",
                "Implemented",
            )?,
            InvalidRow::ForeignChineseDecision => replace_trilingual_fixture_text(
                &document_path,
                &close,
                ".ai/decisions/WI-999-foreign.close.json",
            )?,
        }
        commit_fixture_changes(&repository, case)?;
        let report = run_registered_attached_governance_gate(&repository, case, 1)?;
        check_trilingual_findings_present(&report, work_item, &[(expected_code, relative)], case)?;
    }
    Ok(())
}

fn check_trilingual_merge_ref_decisions(
    fixtures: &Path,
    workspace: &Path,
    work_item: &str,
) -> Result<(), String> {
    let repository = workspace.join("merge-ref-close-parity");
    fixture::build_fixture(
        &fixtures.join("awaiting-merge-close.json"),
        &fixtures.join("parity_layout.json"),
        &repository,
    )?;
    run_fixture_git(&repository, &["checkout", "-q", "codex/fixture"])?;
    fs::write(
        repository.join("feature-change.txt"),
        "pending parity delivery\n",
    )
    .map_err(|error| format!("write merge-ref feature change: {error}"))?;
    commit_fixture_changes(&repository, "feature parity delivery")?;
    run_fixture_git(&repository, &["checkout", "-q", "main"])?;
    append_fixture_close_decision(&repository, work_item)?;
    commit_fixture_changes(&repository, "default branch close receipt")?;

    run_fixture_git(&repository, &["checkout", "-qb", "merge-ref-red"])?;
    run_fixture_git(
        &repository,
        &[
            "merge",
            "--no-ff",
            "-qm",
            "hosted red merge ref",
            "codex/fixture",
        ],
    )?;
    let red_case = "merge-ref-missing-close-parity";
    let red = run_registered_attached_governance_gate(&repository, red_case, 1)?;
    let expected = TRILINGUAL_LEDGER_PATHS.map(|path| ("missing_parity_decision", path));
    check_trilingual_findings_present(&red, work_item, &expected, red_case)?;

    run_fixture_git(&repository, &["checkout", "-q", "codex/fixture"])?;
    let finalize = format!("`.ai/decisions/{work_item}.finalize.json`");
    let close = format!("`.ai/decisions/{work_item}.close.json`");
    for (relative, separator) in TRILINGUAL_LEDGER_PATHS.into_iter().zip([";", "；", "；"]) {
        replace_trilingual_fixture_text(
            &repository.join(relative),
            &finalize,
            &format!("{finalize}{separator} {close}"),
        )?;
    }
    commit_fixture_changes(&repository, "bind close parity decision")?;
    run_fixture_git(&repository, &["checkout", "-qb", "merge-ref-green", "main"])?;
    run_fixture_git(
        &repository,
        &[
            "merge",
            "--no-ff",
            "-qm",
            "hosted green merge ref",
            "codex/fixture",
        ],
    )?;
    let green_case = "merge-ref-complete-close-parity";
    let green = run_registered_attached_governance_gate(&repository, green_case, 0)?;
    check_trilingual_findings(&green, work_item, &[], green_case)
}

fn replace_trilingual_fixture_text(
    path: &Path,
    previous: &str,
    replacement: &str,
) -> Result<(), String> {
    let text = fs::read_to_string(path)
        .map_err(|error| format!("read fixture projection {}: {error}", path.display()))?;
    if text.matches(previous).count() != 1 {
        return Err(format!(
            "{} must have one fixture match for {previous:?}",
            path.display()
        ));
    }
    fs::write(path, text.replacen(previous, replacement, 1))
        .map_err(|error| format!("write fixture projection {}: {error}", path.display()))
}

fn native_trilingual_ledger_recovery_regression() -> Result<(), String> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fixtures = source.join("tests/ci/fixtures/governance-integrity");
    let workspace = tempfile::Builder::new()
        .prefix("governance-trilingual-ledger-recovery.")
        .tempdir()
        .map_err(|error| format!("create trilingual ledger recovery workspace: {error}"))?;
    fs::write(
        workspace.path().join(fixture::TEST_WORKSPACE_MARKER),
        fixture::TEST_WORKSPACE_MARKER_CONTENTS,
    )
    .map_err(|error| format!("mark trilingual ledger recovery workspace: {error}"))?;

    let predecessor = "WI-901-corrective-after-baseline";
    let canonical_status = "In progress → verified close 後 Implemented";
    let canonical_repository = workspace.path().join("canonical-ja");
    let canonical_staged = workspace.path().join("canonical-ja-staged");
    prepare_current_prearchive_fixture(
        &fixtures,
        &canonical_repository,
        &canonical_staged,
        predecessor,
    )?;
    append_prearchive_parity_rows_with_japanese_status(
        &canonical_repository,
        predecessor,
        canonical_status,
    )?;
    commit_fixture_changes(
        &canonical_repository,
        "register canonical Japanese parity status",
    )?;
    let canonical =
        run_registered_attached_governance_gate(&canonical_repository, "canonical-ja", 0)?;
    check_governance_findings(&canonical, None, "canonical Japanese parity alias")?;
    check_report_lifecycle_state(
        &canonical,
        predecessor,
        "prearchive_parity_registered",
        "canonical Japanese parity alias",
    )?;

    let invalid_repository = workspace.path().join("invalid-ja");
    let invalid_staged = workspace.path().join("invalid-ja-staged");
    prepare_current_prearchive_fixture(
        &fixtures,
        &invalid_repository,
        &invalid_staged,
        predecessor,
    )?;
    append_prearchive_parity_rows(&invalid_repository, predecessor)?;
    replace_japanese_parity_status(
        &invalid_repository,
        predecessor,
        "進行中 → 検証済みクローズ後に実装済み",
        "Implemented",
    )?;
    commit_fixture_changes(&invalid_repository, "reject invalid Japanese parity status")?;
    let invalid = run_registered_attached_governance_gate(&invalid_repository, "invalid-ja", 1)?;
    check_trilingual_findings(
        &invalid,
        predecessor,
        &[(
            "invalid_prearchive_parity_registration",
            "docs/reference/reference-parity.ja.md",
        )],
        "invalid Japanese parity status",
    )?;

    recovery_report::runtime_late_parity_recovery()?;

    println!("native trilingual ledger recovery regression passed");
    Ok(())
}

const TRILINGUAL_LEDGER_PATHS: [&str; 3] = [
    "docs/reference/reference-parity.md",
    "docs/reference/reference-parity.zh-CN.md",
    "docs/reference/reference-parity.ja.md",
];

fn check_governance_warnings(
    report: &Value,
    work_item: &str,
    expected_code: &str,
    expected_paths: &[&str],
    case: &str,
) -> Result<(), String> {
    let warnings = report["legacyWarnings"]
        .as_array()
        .ok_or_else(|| format!("governance {case} report has no legacyWarnings array"))?;
    let mut actual = warnings
        .iter()
        .filter(|warning| warning["workItemId"] == work_item)
        .map(|warning| {
            Ok((
                warning["code"]
                    .as_str()
                    .ok_or_else(|| format!("governance {case} warning has no code"))?
                    .to_owned(),
                warning["path"]
                    .as_str()
                    .ok_or_else(|| format!("governance {case} warning has no path"))?
                    .to_owned(),
                warning["severity"]
                    .as_str()
                    .ok_or_else(|| format!("governance {case} warning has no severity"))?
                    .to_owned(),
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    actual.sort();
    let mut expected = expected_paths
        .iter()
        .map(|path| {
            (
                expected_code.to_owned(),
                (*path).to_owned(),
                "historical".to_owned(),
            )
        })
        .collect::<Vec<_>>();
    expected.sort();
    if actual != expected {
        return Err(format!(
            "governance {case} expected warnings {expected:?}, got {actual:?}"
        ));
    }
    Ok(())
}

fn prepare_active_prearchive_work_item(
    repository: &Path,
    staged: &Path,
    work_item: &str,
) -> Result<(), String> {
    let records = [
        format!(".ai/work-items/archive/{work_item}.archive.json"),
        format!(".ai/work-items/archive/{work_item}.contract.json"),
        format!(".ai/work-items/archive/{work_item}.outcome.json"),
        format!(".ai/work-items/archive/{work_item}.summary.json"),
        format!(".ai/evidence/{work_item}.verification.json"),
        format!(".ai/decisions/{work_item}.finalize.json"),
    ];
    for relative in &records {
        let source = repository.join(relative);
        let destination = staged.join(relative);
        fs::create_dir_all(destination.parent().unwrap())
            .map_err(|error| format!("create staged record directory: {error}"))?;
        fs::rename(source, destination)
            .map_err(|error| format!("stage prearchive record {relative}: {error}"))?;
    }

    let active = repository.join(".ai/work-items/active");
    fs::create_dir_all(&active)
        .map_err(|error| format!("create active Work Item directory: {error}"))?;
    let contract_relative = format!(".ai/work-items/archive/{work_item}.contract.json");
    let summary_relative = format!(".ai/work-items/archive/{work_item}.summary.json");
    let active_contract = active.join(format!("{work_item}.contract.json"));
    let active_summary = active.join(format!("{work_item}.summary.json"));
    fs::copy(staged.join(&contract_relative), &active_contract)
        .map_err(|error| format!("copy active Work Item contract: {error}"))?;
    fs::copy(staged.join(&summary_relative), &active_summary)
        .map_err(|error| format!("copy active Work Item summary: {error}"))?;

    let mut contract = read_json_value(&active_contract, "read prearchive Work Item contract")?;
    contract["scope"] = json!([
        "docs/reference/reference-parity.md",
        "docs/reference/reference-parity.zh-CN.md",
        "docs/reference/reference-parity.ja.md"
    ]);
    contract["acceptanceCriteria"] =
        json!(["Register the Work Item in the tri-language parity ledger before archive."]);
    write_json_value(
        &active_contract,
        &contract,
        "write prearchive Work Item contract",
    )?;
    Ok(())
}

fn append_prearchive_parity_rows(repository: &Path, work_item: &str) -> Result<(), String> {
    append_prearchive_parity_rows_with_japanese_status(
        repository,
        work_item,
        "進行中 → 検証済みクローズ後に実装済み",
    )
}

fn append_prearchive_parity_rows_with_japanese_status(
    repository: &Path,
    work_item: &str,
    japanese_status: &str,
) -> Result<(), String> {
    let short_id = work_item.split('-').take(2).collect::<Vec<_>>().join("-");
    let contract = format!(".ai/work-items/archive/{work_item}.contract.json");
    let evidence = format!(".ai/evidence/{work_item}.verification.json");
    let finalize = format!(".ai/decisions/{work_item}.finalize.json");
    let close = format!(".ai/decisions/{work_item}.close.json");
    let projections = [
        (
            "docs/reference/reference-parity.md",
            "In progress → Implemented after verified close",
            ";",
        ),
        (
            "docs/reference/reference-parity.zh-CN.md",
            "进行中 → 验证关闭后已实现",
            "；",
        ),
        (
            "docs/reference/reference-parity.ja.md",
            japanese_status,
            "；",
        ),
    ];
    for (relative, status, separator) in projections {
        let path = repository.join(relative);
        let mut text = fs::read_to_string(&path)
            .map_err(|error| format!("read {relative} projection: {error}"))?;
        if text
            .lines()
            .any(|line| line.starts_with(&format!("| {short_id} ")))
        {
            return Err(format!("{relative} already contains {short_id}"));
        }
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&format!(
            "| {short_id} — fixture | {status} | `{contract}`{separator} `{evidence}`{separator} `{finalize}`{separator} `{close}` |\n"
        ));
        fs::write(path, text).map_err(|error| format!("append {relative} projection: {error}"))?;
    }
    Ok(())
}

fn replace_japanese_parity_status(
    repository: &Path,
    work_item: &str,
    previous: &str,
    replacement: &str,
) -> Result<(), String> {
    let short_id = work_item.split('-').take(2).collect::<Vec<_>>().join("-");
    let path = repository.join("docs/reference/reference-parity.ja.md");
    let text = fs::read_to_string(&path).map_err(|error| {
        format!(
            "read Japanese parity projection {}: {error}",
            path.display()
        )
    })?;
    let mut replacements = 0;
    let mut lines = Vec::new();
    for line in text.lines() {
        if line.starts_with(&format!("| {short_id} ")) {
            if !line.contains(previous) {
                return Err(format!(
                    "Japanese parity row for {work_item} does not contain expected status {previous}"
                ));
            }
            replacements += 1;
            lines.push(line.replace(previous, replacement));
        } else {
            lines.push(line.to_owned());
        }
    }
    if replacements != 1 {
        return Err(format!(
            "expected one Japanese parity row for {work_item}, found {replacements}"
        ));
    }
    fs::write(&path, format!("{}\n", lines.join("\n")))
        .map_err(|error| format!("write Japanese parity projection: {error}"))
}

fn commit_fixture_changes(repository: &Path, message: &str) -> Result<(), String> {
    run_fixture_git(repository, &["add", "-A"])?;
    run_fixture_git(repository, &["commit", "-qm", message])
}

fn configure_retirement_fixture(
    repository: &Path,
    work_item: &str,
    disposition: &str,
) -> Result<(), String> {
    configure_retirement_records(repository, work_item, disposition)?;
    remove_projection_if_present(
        &repository.join(format!(".ai/evidence/{work_item}.verification.json")),
    )?;
    for suffix in ["", ".zh-CN", ".ja"] {
        remove_projection_if_present(&work_item_document_path(repository, work_item, suffix))?;
    }
    write_retirement_parity_rows(repository, work_item, disposition)
}

fn write_retirement_manifest(
    repository: &Path,
    work_item: &str,
    disposition: &str,
) -> Result<Value, String> {
    let path = repository.join(format!(".ai/work-items/archive/{work_item}.archive.json"));
    let mut manifest = read_json_value(&path, "read retirement archive manifest")?;
    manifest["closeRequired"] = json!(false);
    manifest["historicalEvidence"] = json!(true);
    manifest["retirementDisposition"] = json!(disposition);
    manifest["retirementReceiptPath"] = json!(format!(".ai/decisions/{work_item}.retirement.json"));
    manifest["state"] = json!(if disposition == "replaced" {
        "replaced"
    } else {
        "retired"
    });
    write_json_value(&path, &manifest, "write retirement archive manifest")?;
    Ok(manifest)
}

fn configure_retirement_records(
    repository: &Path,
    work_item: &str,
    disposition: &str,
) -> Result<(), String> {
    let archive = format!(".ai/work-items/archive/{work_item}");
    let decisions = repository.join(".ai/decisions");
    remove_projection_if_present(&decisions.join(format!("{work_item}.close.json")))?;

    let manifest = write_retirement_manifest(repository, work_item, disposition)?;
    let manifest_digest = sha256_json_digest(&manifest)?;

    let mut artifacts = serde_json::Map::new();
    for suffix in ["contract", "summary", "outcome"] {
        let relative = format!("{archive}.{suffix}.json");
        let path = repository.join(&relative);
        let bytes = fs::read(&path)
            .map_err(|error| format!("read retirement artifact {}: {error}", path.display()))?;
        artifacts.insert(
            suffix.to_owned(),
            json!({"digest": sha256_digest(&bytes), "path": relative}),
        );
    }
    let project = read_json_value(&repository.join(".ai/project.json"), "read fixture project")?;
    let repository_id = project
        .get("repositoryId")
        .cloned()
        .ok_or_else(|| "fixture project has no repositoryId".to_owned())?;
    let mut receipt = json!({
        "actor": "human:fixture",
        "archiveManifestDigest": manifest_digest,
        "artifacts": artifacts,
        "authoritySource": "fixture-policy",
        "contractDigest": artifacts["contract"]["digest"].clone(),
        "decisionId": "work-item-retirement",
        "disposition": disposition,
        "originalBytesPreserved": true,
        "reason": "The delivery is already represented on the synchronized base.",
        "recordedAt": "2026-03-02T00:00:00Z",
        "repositoryId": repository_id,
        "runtimeDigest": format!("sha256:{}", "a".repeat(64)),
        "runtimeVersion": "0.2.92",
        "schemaVersion": 1,
        "summaryDigest": artifacts["summary"]["digest"].clone(),
        "verificationClaim": "not_verified",
        "workItemId": work_item
    });
    if disposition == "replaced" {
        receipt["successorWorkItemId"] = json!("WI-100-release-v1-0-0");
    }
    write_json_value(
        &decisions.join(format!("{work_item}.retirement.json")),
        &receipt,
        "write retirement receipt",
    )?;

    let project_directory = repository.join(".ai/project");
    fs::create_dir_all(&project_directory)
        .map_err(|error| format!("create fixture project policy directory: {error}"))?;
    write_json_value(
        &project_directory.join("documentation-policy.json"),
        &json!({
            "schemaVersion": 1,
            "repositoryId": project["repositoryId"],
            "defaultProjection": "required",
            "requiredModes": [],
            "requiredOperations": [],
            "preserveExistingRegistrations": true
        }),
        "write fixture documentation policy",
    )?;
    write_json_value(
        &project_directory.join("capabilities.json"),
        &json!({"repositoryId": project["repositoryId"], "operationMappings": {}}),
        "write fixture capabilities",
    )
}

fn sha256_digest(bytes: &[u8]) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
}

fn sha256_json_digest(value: &Value) -> Result<String, String> {
    let bytes = serde_json::to_vec(value)
        .map_err(|error| format!("serialize canonical retirement value: {error}"))?;
    Ok(sha256_digest(&bytes))
}

fn write_retirement_parity_rows(
    repository: &Path,
    work_item: &str,
    disposition: &str,
) -> Result<(), String> {
    let short_id = work_item.split('-').take(2).collect::<Vec<_>>().join("-");
    let evidence = format!(".ai/evidence/{work_item}.verification.json");
    let close = format!(".ai/decisions/{work_item}.close.json");
    let retirement = format!(".ai/decisions/{work_item}.retirement.json");
    for suffix in ["", ".zh-CN", ".ja"] {
        let path = repository
            .join("docs/reference")
            .join(format!("reference-parity{suffix}.md"));
        let text = fs::read_to_string(&path).map_err(|error| {
            format!(
                "read retirement parity projection {}: {error}",
                path.display()
            )
        })?;
        let (old_status, new_status) = if suffix == ".zh-CN" {
            (
                "| 已实现 |",
                if disposition == "replaced" {
                    "| 已替代 |"
                } else {
                    "| 已退役 |"
                },
            )
        } else {
            (
                "| Implemented |",
                if disposition == "replaced" {
                    "| Replaced |"
                } else {
                    "| Retired |"
                },
            )
        };
        let separator = if suffix.is_empty() { "; " } else { "；" };
        let mut matches = 0;
        let mut rows = Vec::new();
        for line in text.lines() {
            if line.starts_with(&format!("| {short_id} ")) {
                matches += 1;
                if !line.contains(old_status) {
                    return Err(format!(
                        "retirement parity row in {} lacks expected status {old_status}",
                        path.display()
                    ));
                }
                let mut row = line
                    .replace(old_status, new_status)
                    .replace(&evidence, &retirement)
                    .replace(&close, &retirement);
                if !row.ends_with('|') {
                    return Err(format!(
                        "retirement parity row in {} is incomplete",
                        path.display()
                    ));
                }
                row.pop();
                row.push_str(&format!("{separator}not_verified |"));
                rows.push(row);
            } else {
                rows.push(line.to_owned());
            }
        }
        if matches != 1 {
            return Err(format!(
                "expected one {short_id} retirement row in {}, found {matches}",
                path.display()
            ));
        }
        fs::write(&path, format!("{}\n", rows.join("\n")))
            .map_err(|error| format!("write retirement parity projection: {error}"))?;
    }
    Ok(())
}

fn append_archived_parity_supplement(repository: &Path, work_item: &str) -> Result<(), String> {
    let short_id = work_item.split('-').take(2).collect::<Vec<_>>().join("-");
    for relative in [
        "docs/reference/reference-parity.md",
        "docs/reference/reference-parity.zh-CN.md",
        "docs/reference/reference-parity.ja.md",
    ] {
        let path = repository.join(relative);
        let text = fs::read_to_string(&path)
            .map_err(|error| format!("read archived parity projection {relative}: {error}"))?;
        let mut matches = 0;
        let mut rows = Vec::new();
        for line in text.lines() {
            if line.starts_with(&format!("| {short_id} ")) {
                matches += 1;
                if !line.ends_with('|') {
                    return Err(format!("archived parity row in {relative} is incomplete"));
                }
                let mut row = line.to_owned();
                row.pop();
                row.push_str(" post-archive evidence projection enrichment |");
                rows.push(row);
            } else {
                rows.push(line.to_owned());
            }
        }
        if matches != 1 {
            return Err(format!(
                "expected one {short_id} archived parity row in {relative}, found {matches}"
            ));
        }
        fs::write(&path, format!("{}\n", rows.join("\n")))
            .map_err(|error| format!("write archived parity supplement: {error}"))?;
    }
    Ok(())
}

fn run_fixture_git(repository: &Path, arguments: &[&str]) -> Result<(), String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repository)
        .args(arguments)
        .output()
        .map_err(|error| format!("launch synthetic fixture git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "synthetic fixture git failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

fn run_fixture_git_owned(repository: &Path, arguments: &[String]) -> Result<(), String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repository)
        .args(arguments)
        .output()
        .map_err(|error| format!("launch synthetic fixture git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "synthetic fixture git failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(())
}

fn snapshot_parity_documents(repository: &Path, snapshot: &Path) -> Result<(), String> {
    fs::create_dir_all(snapshot)
        .map_err(|error| format!("create parity document snapshot: {error}"))?;
    for relative in [
        "docs/reference/reference-parity.md",
        "docs/reference/reference-parity.zh-CN.md",
        "docs/reference/reference-parity.ja.md",
    ] {
        let source = repository.join(relative);
        let destination = snapshot.join(Path::new(relative).file_name().unwrap());
        fs::copy(source, destination)
            .map_err(|error| format!("snapshot {relative} before archive: {error}"))?;
    }
    Ok(())
}

fn restore_prearchive_fixture_archive(
    repository: &Path,
    staged: &Path,
    work_item: &str,
) -> Result<(), String> {
    fs::remove_dir_all(repository.join(".ai/work-items/active"))
        .map_err(|error| format!("archive active parity Work Item: {error}"))?;
    for relative in [
        format!(".ai/work-items/archive/{work_item}.archive.json"),
        format!(".ai/work-items/archive/{work_item}.contract.json"),
        format!(".ai/work-items/archive/{work_item}.outcome.json"),
        format!(".ai/work-items/archive/{work_item}.summary.json"),
        format!(".ai/evidence/{work_item}.verification.json"),
    ] {
        let source = staged.join(&relative);
        let destination = repository.join(&relative);
        fs::create_dir_all(destination.parent().unwrap())
            .map_err(|error| format!("restore archived record directory: {error}"))?;
        fs::copy(source, destination)
            .map_err(|error| format!("restore archived record {relative}: {error}"))?;
    }
    Ok(())
}

fn run_fixture_git_output(repository: &Path, arguments: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(repository)
        .args(arguments)
        .output()
        .map_err(|error| format!("launch synthetic fixture git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "synthetic fixture Git {arguments:?} in {} failed: {}",
            repository.display(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn append_fixture_close_decision(repository: &Path, work_item: &str) -> Result<(), String> {
    let project = read_json_value(&repository.join(".ai/project.json"), "read fixture project")?;
    let evidence = format!(".ai/evidence/{work_item}.verification.json");
    let close = json!({
        "decisionState": "confirmed",
        "humanDecision": "approved",
        "repositoryId": project["repositoryId"],
        "state": "closed",
        "structuredDecision": {
            "actor": "fixture-human",
            "authoritySource": "fixture-policy",
            "decidedAt": "2026-03-02T00:00:00Z",
            "decision": "approved",
            "evidenceRefs": [evidence],
            "policyRefs": ["fixture-policy"],
            "reason": "The exact reviewed resources were cleaned up.",
            "resumeCondition": "None."
        },
        "workItemId": work_item
    });
    write_json_value(
        &repository.join(format!(".ai/decisions/{work_item}.close.json")),
        &close,
        "write fixture close decision",
    )
}

fn compare_parity_document_bytes(repository: &Path, snapshot: &Path) -> Result<(), String> {
    for relative in [
        "docs/reference/reference-parity.md",
        "docs/reference/reference-parity.zh-CN.md",
        "docs/reference/reference-parity.ja.md",
    ] {
        let name = Path::new(relative).file_name().unwrap();
        let before = fs::read(snapshot.join(name))
            .map_err(|error| format!("read prearchive parity snapshot {relative}: {error}"))?;
        let after = fs::read(repository.join(relative))
            .map_err(|error| format!("read closed parity document {relative}: {error}"))?;
        if before != after {
            return Err(format!("{relative} changed after prearchive registration"));
        }
    }
    Ok(())
}

fn check_report_lifecycle_state(
    report: &Value,
    work_item: &str,
    expected_state: &str,
    case: &str,
) -> Result<(), String> {
    let item = report["inventory"]
        .as_array()
        .and_then(|inventory| {
            inventory
                .iter()
                .find(|item| item["workItemId"] == work_item)
        })
        .ok_or_else(|| format!("governance {case} report has no inventory item {work_item}"))?;
    if item["lifecycleState"] != expected_state {
        return Err(format!(
            "governance {case} expected lifecycle {expected_state}, got {}",
            item["lifecycleState"]
        ));
    }
    Ok(())
}

fn find_governance_inventory_item<'a>(
    report: &'a Value,
    work_item: &str,
) -> Result<&'a Value, String> {
    report["inventory"]
        .as_array()
        .and_then(|inventory| {
            inventory
                .iter()
                .find(|item| item["workItemId"] == work_item)
        })
        .ok_or_else(|| format!("governance report has no inventory item {work_item}"))
}

fn prepare_active_parity_projection(repository: &Path, work_item: &str) -> Result<(), String> {
    let archive = repository.join(".ai/work-items/archive");
    let active = repository.join(".ai/work-items/active");
    fs::create_dir_all(&active)
        .map_err(|error| format!("create active Work Item directory: {error}"))?;

    let contract_path = archive.join(format!("{work_item}.contract.json"));
    let summary_path = archive.join(format!("{work_item}.summary.json"));
    let mut contract = read_json_value(&contract_path, "read archived Work Item contract")?;
    contract["scope"] = json!(["docs/reference/reference-parity.md"]);
    contract["acceptanceCriteria"] = json!(["parity registration is complete"]);
    let mut summary = read_json_value(&summary_path, "read archived Work Item summary")?;
    summary["changedPaths"] = json!(["docs/reference/reference-parity.md"]);
    write_json_value(
        &active.join(format!("{work_item}.contract.json")),
        &contract,
        "write active Work Item contract",
    )?;
    write_json_value(
        &active.join(format!("{work_item}.summary.json")),
        &summary,
        "write active Work Item summary",
    )?;

    for entry in
        fs::read_dir(&archive).map_err(|error| format!("list archived Work Items: {error}"))?
    {
        let entry = entry.map_err(|error| format!("read archived Work Item entry: {error}"))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(&format!("{work_item}.")) && name.ends_with(".json") {
            fs::remove_file(entry.path())
                .map_err(|error| format!("remove archived Work Item record: {error}"))?;
        }
    }

    for suffix in ["", ".ja", ".zh-CN"] {
        remove_projection_if_present(&work_item_document_path(repository, work_item, suffix))?;
    }

    let records = [
        format!(".ai/work-items/archive/{work_item}.contract.json"),
        format!(".ai/evidence/{work_item}.verification.json"),
        format!(".ai/decisions/{work_item}.finalize.json"),
        format!(".ai/decisions/{work_item}.close.json"),
    ];
    for relative in [
        "docs/reference/reference-parity.md",
        "docs/reference/reference-parity.zh-CN.md",
        "docs/reference/reference-parity.ja.md",
    ] {
        let path = repository.join(relative);
        let text = fs::read_to_string(&path)
            .map_err(|error| format!("read {relative} projection: {error}"))?;
        let status = if relative.ends_with(".zh-CN.md") {
            "进行中 → 验证关闭后已实现"
        } else if relative.ends_with(".ja.md") {
            "進行中 → 検証済みクローズ後に実装済み"
        } else {
            "In progress → Implemented after verified close"
        };
        let replacement = format!(
            "| WI-900 — fixture | {status} | {} |",
            records
                .iter()
                .map(|record| format!("`{record}`"))
                .collect::<Vec<_>>()
                .join("; ")
        );
        let mut replaced = false;
        let lines = text
            .lines()
            .map(|line| {
                if line.starts_with("| WI-900 ") {
                    replaced = true;
                    replacement.as_str()
                } else {
                    line
                }
            })
            .collect::<Vec<_>>();
        if !replaced {
            return Err(format!("{relative} has no WI-900 projection row"));
        }
        fs::write(path, format!("{}\n", lines.join("\n")))
            .map_err(|error| format!("write {relative} projection: {error}"))?;
    }
    Ok(())
}

fn set_active_work_item_scope(
    repository: &Path,
    work_item: &str,
    scope: &str,
    acceptance_criterion: &str,
) -> Result<(), String> {
    let active = repository.join(".ai/work-items/active");
    let contract_path = active.join(format!("{work_item}.contract.json"));
    let summary_path = active.join(format!("{work_item}.summary.json"));
    let mut contract = read_json_value(&contract_path, "read active Work Item contract")?;
    contract["scope"] = json!([scope]);
    contract["acceptanceCriteria"] = json!([acceptance_criterion]);
    let mut summary = read_json_value(&summary_path, "read active Work Item summary")?;
    summary["changedPaths"] = json!([scope]);
    write_json_value(&contract_path, &contract, "write active Work Item contract")?;
    write_json_value(&summary_path, &summary, "write active Work Item summary")?;
    Ok(())
}

fn remove_parity_projection_rows(repository: &Path, short_id: &str) -> Result<(), String> {
    for relative in [
        "docs/reference/reference-parity.md",
        "docs/reference/reference-parity.zh-CN.md",
        "docs/reference/reference-parity.ja.md",
    ] {
        let path = repository.join(relative);
        let text = fs::read_to_string(&path)
            .map_err(|error| format!("read {relative} projection: {error}"))?;
        let lines = text.lines().collect::<Vec<_>>();
        let retained = lines
            .iter()
            .copied()
            .filter(|line| !line.starts_with(&format!("| {short_id} ")))
            .collect::<Vec<_>>();
        if retained.len() == lines.len() {
            return Err(format!("{relative} has no {short_id} projection row"));
        }
        fs::write(&path, format!("{}\n", retained.join("\n")))
            .map_err(|error| format!("remove {short_id} from {relative}: {error}"))?;
    }
    Ok(())
}

fn write_active_work_item_documents(repository: &Path, work_item: &str) -> Result<(), String> {
    for suffix in ["", ".ja", ".zh-CN"] {
        let path = work_item_document_path(repository, work_item, suffix);
        fs::write(
            &path,
            format!("---\nworkItemId: {work_item}\nstatus: in_progress\n---\n"),
        )
        .map_err(|error| format!("write Work Item projection {}: {error}", path.display()))?;
    }
    Ok(())
}

fn work_item_document_path(repository: &Path, work_item: &str, suffix: &str) -> std::path::PathBuf {
    repository
        .join("docs/work-items")
        .join(format!("{work_item}{suffix}.md"))
}

fn remove_projection_if_present(path: &Path) -> Result<(), String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!(
            "remove Work Item projection {}: {error}",
            path.display()
        )),
    }
}

fn read_json_value(path: &Path, label: &str) -> Result<Value, String> {
    let bytes = fs::read(path).map_err(|error| format!("{label}: {error}"))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("{label}: {error}"))
}

fn write_json_value(path: &Path, value: &Value, label: &str) -> Result<(), String> {
    let mut bytes =
        serde_json::to_vec_pretty(value).map_err(|error| format!("{label}: {error}"))?;
    bytes.push(b'\n');
    fs::write(path, bytes).map_err(|error| format!("{label}: {error}"))
}

fn check_trilingual_findings(
    report: &Value,
    work_item: &str,
    expected: &[(&str, &str)],
    case: &str,
) -> Result<(), String> {
    let expected_code = expected.first().map(|(code, _)| *code);
    check_governance_findings(report, expected_code, case)?;
    let findings = report["findings"]
        .as_array()
        .ok_or_else(|| format!("governance {case} report has no findings array"))?;
    let mut actual = findings
        .iter()
        .map(|finding| {
            Ok((
                finding["workItemId"]
                    .as_str()
                    .ok_or_else(|| format!("governance {case} finding has no Work Item id"))?
                    .to_owned(),
                finding["code"]
                    .as_str()
                    .ok_or_else(|| format!("governance {case} finding has no code"))?
                    .to_owned(),
                finding["path"]
                    .as_str()
                    .ok_or_else(|| format!("governance {case} finding has no path"))?
                    .to_owned(),
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    actual.sort();
    let expected = expected
        .iter()
        .map(|(code, path)| (work_item.to_owned(), (*code).to_owned(), (*path).to_owned()))
        .collect::<Vec<_>>();
    if actual != expected {
        return Err(format!(
            "governance {case} expected findings {expected:?}, got {actual:?}"
        ));
    }
    let expected_state = if expected.is_empty() {
        "passed"
    } else {
        "failed"
    };
    if report["state"] != expected_state {
        return Err(format!(
            "governance {case} expected state {expected_state}, got {}",
            report["state"]
        ));
    }
    Ok(())
}

fn check_trilingual_findings_present(
    report: &Value,
    work_item: &str,
    expected: &[(&str, &str)],
    case: &str,
) -> Result<(), String> {
    let expected_code = expected.first().map(|(code, _)| *code);
    check_governance_findings(report, expected_code, case)?;
    let findings = report["findings"]
        .as_array()
        .ok_or_else(|| format!("governance {case} report has no findings array"))?;
    let mut actual = findings
        .iter()
        .filter(|finding| {
            finding["workItemId"] == work_item
                && expected.iter().any(|(code, _)| finding["code"] == *code)
        })
        .map(|finding| {
            Ok((
                finding["code"]
                    .as_str()
                    .ok_or_else(|| format!("governance {case} finding has no code"))?
                    .to_owned(),
                finding["path"]
                    .as_str()
                    .ok_or_else(|| format!("governance {case} finding has no path"))?
                    .to_owned(),
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    actual.sort();
    let mut expected = expected
        .iter()
        .map(|(code, path)| ((*code).to_owned(), (*path).to_owned()))
        .collect::<Vec<_>>();
    expected.sort();
    if actual != expected {
        return Err(format!(
            "governance {case} expected findings {expected:?}, got {actual:?}"
        ));
    }
    if report["state"] != "failed" {
        return Err(format!(
            "governance {case} expected state failed, got {}",
            report["state"]
        ));
    }
    Ok(())
}

fn read_governance_report(path: &Path) -> Result<Value, String> {
    let bytes = fs::read(path)
        .map_err(|error| format!("read governance report {}: {error}", path.display()))?;
    serde_json::from_slice(&bytes).map_err(|error| format!("decode governance report: {error}"))
}

fn check_governance_findings(
    report: &Value,
    expected_finding: Option<&str>,
    case: &str,
) -> Result<(), String> {
    let findings = report["findings"]
        .as_array()
        .ok_or_else(|| format!("governance {case} report has no findings array"))?;
    if let Some(expected) = expected_finding {
        if !findings
            .iter()
            .any(|finding| finding["code"].as_str() == Some(expected))
        {
            return Err(format!(
                "governance {case} expected finding {expected}, got {findings:?}"
            ));
        }
    } else if !findings.is_empty() {
        return Err(format!(
            "governance {case} unexpectedly found issues: {findings:?}"
        ));
    }
    let keys = findings
        .iter()
        .map(|finding| {
            (
                finding["workItemId"].as_str(),
                finding["code"].as_str(),
                finding["path"].as_str(),
            )
        })
        .collect::<Vec<_>>();
    if keys
        .iter()
        .any(|(work_item, code, path)| work_item.is_none() || code.is_none() || path.is_none())
        || keys.windows(2).any(|pair| pair[0] > pair[1])
    {
        return Err(format!(
            "governance {case} findings are incomplete or unsorted"
        ));
    }
    Ok(())
}

fn check_pending_parity(workspace: &std::path::Path, check_report: bool) -> Result<(), String> {
    let schema = "invalid_pending_parity_registry";
    let registration = "invalid_pending_parity_registration";
    let stale = "stale_pending_parity_registration";
    let cases = [
        ("valid-pending", None),
        ("unknown-field", Some((schema, "unknown field"))),
        (
            "duplicate-entry",
            Some((schema, "duplicate pending parity identity")),
        ),
        ("duplicate-key", Some((schema, "duplicate JSON object key"))),
        (
            "symlink-registry",
            Some((schema, "must be a regular repository file")),
        ),
        (
            "broken-symlink-registry",
            Some((schema, "must be a regular repository file")),
        ),
        (
            "foreign-repository",
            Some((registration, "repository identity differs")),
        ),
        (
            "head-mismatch",
            Some((registration, "base or head revision differs")),
        ),
        (
            "base-mismatch",
            Some((registration, "base or head revision differs")),
        ),
        (
            "pull-request-mismatch",
            Some((registration, "pull request identity differs")),
        ),
        (
            "unsafe-record-path",
            Some((registration, "record paths must match")),
        ),
        (
            "missing-record",
            Some((registration, "inspect .ai/evidence/")),
        ),
        (
            "symlink-record",
            Some((registration, "must be a regular repository file")),
        ),
        (
            "foreign-contract",
            Some((registration, "repository identity differs")),
        ),
        (
            "runtime-mismatch",
            Some((registration, "runtime identity differs")),
        ),
        (
            "active-target",
            Some((registration, "registered work item is active")),
        ),
        (
            "historical-target",
            Some((registration, "historical work item precedes")),
        ),
        (
            "parity-row-mismatch",
            Some((registration, "pending parity row differs")),
        ),
        (
            "invalid-created-at",
            Some((registration, "UTC RFC 3339 timestamp")),
        ),
        (
            "unrelated-append",
            Some((registration, "registry append parent differs")),
        ),
        (
            "partial-parity-row",
            Some((stale, "already appears in the parity documents")),
        ),
        ("default-branch", Some((stale, "on the default branch"))),
        (
            "registry-worktree-drift",
            Some((registration, "differs from the committed append")),
        ),
    ];
    for (case, expected) in cases {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_ai-cockpit"))
            .args(["__pending-parity-registry-schema", "--repo"])
            .arg(workspace.join(case))
            .output()
            .map_err(|error| format!("launch native pending parity checker: {error}"))?;
        let stderr = String::from_utf8_lossy(&output.stderr);
        let matched = match expected {
            Some((code, detail)) => {
                output.status.code() == Some(1)
                    && stderr
                        .strip_prefix(code)
                        .is_some_and(|tail| tail.starts_with(':'))
                    && stderr.contains(detail)
            }
            None => {
                output.status.code() == Some(0)
                    && output.stdout == b"pending parity registry local check passed\n"
            }
        };
        if !matched {
            return Err(format!("unexpected native result for {case}: {output:?}"));
        }
        println!(
            "native pending parity {case}: exit {}",
            output.status.code().unwrap_or(-1)
        );
        if !stderr.is_empty() {
            eprint!("{stderr}");
        }
    }
    if check_report {
        let mut failures = Vec::new();
        for (case, expected) in cases {
            if let Err(error) =
                check_governance_report(workspace, case, expected.map(|(code, _)| code))
            {
                failures.push(error);
            }
        }
        if !failures.is_empty() {
            return Err(failures.join("\n"));
        }
    }
    Ok(())
}

fn check_governance_report(
    workspace: &std::path::Path,
    case: &str,
    finding: Option<&str>,
) -> Result<(), String> {
    let fixture = workspace.join(case);
    let report = "target/direct-pending-governance.json";
    let mut command = native_archived_governance_command(&fixture, report);
    let report_path = fixture.join(report);
    command.stdout(std::process::Stdio::null());
    let status = command
        .status()
        .map_err(|error| format!("{case}: launch governance checker: {error}"))?;
    if status.code() != Some(i32::from(finding.is_some())) {
        return Err(format!(
            "{case}: unexpected governance checker status {status}"
        ));
    }
    let bytes = std::fs::read(&report_path)
        .map_err(|error| format!("{case}: read governance report: {error}"))?;
    let report: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|error| format!("{case}: decode governance report: {error}"))?;
    let matched = if let Some(code) = finding {
        report["state"] == "failed"
            && report["findings"].as_array().is_some_and(|findings| {
                let key = |row: &serde_json::Value| {
                    ["workItemId", "code", "path"]
                        .map(|field| row[field].as_str().map(str::to_owned))
                };
                findings.iter().any(|row| {
                    row["code"] == code
                        && row["path"] == "docs/reference/pending-parity-registry.json"
                        && row["severity"] == "error"
                }) && findings
                    .windows(2)
                    .all(|pair| key(&pair[0]) <= key(&pair[1]))
            })
    } else {
        report["state"] == "passed"
            && report["inventory"].as_array().is_some_and(|inventory| {
                inventory.iter().any(|row| {
                    row["workItemId"] == "WI-901-corrective-after-baseline"
                        && row["lifecycleState"] == "pending_parity_registration"
                        && row["pendingParityRegistryPath"]
                            == "docs/reference/pending-parity-registry.json"
                })
            })
    };
    if !matched {
        return Err(format!("{case}: unexpected governance report: {report}"));
    }
    if case == "valid-pending" {
        check_complete_attached_gate(&workspace.join(case), &report)?;
    }
    if case == "registry-worktree-drift" {
        let row = find_governance_inventory_item(&report, "WI-901-corrective-after-baseline")?;
        if row["lifecycleState"] == "pending_parity_registration"
            || row.get("pendingParityRegistryPath").is_some()
        {
            return Err(format!(
                "{case}: drifted registration must not appear as accepted: {row}"
            ));
        }
    }
    println!(
        "governance pending parity {case}: exit {}",
        status.code().unwrap_or(-1)
    );
    Ok(())
}

fn clear_governance_event_context(command: &mut Command) {
    for key in [
        "GITHUB_ACTIONS",
        "GITHUB_EVENT_NAME",
        "GITHUB_REF",
        "GITHUB_REF_NAME",
        "GITHUB_SHA",
        "GITHUB_EVENT_PATH",
        "GITHUB_BASE_REF",
        "GITHUB_HEAD_REF",
    ] {
        command.env_remove(key);
    }
}

fn check_complete_attached_gate(fixture: &Path, final_report: &Value) -> Result<(), String> {
    let complete = run_registered_attached_governance_gate(fixture, "pending-regression", 0)?;
    if &complete != final_report
        || !complete["inventory"].as_array().is_some_and(|items| {
            items.iter().any(|item| {
                item["workItemId"] == "WI-900-release-v9-9-9" && item["lifecycleState"] == "closed"
            }) && items.iter().any(|item| {
                item["workItemId"] == "WI-901-corrective-after-baseline"
                    && item["lifecycleState"] == "pending_parity_registration"
            })
        })
    {
        return Err(format!(
            "native local attached gate differs from direct governance report: {complete}"
        ));
    }
    Ok(())
}

fn run_registered_attached_governance_gate(
    fixture: &Path,
    label: &str,
    expected_exit: i32,
) -> Result<Value, String> {
    use std::io::Write;

    fs::create_dir_all(fixture.join(".git/info")).map_err(|error| error.to_string())?;
    fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(fixture.join(".git/info/exclude"))
        .and_then(|mut exclude| exclude.write_all(b"\n/target/\n"))
        .map_err(|error| error.to_string())?;
    fs::create_dir_all(fixture.join("target")).map_err(|error| error.to_string())?;
    let manifest = fixture.join(format!("target/{label}-manifest.json"));
    write_json_value(
        &manifest,
        &json!({
            "schemaVersion": 2,
            "profileOrder": ["light", "standard", "strict"],
            "stageFloors": {"task": "light", "pre_ci": "light", "pull_request": "standard", "merge": "standard", "release": "strict"},
            "pathProfiles": {"light": ["docs/**"], "standard": ["crates/**"], "strict": ["Cargo.toml"]},
            "releaseOwnedPatterns": [".github/workflows/release.yml"],
            "unknownProfile": "strict",
            "gates": [{
                "id": "docs_governance_integrity",
                "category": "docs",
                "minimumProfile": "light",
                "impactInputs": ["docs/reference/pending-parity-registry.json"],
                "command": ["ai-cockpit", "__governance-integrity-source-only", "--repo", ".", "--report", "target/governance-integrity-report.json"]
            }]
        }),
        "write pending governance gate manifest",
    )?;
    let mut command = Command::new(crate::stable_fixture_cli::path());
    let gate_report = format!("target/{label}-gates.json");
    command
        .args(["local-gates", "--repo"])
        .arg(fixture)
        .args(["--base", "HEAD^", "--manifest"])
        .arg(&manifest)
        .args(["--report", &gate_report])
        .current_dir(fixture);
    clear_governance_event_context(&mut command);
    #[cfg(unix)]
    {
        let path = std::env::var_os("PATH").ok_or("fixture requires Git on PATH")?;
        let git = std::env::split_paths(&path)
            .map(|entry| entry.join("git"))
            .find(|path| path.is_file())
            .ok_or("fixture requires Git on PATH")?
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let tools = fixture.join(format!("target/{label}-tools"));
        fs::create_dir(&tools).map_err(|error| error.to_string())?;
        std::os::unix::fs::symlink(git, tools.join("git")).map_err(|error| error.to_string())?;
        command.env("PATH", tools);
    }
    let output = command.output().map_err(|error| error.to_string())?;
    if output.status.code() != Some(expected_exit) {
        let diagnostic = fs::read_to_string(
            fixture.join("target/repository-gate-diagnostics/docs_governance_integrity.log"),
        )
        .unwrap_or_default();
        return Err(format!(
            "attached local gate expected exit {expected_exit}: {output:?} {diagnostic}"
        ));
    }
    let gates = read_governance_report(&fixture.join(gate_report))?;
    if gates["launchedGateIds"] != json!(["docs_governance_integrity"])
        || gates["gates"][0]["exitCode"] != expected_exit
    {
        return Err(format!(
            "attached local gate did not execute governance as expected: {gates}"
        ));
    }
    read_governance_report(&fixture.join("target/governance-integrity-report.json"))
}
