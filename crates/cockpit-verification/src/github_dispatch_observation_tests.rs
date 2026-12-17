use super::*;
use serde_json::json;

const HEAD: &str = "1111111111111111111111111111111111111111";
const WORKFLOW: &str = "2222222222222222222222222222222222222222";
const BLOB: &str = "3333333333333333333333333333333333333333";
const SOURCE: &str = "4444444444444444444444444444444444444444";
const TREE: &str = "5555555555555555555555555555555555555555";

fn expected() -> DiagnosticDispatchExpectation<'static> {
    let workflow = DiagnosticWorkflow::FullReleaseTests;
    DiagnosticDispatchExpectation {
        provider_identity: DispatchIdentity {
            repository_id: NonZeroU64::new(11).unwrap(),
            run_id: NonZeroU64::new(29).unwrap(),
            attempt: NonZeroU64::new(2).unwrap(),
            workflow_path: workflow.path(),
            default_branch: "main",
            dispatched_head: HEAD,
        },
        workflow,
        managed_context: ManagedOwnerContext {
            repository: "owner/repo",
            event: "workflow_dispatch",
            reference: "refs/heads/main",
            workflow_reference: "owner/repo/.github/workflows/release-verification.yml@refs/heads/main",
            owner: "owner",
            actor: "owner",
            triggering_actor: "owner",
        },
        source: DiagnosticSourceFacts {
            expected_workflow_sha: WORKFLOW,
            observed_workflow_sha: WORKFLOW,
            expected_workflow_blob: BLOB,
            observed_workflow_blob: BLOB,
            candidate_sha: SOURCE,
            observed_candidate_sha: SOURCE,
            expected_candidate_tree: TREE,
            observed_candidate_tree: TREE,
        },
        phase: ObservedRunPhase::InProgress,
        scope: DiagnosticRequestScope::TestsOnly,
    }
}

fn fixture() -> Value {
    json!({
        "id": 29, "run_attempt": 2, "event": "workflow_dispatch",
        "path": DiagnosticWorkflow::FullReleaseTests.path(), "head_branch": "main", "head_sha": HEAD,
        "repository": {"id": 11, "full_name": "owner/repo", "owner": {"login": "owner"}},
        "actor": {"login":"owner","type":"User"}, "triggering_actor":{"login":"owner","type":"User"},
        "status":"in_progress", "conclusion":null
    })
}

fn decode(payload: Value) -> GitHubDispatchObservation {
    serde_json::from_value(payload).unwrap()
}

#[test]
fn diagnostics_match_distinct_source_and_controller_without_publisher_authority() {
    let actual = decode(fixture());
    assert_eq!(
        compare_test_only_provider_observation(&actual, expected()),
        Ok(())
    );
    assert_eq!(
        compare_test_only_provider_observation(
            &actual,
            DiagnosticDispatchExpectation {
                scope: DiagnosticRequestScope::IncludesPublication,
                ..expected()
            }
        ),
        Err(DiagnosticObservationMismatch::NotTestOnly)
    );
    assert_eq!(
        compare_test_only_provider_observation(
            &actual,
            DiagnosticDispatchExpectation {
                source: DiagnosticSourceFacts {
                    observed_candidate_sha: HEAD,
                    ..expected().source
                },
                ..expected()
            }
        ),
        Err(DiagnosticObservationMismatch::SourceIdentity)
    );
}

#[test]
fn rejects_foreign_identity_actor_and_attempt() {
    use DiagnosticObservationMismatch as Denied;
    for (pointer, value, error) in [
        ("/id", json!(20), Denied::DispatchIdentity),
        ("/run_attempt", json!(1), Denied::DispatchIdentity),
        ("/head_branch", json!("other"), Denied::DispatchIdentity),
        ("/head_sha", json!(SOURCE), Denied::DispatchIdentity),
        ("/event", json!("pull_request"), Denied::DispatchIdentity),
        (
            "/path",
            json!(".github/workflows/release.yml"),
            Denied::DispatchIdentity,
        ),
        ("/repository/id", json!(12), Denied::DispatchIdentity),
        (
            "/repository/full_name",
            json!("owner/foreign"),
            Denied::DispatchIdentity,
        ),
        ("/repository/owner/login", json!("foreign"), Denied::Owner),
        ("/actor/login", json!("foreign"), Denied::Owner),
        ("/triggering_actor/type", json!("Bot"), Denied::Owner),
    ] {
        let mut payload = fixture();
        *payload.pointer_mut(pointer).unwrap() = value;
        assert_eq!(
            compare_test_only_provider_observation(&decode(payload), expected()),
            Err(error),
            "{pointer}"
        );
    }
    let mut invalid = fixture();
    invalid["run_attempt"] = json!(0);
    assert!(serde_json::from_value::<GitHubDispatchObservation>(invalid).is_err());
}

#[test]
fn phase_match_is_explicit_and_does_not_expand_formal_publication_auth() {
    let mut payload = fixture();
    let completed = DiagnosticDispatchExpectation {
        phase: ObservedRunPhase::CompletedSuccess,
        ..expected()
    };
    assert_eq!(
        compare_test_only_provider_observation(&decode(payload.clone()), completed),
        Err(DiagnosticObservationMismatch::Phase)
    );
    payload["status"] = json!("completed");
    payload["conclusion"] = json!("success");
    assert!(compare_test_only_provider_observation(&decode(payload.clone()), completed).is_ok());
    for (status, conclusion) in [
        (json!("queued"), Value::Null),
        (json!("completed"), json!("cancelled")),
        (json!("completed"), Value::Null),
        (json!({"malformed":"completed"}), json!("success")),
    ] {
        payload["status"] = status;
        payload["conclusion"] = conclusion;
        assert_eq!(
            compare_test_only_provider_observation(&decode(payload.clone()), completed),
            Err(DiagnosticObservationMismatch::Phase)
        );
    }

    payload["path"] = json!(".github/workflows/release.yml");
    payload["repository"] = json!({"id":11});
    payload.as_object_mut().unwrap().remove("conclusion");
    let formal = DispatchIdentity {
        workflow_path: ".github/workflows/release.yml",
        ..expected().provider_identity
    };
    assert!(decode(payload).matches_dispatch(formal));
}
