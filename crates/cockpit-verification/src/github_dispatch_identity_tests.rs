use super::*;

const SHA: &str = "1111111111111111111111111111111111111111";
const OTHER: &str = "2222222222222222222222222222222222222222";
const BLOB: &str = "3333333333333333333333333333333333333333";

#[test]
fn exact_api_run_path_actor_and_attempt_match_without_a_permission_decision() {
    let expected = DispatchIdentity {
        repository_id: NonZeroU64::new(11).unwrap(),
        run_id: NonZeroU64::new(13).unwrap(),
        attempt: NonZeroU64::new(2).unwrap(),
        workflow_path: ".github/workflows/release.yml",
        default_branch: "main",
        dispatched_head: SHA,
    };
    assert!(matches_workflow_dispatch(
        expected,
        "workflow_dispatch",
        expected
    ));
    for other in [
        DispatchIdentity {
            repository_id: NonZeroU64::new(12).unwrap(),
            ..expected
        },
        DispatchIdentity {
            run_id: NonZeroU64::new(14).unwrap(),
            ..expected
        },
        DispatchIdentity {
            attempt: NonZeroU64::new(1).unwrap(),
            ..expected
        },
        DispatchIdentity {
            workflow_path: DiagnosticWorkflow::FullReleaseTests.path(),
            ..expected
        },
        DispatchIdentity {
            default_branch: "other",
            ..expected
        },
        DispatchIdentity {
            dispatched_head: OTHER,
            ..expected
        },
    ] {
        assert!(!matches_workflow_dispatch(
            other,
            "workflow_dispatch",
            expected
        ));
    }
    assert!(!matches_workflow_dispatch(
        expected,
        "pull_request",
        expected
    ));
    assert!(same_human_actor(
        ("owner", "User"),
        ("owner", "User"),
        "owner"
    ));
    assert!(!same_human_actor(
        ("owner", "Bot"),
        ("owner", "User"),
        "owner"
    ));
    assert!(!same_human_actor(
        ("owner", "User"),
        ("foreign", "User"),
        "owner"
    ));
}

#[test]
fn existing_lexical_owner_route_keeps_workflows_and_actors_separate() {
    let request = ManagedOwnerContext {
        repository: "owner/repo",
        event: "workflow_dispatch",
        reference: "refs/heads/main",
        workflow_reference: "owner/repo/.github/workflows/verification-ci.yml@refs/heads/main",
        owner: "owner",
        actor: "owner",
        triggering_actor: "owner",
    };
    let observe =
        |request| observe_owner_context(request, DiagnosticWorkflow::SingleCaseCi, "main").unwrap();
    assert!(observe(request).matches_workflow_route && observe(request).matches_owner);
    assert!(
        !observe(ManagedOwnerContext {
            actor: "admin",
            ..request
        })
        .matches_owner
    );
    assert!(
        !observe(ManagedOwnerContext {
            triggering_actor: "another-owner",
            ..request
        })
        .matches_owner
    );
    assert!(
        !observe(ManagedOwnerContext {
            repository: "owner/..",
            ..request
        })
        .matches_workflow_route
    );
    assert!(
        !observe(ManagedOwnerContext {
            reference: "refs/tags/main",
            ..request
        })
        .matches_workflow_route
    );
    assert!(
        !observe_owner_context(request, DiagnosticWorkflow::FullReleaseTests, "main")
            .unwrap()
            .matches_workflow_route
    );
    assert!(
        observe_owner_context(
            ManagedOwnerContext {
                repository: "noslash",
                ..request
            },
            DiagnosticWorkflow::SingleCaseCi,
            "main"
        )
        .is_none()
    );
}

#[test]
fn controller_and_candidate_are_independently_exact_lowercase_git_objects() {
    let fact = DiagnosticSourceFacts {
        expected_workflow_sha: SHA,
        observed_workflow_sha: SHA,
        expected_workflow_blob: BLOB,
        observed_workflow_blob: BLOB,
        candidate_sha: OTHER,
        observed_candidate_sha: OTHER,
        expected_candidate_tree: BLOB,
        observed_candidate_tree: BLOB,
    };
    assert!(exact_diagnostic_source(fact));
    for foreign in [
        DiagnosticSourceFacts {
            observed_workflow_sha: OTHER,
            ..fact
        },
        DiagnosticSourceFacts {
            observed_workflow_blob: SHA,
            ..fact
        },
        DiagnosticSourceFacts {
            observed_candidate_sha: SHA,
            ..fact
        },
        DiagnosticSourceFacts {
            observed_candidate_tree: SHA,
            ..fact
        },
        DiagnosticSourceFacts {
            candidate_sha: "zero",
            observed_candidate_sha: "zero",
            ..fact
        },
    ] {
        assert!(!exact_diagnostic_source(foreign));
    }
    for malformed in [
        "0000000000000000000000000000000000000000",
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "1234",
        "",
    ] {
        assert!(!full_workflow_revision(malformed));
    }
}
