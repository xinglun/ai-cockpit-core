use super::{
    check_governance_findings, check_ordinary_merge_event_case, check_report_lifecycle_state,
    fixture, native_archived_governance_command, provider_event_cases, read_governance_report,
    run_fixture_git, run_fixture_git_output, write_json_value,
};
use serde_json::{Value, json};
use std::{fs, path::Path, process::Command};

pub(super) fn check_push_topologies(
    source: &Path,
    repository: &Path,
    work_item: &str,
    first_parent: &str,
    archive_commit: &str,
    merge_head: &str,
) -> Result<(), String> {
    let archive = format!(".ai/work-items/archive/{work_item}.contract.json");
    run_fixture_git(
        repository,
        &["cat-file", "-e", &format!("{archive_commit}:{archive}")],
    )?;

    run_fixture_git(
        repository,
        &["checkout", "-qb", "fixture-later", merge_head],
    )?;
    add_fixture_file(
        repository,
        "later.txt",
        "fixture later ordinary main commit",
    )?;
    check_blocked_push(source, repository, work_item, "later-commit", merge_head)?;

    run_fixture_git(
        repository,
        &["checkout", "-qb", "fixture-unrelated-base", merge_head],
    )?;
    let unrelated_base = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;
    add_unrelated_merge(repository, "fixture-unrelated-base", "fixture-unrelated-pr")?;
    check_blocked_push(
        source,
        repository,
        work_item,
        "archive-already-in-base",
        &unrelated_base,
    )?;

    let feature_head = run_fixture_git_output(
        repository,
        &["rev-parse", "codex/ordinary-archive^{commit}"],
    )?;
    run_fixture_git(repository, &["checkout", "--detach", &feature_head])?;
    check_parent_count(repository, &feature_head, 1)?;
    check_blocked_push(source, repository, work_item, "one-parent", first_parent)?;

    run_fixture_git(
        repository,
        &["checkout", "-qb", "fixture-auxiliary", first_parent],
    )?;
    add_fixture_file(repository, "auxiliary.txt", "fixture auxiliary parent")?;
    run_fixture_git(
        repository,
        &["checkout", "-qb", "fixture-octopus", first_parent],
    )?;
    run_fixture_git(
        repository,
        &[
            "merge",
            "--no-ff",
            "-qm",
            "fixture three-parent merge",
            "codex/ordinary-archive",
            "fixture-auxiliary",
        ],
    )?;
    let octopus = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;
    check_parent_count(repository, &octopus, 3)?;
    check_blocked_push(source, repository, work_item, "three-parent", first_parent)
}

fn check_parent_count(repository: &Path, head: &str, count: usize) -> Result<(), String> {
    let parents = run_fixture_git_output(repository, &["rev-list", "--parents", "-n1", "HEAD"])?;
    let revisions: Vec<_> = parents.split_whitespace().collect();
    if revisions.first().copied() != Some(head) || revisions.len() != count + 1 {
        return Err(format!(
            "expected {head} with {count} parents, found {parents}"
        ));
    }
    Ok(())
}

fn check_blocked_push(
    source: &Path,
    repository: &Path,
    work_item: &str,
    label: &str,
    before: &str,
) -> Result<(), String> {
    let head = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;
    check_ordinary_merge_event_case(
        source,
        repository,
        work_item,
        label,
        (Some(before), Some(&head), "refs/heads/main"),
        ("closure_missing", true),
    )
}

fn add_fixture_file(repository: &Path, path: &str, message: &str) -> Result<(), String> {
    fs::write(repository.join(path), format!("{message}\n"))
        .map_err(|error| format!("write synthetic commit input {path}: {error}"))?;
    run_fixture_git(repository, &["add", "--", path])?;
    run_fixture_git(repository, &["commit", "-qm", message])
}

fn add_unrelated_merge(repository: &Path, base: &str, branch: &str) -> Result<(), String> {
    run_fixture_git(repository, &["checkout", "-qb", branch, base])?;
    add_fixture_file(repository, "unrelated.txt", "fixture unrelated branch")?;
    run_fixture_git(repository, &["checkout", "-q", base])?;
    run_fixture_git(
        repository,
        &["merge", "--no-ff", "-qm", "fixture unrelated merge", branch],
    )
}

pub(super) fn check_pull_request_events(
    source: &Path,
    fixtures: &Path,
    workspace: &Path,
) -> Result<(), String> {
    let repository = workspace.join("ordinary-pull-request");
    let work_item = "WI-900-release-v9-9-9";
    let feature_branch = "codex/pr-introduced-archive";
    let (base, head, merged) =
        build_pull_request_fixture(fixtures, workspace, &repository, work_item, feature_branch)?;
    run_fixture_git(&repository, &["checkout", "--detach", &merged])?;
    let event = workspace.join("exact-pr-event.json");
    let payload = |base: &str, head: &str| pull_request_event(999, base, head, feature_branch);
    write_json_value(&event, &payload(&base, &head), "write exact PR event")?;
    let wrong_base = workspace.join("wrong-base-pr-event.json");
    write_json_value(
        &wrong_base,
        &payload(&"0".repeat(40), &head),
        "write mismatched PR base payload",
    )?;
    let wrong_head = workspace.join("wrong-head-pr-event.json");
    write_json_value(
        &wrong_head,
        &payload(&base, &base),
        "write mismatched PR head payload",
    )?;
    let malformed = workspace.join("malformed-pr-event.json");
    fs::write(&malformed, b"{malformed event")
        .map_err(|error| format!("write malformed event: {error}"))?;

    let exact_ref = "refs/pull/999/merge";
    for (case, event, base_ref, head_ref, sha, reference, accepts) in [
        (
            "exact-introduced-archive",
            &event,
            Some("main"),
            Some(feature_branch),
            merged.as_str(),
            exact_ref,
            true,
        ),
        (
            "missing-base-ref",
            &event,
            None,
            Some(feature_branch),
            merged.as_str(),
            exact_ref,
            false,
        ),
        (
            "mismatched-base-ref",
            &event,
            Some("release"),
            Some(feature_branch),
            merged.as_str(),
            exact_ref,
            false,
        ),
        (
            "missing-head-ref",
            &event,
            Some("main"),
            None,
            merged.as_str(),
            exact_ref,
            false,
        ),
        (
            "mismatched-head-ref",
            &event,
            Some("main"),
            Some("codex/other-branch"),
            merged.as_str(),
            exact_ref,
            false,
        ),
        (
            "mismatched-github-sha",
            &event,
            Some("main"),
            Some(feature_branch),
            head.as_str(),
            exact_ref,
            false,
        ),
        (
            "mismatched-merge-ref",
            &event,
            Some("main"),
            Some(feature_branch),
            merged.as_str(),
            "refs/pull/1000/merge",
            false,
        ),
        (
            "mismatched-payload-base",
            &wrong_base,
            Some("main"),
            Some(feature_branch),
            merged.as_str(),
            exact_ref,
            false,
        ),
        (
            "mismatched-payload-head",
            &wrong_head,
            Some("main"),
            Some(feature_branch),
            merged.as_str(),
            exact_ref,
            false,
        ),
        (
            "malformed-event",
            &malformed,
            Some("main"),
            Some(feature_branch),
            merged.as_str(),
            exact_ref,
            false,
        ),
    ] {
        let report = repository
            .join("target")
            .join(format!("pull-request-{case}-report.json"));
        let mut command = provider_event_cases::native_provider_event_command(
            source,
            &repository,
            &report,
            &base,
            &head,
            &merged,
            "pull_request",
        )?;
        set_pull_request_environment(&mut command, event, base_ref, head_ref, sha, reference);
        if accepts {
            check_pull_request_result(&mut command, &report, work_item, case, true)?;
        } else {
            let output = command.output().map_err(|error| error.to_string())?;
            if output.status.code() != Some(1) || report.exists() {
                return Err(format!(
                    "PR case {case}: invalid provider input was not blocked: {output:?}"
                ));
            }
        }
    }

    let unrelated_branch = "codex/pr-unrelated";
    add_unrelated_merge(&repository, "main", unrelated_branch)?;
    let unrelated_merge_head =
        run_fixture_git_output(&repository, &["rev-parse", "HEAD^{commit}"])?;
    let unrelated_head = run_fixture_git_output(&repository, &["rev-parse", "HEAD^2"])?;
    run_fixture_git(
        &repository,
        &["checkout", "--detach", &unrelated_merge_head],
    )?;
    let report = repository.join("target/pull-request-archive-not-introduced-report.json");
    let unrelated_event = workspace.join("unrelated-pr-event.json");
    write_json_value(
        &unrelated_event,
        &pull_request_event(1000, &merged, &unrelated_head, unrelated_branch),
        "write unrelated PR event",
    )?;
    let mut command = provider_event_cases::native_provider_event_command(
        source,
        &repository,
        &report,
        &merged,
        &unrelated_head,
        &unrelated_merge_head,
        "pull_request",
    )?;
    set_pull_request_environment(
        &mut command,
        &unrelated_event,
        Some("main"),
        Some(unrelated_branch),
        &unrelated_merge_head,
        "refs/pull/1000/merge",
    );
    check_pull_request_result(
        &mut command,
        &report,
        work_item,
        "archive-not-introduced",
        false,
    )?;

    let relative_report = "target/pull-request-no-context-report.json";
    let report = repository.join(relative_report);
    let mut command = native_archived_governance_command(&repository, relative_report);
    check_pull_request_result(
        &mut command,
        &report,
        work_item,
        "no-pull-request-context",
        false,
    )
}

fn build_pull_request_fixture(
    fixtures: &Path,
    workspace: &Path,
    repository: &Path,
    work_item: &str,
    feature_branch: &str,
) -> Result<(String, String, String), String> {
    let empty_spec = workspace.join("pull-request-empty-base.json");
    write_json_value(
        &empty_spec,
        &json!({"currentRelease": "9.9.9", "repositoryPhase": "main", "workItems": []}),
        "write empty PR base spec",
    )?;
    let layout = fixtures.join("parity_layout.json");
    let archived = workspace.join("ordinary-pull-request-archive");
    fixture::build_fixture(&empty_spec, &layout, repository)?;
    fixture::build_fixture(&fixtures.join("missing-close.json"), &layout, &archived)?;
    let base = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;
    run_fixture_git(repository, &["checkout", "-qb", feature_branch])?;
    for relative in [
        format!(".ai/work-items/archive/{work_item}.archive.json"),
        format!(".ai/work-items/archive/{work_item}.contract.json"),
        format!(".ai/work-items/archive/{work_item}.outcome.json"),
        format!(".ai/work-items/archive/{work_item}.summary.json"),
        format!(".ai/evidence/{work_item}.verification.json"),
        format!("docs/work-items/{work_item}.md"),
        format!("docs/work-items/{work_item}.zh-CN.md"),
        format!("docs/work-items/{work_item}.ja.md"),
        "docs/reference/reference-parity.md".into(),
        "docs/reference/reference-parity.zh-CN.md".into(),
        "docs/reference/reference-parity.ja.md".into(),
    ] {
        let destination = repository.join(&relative);
        let parent = destination
            .parent()
            .ok_or("fixture path must have a parent")?;
        fs::create_dir_all(parent)
            .and_then(|()| fs::copy(archived.join(&relative), &destination))
            .map_err(|error| format!("copy synthetic PR archive {relative}: {error}"))?;
    }
    provider_event_cases::bind_provider_fixture_archive(repository, work_item)?;
    run_fixture_git(repository, &["add", "."])?;
    run_fixture_git(
        repository,
        &["commit", "-qm", "fixture PR introduces ordinary archive"],
    )?;
    let head = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;
    run_fixture_git(repository, &["checkout", "-q", "main"])?;
    run_fixture_git(
        repository,
        &[
            "merge",
            "--no-ff",
            "-qm",
            "fixture PR merge ref",
            feature_branch,
        ],
    )?;
    let merged = run_fixture_git_output(repository, &["rev-parse", "HEAD^{commit}"])?;
    check_parent_count(repository, &merged, 2)?;
    Ok((base, head, merged))
}

fn pull_request_event(number: u32, base: &str, head: &str, head_ref: &str) -> Value {
    json!({
        "number": number,
        "repository": {"default_branch": "main", "full_name": "example/fixture"},
        "pull_request": {
            "number": number,
            "base": {"ref": "main", "sha": base},
            "head": {"ref": head_ref, "sha": head}
        }
    })
}

fn set_pull_request_environment(
    command: &mut Command,
    event: &Path,
    base_ref: Option<&str>,
    head_ref: Option<&str>,
    sha: &str,
    reference: &str,
) {
    command
        .env("GITHUB_EVENT_NAME", "pull_request")
        .env("GITHUB_REPOSITORY", "example/fixture")
        .env("GITHUB_EVENT_PATH", event)
        .env("GITHUB_REF", reference)
        .env("GITHUB_SHA", sha);
    if let Some(base_ref) = base_ref {
        command.env("GITHUB_BASE_REF", base_ref);
    }
    if let Some(head_ref) = head_ref {
        command.env("GITHUB_HEAD_REF", head_ref);
    }
}

fn check_pull_request_result(
    command: &mut Command,
    report: &Path,
    work_item: &str,
    case: &str,
    accepts: bool,
) -> Result<(), String> {
    let expected_exit = i32::from(!accepts);
    let output = command
        .output()
        .map_err(|error| format!("launch synthetic PR case {case}: {error}"))?;
    if output.status.code() != Some(expected_exit) {
        return Err(format!(
            "PR case {case}: expected exit {expected_exit}, got {output:?}"
        ));
    }
    let report = read_governance_report(report)?;
    let expected = (!accepts).then_some("missing_terminal_decision");
    check_governance_findings(&report, expected, case)?;
    let lifecycle = if accepts {
        "awaiting_merge_close"
    } else {
        "closure_missing"
    };
    check_report_lifecycle_state(&report, work_item, lifecycle, case)?;
    if report["findings"].as_array().is_some_and(|findings| {
        findings.iter().any(|finding| {
            finding["workItemId"] == work_item && finding["code"] == "missing_terminal_decision"
        })
    }) == accepts
    {
        return Err(format!(
            "PR case {case}: unexpected terminal finding: {report}"
        ));
    }
    Ok(())
}
