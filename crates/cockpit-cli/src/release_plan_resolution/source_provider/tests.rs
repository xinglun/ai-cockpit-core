use super::*;
use serde_json::json;

pub(super) fn proof() -> (SourceReleaseTarget, NonZeroU64, ObservedSource) {
    let base = "a".repeat(40);
    let head = "b".repeat(40);
    let merge = "c".repeat(40);
    let test = "d".repeat(40);
    let tree = "e".repeat(40);
    let from = |value| serde_json::from_value(value);
    let repository = from(json!({ "id": 11, "default_branch": "main" })).unwrap();
    let facts = ObservedSource {
        repository,
        pull: serde_json::from_value(json!({
            "number": 12, "merged": true, "state": "closed", "merge_commit_sha": merge,
            "base": { "ref": "main", "sha": base, "repo": { "id": 11 } },
            "head": { "ref": "change", "sha": head, "repo": { "id": 11 } },
        })).unwrap(),
        merge: serde_json::from_value(json!({
            "sha": merge, "tree": { "sha": tree },
            "parents": [{ "sha": base }, { "sha": head }],
        })).unwrap(),
        workflow: serde_json::from_value(json!({ "id": 13, "path": CI_PATH })).unwrap(),
        run: serde_json::from_value(json!({
            "id": 14, "workflow_id": 13, "run_attempt": 1, "path": CI_PATH, "repository": { "id": 11 },
            "head_sha": head, "event": "pull_request", "status": "completed",
            "conclusion": "success", "pull_requests": []
        })).unwrap(),
        binding: serde_json::from_value(json!({
            "schemaVersion": 1, "kind": "ci_revision_binding", "eventName": "pull_request",
            "sourceHeadRevision": head, "routeHeadRevision": head, "testedRevision": test,
            "eventBaseRevision": base, "testedBaseRevision": base, "testedParents": [base, head],
        })).unwrap(),
        tested: serde_json::from_value(json!({
            "sha": test, "tree": { "sha": tree },
            "parents": [{ "sha": base }, { "sha": head }],
        })).unwrap(),
    };
    (
        SourceReleaseTarget {
            repository_id: facts.repository.id,
            default_branch: "main".into(),
            source_revision: merge,
            source_tree: tree,
            pull_request: facts.pull.number,
            required_workflow: facts.workflow.id,
        },
        facts.run.id,
        facts,
    )
}

#[test]
fn dispatch_authority_is_independent_of_the_green_ci_evidence() {
    let (target, run, _) = proof();
    let attempt = NonZeroU64::new(1).unwrap();
    let mut facts: ReleaseRun = serde_json::from_value(json!({
        "id": run, "run_attempt": attempt, "event": "workflow_dispatch",
        "path": ".github/workflows/release.yml", "head_branch": "main",
        "head_sha": target.source_revision, "repository": { "id": target.repository_id },
        "actor": { "login": "maintainer", "type": "User" },
        "triggering_actor": { "login": "maintainer", "type": "User" },
    }))
    .unwrap();
    validate_dispatch(&facts, &target, run, attempt, "maintainer", "admin").unwrap();
    assert!(validate_dispatch(&facts, &target, run, attempt, "maintainer", "write").is_err());
    assert!(validate_dispatch(&facts, &target, run, attempt, "unrelated", "admin").is_err());
    facts.triggering_actor.login = "different-actor".into();
    assert!(validate_dispatch(&facts, &target, run, attempt, "maintainer", "admin").is_err());
}

#[test]
fn accepts_realistic_shape_without_run_pull_request_list() {
    let (target, run, facts) = proof();
    verify_provider_source(&target, run, facts).unwrap();
}

#[test]
fn refuses_artifact_or_independent_tested_tree_substitution() {
    let (target, run, mut facts) = proof();
    facts.binding.tested_revision = "f".repeat(40);
    assert!(verify_provider_source(&target, run, facts).is_err());

    let (target, run, mut facts) = proof();
    facts.tested.tree.sha = "f".repeat(40);
    assert!(verify_provider_source(&target, run, facts).is_err());
}

#[test]
fn refuses_a_green_run_with_an_omitted_or_skipped_required_job() {
    let mut result = Jobs {
        total_count: REQUIRED_CI_JOBS.len(),
        jobs: REQUIRED_CI_JOBS
            .iter()
            .map(|name| Job {
                name: (*name).to_owned(),
                status: "completed".into(),
                conclusion: Some("success".into()),
                provider: JobProviderIdentity::default(),
            })
            .collect(),
    };
    verify_required_jobs(&result, None).unwrap();
    result.jobs[0].conclusion = Some("skipped".into());
    assert!(verify_required_jobs(&result, None).is_err());
    result.jobs.remove(0);
    result.total_count -= 1;
    assert!(verify_required_jobs(&result, None).is_err());
}

#[test]
fn refuses_same_repository_wrong_workflow_and_wrong_run() {
    let (target, run, mut facts) = proof();
    facts.run.path = ".github/workflows/release.yml".into();
    assert!(verify_provider_source(&target, run, facts).is_err());

    let (target, _, facts) = proof();
    assert!(verify_provider_source(&target, NonZeroU64::new(99).unwrap(), facts).is_err());
}

#[test]
fn verified_impact_only_admits_exact_completed_unstarted_optional_jobs() {
    let (_, _, facts) = proof();
    let mut result = Jobs {
        total_count: REQUIRED_CI_JOBS.len(),
        jobs: REQUIRED_CI_JOBS
            .iter()
            .map(|name| Job {
                name: (*name).to_owned(),
                status: "completed".into(),
                conclusion: Some("success".into()),
                provider: JobProviderIdentity::default(),
            })
            .collect(),
    };
    let authorization = VerifiedSkippedJobs {
        run_id: facts.run.id,
        run_attempt: facts.run.run_attempt,
        reviewed_revision: facts.run.head_sha,
        tested_revision: facts.tested.sha,
        names: ["macos-workspace"].into_iter().collect(),
    };
    let confirmation = Some(&authorization);
    verify_required_jobs(&result, None).unwrap();
    let mac = result
        .jobs
        .iter()
        .position(|job| job.name == "macos-workspace")
        .unwrap();
    result.jobs[mac].conclusion = Some("skipped".into());
    assert!(
        verify_required_jobs(&result, confirmation).is_err(),
        "status alone cannot establish an unstarted job"
    );
    result.jobs[mac].provider = JobProviderIdentity {
        id: NonZeroU64::new(81),
        run_id: Some(authorization.run_id),
        run_attempt: Some(authorization.run_attempt),
        head_sha: Some(authorization.tested_revision.clone()),
        steps: Some(Vec::new()),
    };
    assert!(
        verify_required_jobs(&result, None).is_err(),
        "an actual skip is not approval to skip"
    );
    verify_required_jobs(&result, confirmation).unwrap();
    result.jobs[mac].provider.run_attempt = NonZeroU64::new(100);
    assert!(
        verify_required_jobs(&result, confirmation).is_err(),
        "stale attempt"
    );
    result.jobs[mac].provider.run_attempt = None;
    verify_required_jobs(&result, confirmation).unwrap();
    result.jobs[mac].provider.steps = Some(vec![json!({"name":"actually started"})]);
    assert!(
        verify_required_jobs(&result, confirmation).is_err(),
        "a partially executed job cannot count as omitted"
    );
    result.jobs[mac].provider.steps = Some(Vec::new());
    result.jobs[mac].conclusion = Some("cancelled".into());
    assert!(
        verify_required_jobs(&result, confirmation).is_err(),
        "cancellation is not omission"
    );
    result.jobs[mac].conclusion = Some("skipped".into());
    result.jobs[0].conclusion = Some("skipped".into());
    assert!(
        verify_required_jobs(&result, confirmation).is_err(),
        "mandatory route cannot be skipped"
    );
    result.jobs[0].conclusion = Some("success".into());
    result.total_count += 1;
    assert!(
        verify_required_jobs(&result, confirmation).is_err(),
        "incomplete attempt job listing"
    );
    result.jobs.remove(mac);
    result.total_count = result.jobs.len();
    assert!(
        verify_required_jobs(&result, confirmation).is_err(),
        "missing job is not an exact skip"
    );
}

#[test]
fn release_branch_uses_green_main_only_as_the_anchor() {
    use cockpit_protocol::source_release::ReleaseBranchBinding;
    let (target, run, facts) = proof();
    let mut evidence = verify_provider_source(&target, run, facts).unwrap();
    let candidate = "f".repeat(40);
    evidence.branch_binding = Some(ReleaseBranchBinding {
        branch: "release/v2.0.1".into(),
        candidate_revision: candidate.clone(),
        candidate_tree: "1".repeat(40),
        workflow_revision: candidate.clone(),
        manifest_digest: cockpit_core::Digest::sha256_bytes(b"manifest"),
        run_id: NonZeroU64::new(77).unwrap(),
        run_attempt: NonZeroU64::new(1).unwrap(),
        actor: "maintainer".into(),
    });
    let plan = resolve_source_only_plan(evidence.clone(), "v2.0.1", None, false).unwrap();
    let request = &plan.plan.request;
    assert_eq!(request.source_revision, candidate);
    assert_eq!(request.head_revision, candidate);
    assert_eq!(request.base_revision, target.source_revision);
    assert_eq!(
        request
            .source_release_evidence
            .as_ref()
            .unwrap()
            .required_ci_run,
        run
    );
    assert!(resolve_source_only_plan(evidence, "v2.0.1", None, true).is_err());
}

#[cfg(unix)]
#[test]
fn provider_observation_deadline_refuses_actual_fixture() {
    use std::{fs, os::unix::fs::PermissionsExt, process::Command};
    let fixture = tempfile::tempdir().unwrap();
    let gh = fixture.path().join("gh");
    fs::write(&gh, "#!/bin/sh\nprintf called > \"$AI_COCKPIT_PROVIDER_DEADLINE_MARKER\"\nprintf '{\"ok\":true}\n'\n").unwrap();
    fs::set_permissions(&gh, fs::Permissions::from_mode(0o700)).unwrap();
    let marker = fixture.path().join("called");
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "release_plan_resolution::source_provider::tests::provider_deadline_fixture",
            "--nocapture",
        ])
        .env("PATH", fixture.path())
        .env("AI_COCKPIT_PROVIDER_DEADLINE_MARKER", &marker)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[cfg(unix)]
#[test]
fn provider_deadline_fixture() {
    let Some(marker) = std::env::var_os("AI_COCKPIT_PROVIDER_DEADLINE_MARKER") else {
        return;
    };
    let marker = std::path::PathBuf::from(marker);
    let root = marker.parent().unwrap();
    assert_eq!(
        github_json::<serde_json::Value>(root, "fixture").unwrap(),
        json!({"ok":true})
    );
    std::fs::remove_file(&marker).unwrap();
    cockpit_git::with_observation_deadline(std::time::Instant::now(), || {
        assert!(github_json::<serde_json::Value>(root, "fixture").is_err());
        assert!(verify_predecessor(root, "fixture/project", None, "v1.0.0").is_err());
        assert!(
            read_revision_binding(root, "fixture/project", NonZeroU64::new(1).unwrap()).is_err()
        );
        assert!(!marker.exists());
    });
}
