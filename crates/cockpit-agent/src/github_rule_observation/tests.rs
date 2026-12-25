use super::*;
use cockpit_core::governance::governance_assurance::HostEvidence;
use serde_json::json;

fn target() -> GithubRuleTarget {
    GithubRuleTarget::new(73, "Org", "Project", "policy/live", &"a".repeat(40)).unwrap()
}

fn repo() -> serde_json::Value {
    json!({"id":73,"full_name":"org/project"})
}

fn reference(oid: &str) -> serde_json::Value {
    json!({"ref":"refs/heads/policy/live","object":{"type":"commit","sha":oid}})
}

#[test]
fn exact_binding_reports_metadata_even_when_rules_look_protected_but_never_enforces() {
    let binding = target();
    let same = reference(&"a".repeat(40));
    let rules =
        json!([{"type":"update","ruleset_id":42}, {"type":"non_fast_forward","ruleset_id":42}]);
    let read = read_observations(&binding, &repo(), &same, Some(&rules), &same, &repo());
    let GithubRuleObservation::Observed(observed) = read else {
        panic!("{read:?}")
    };
    assert_eq!(observed.repository_id(), 73);
    assert_eq!(observed.rule_ref(), "refs/heads/policy/live");
    assert!(observed.matches_expected_authority());
    assert_eq!(observed.observed_oid(), "a".repeat(40));
    assert_eq!(observed.visible_rules(), VisibleGithubRules::Metadata(2));
    assert_eq!(observed.host_evidence(), HostEvidence::Unverified);
}

#[test]
fn wrong_repository_branch_object_and_moving_ref_fail_closed() {
    let binding = target();
    let same = reference(&"a".repeat(40));
    let repo = repo();
    let other_repo = json!({"id":74,"full_name":"org/project"});
    let other_ref =
        json!({"ref":"refs/heads/else","object":{"type":"commit","sha":"a".repeat(40)}});
    let blob =
        json!({"ref":"refs/heads/policy/live","object":{"type":"blob","sha":"a".repeat(40)}});
    let newer = reference(&"b".repeat(40));
    for read in [
        read_observations(&binding, &other_repo, &same, None, &same, &repo),
        read_observations(&binding, &repo, &same, None, &same, &other_repo),
        read_observations(&binding, &repo, &other_ref, None, &other_ref, &repo),
        read_observations(&binding, &repo, &blob, None, &blob, &repo),
        read_observations(&binding, &repo, &same, None, &newer, &repo),
    ] {
        assert!(
            matches!(read, GithubRuleObservation::Unverified(_)),
            "{read:?}"
        );
    }
    let GithubRuleObservation::Observed(drift) =
        read_observations(&binding, &repo, &newer, Some(&json!([])), &newer, &repo)
    else {
        panic!()
    };
    assert!(!drift.matches_expected_authority());
    assert_eq!(drift.visible_rules(), VisibleGithubRules::Metadata(0));
    assert_eq!(drift.host_evidence(), HostEvidence::Unverified);
}

#[test]
fn missing_or_malformed_rule_metadata_not_empty_and_reads_have_fixed_paths() {
    let binding = target();
    let same = reference(&"a".repeat(40));
    for shape in [
        None,
        Some(json!({"bypass_actors": []})),
        Some(json!([{"type":"unknown"}])),
    ] {
        let GithubRuleObservation::Observed(observed) =
            read_observations(&binding, &repo(), &same, shape.as_ref(), &same, &repo())
        else {
            panic!()
        };
        assert_eq!(observed.visible_rules(), VisibleGithubRules::Unavailable);
        assert_eq!(observed.host_evidence(), HostEvidence::Unverified);
    }
    assert_eq!(
        binding.ref_path(),
        "repos/org/project/git/ref/heads/policy%2Flive"
    );
    assert_eq!(
        binding.rules_path(),
        "repos/org/project/rules/branches/policy%2Flive"
    );
    for (owner, repository, branch) in [
        ("Org?x", "Project", "main"),
        ("Org", "../group", "main"),
        ("Org", "Project", "refs/ai-cockpit/governance/rules"),
        ("Org", "Project", "x?next=y"),
        ("Org", "Project", "x//y"),
        ("Org", "Project", ".git"),
        ("Org", "Project", "x/y.lock"),
        ("Org", "Project", "x%2Fy"),
        ("Org", "Project", "x..y"),
    ] {
        assert!(GithubRuleTarget::new(73, owner, repository, branch, &"a".repeat(40)).is_none());
    }
}

#[test]
fn real_port_uses_only_get_and_pinned_hostname() {
    let binding = target();
    let binary = if cfg!(windows) {
        "C:/trusted/gh.exe"
    } else {
        "/usr/local/bin/gh"
    };
    let observer = GithubRuleReadOnly::new(std::path::Path::new(binary)).unwrap();
    let command = observer.command(&binding.rules_path());
    let args: Vec<_> = command
        .get_args()
        .map(|value| value.to_str().unwrap())
        .collect();
    assert_eq!(
        &args[..5],
        ["api", "--hostname", "github.com", "--method", "GET"]
    );
    assert_eq!(
        args.last(),
        Some(&"repos/org/project/rules/branches/policy%2Flive")
    );
    assert!(GithubRuleReadOnly::new(std::path::Path::new("gh")).is_none());
}

#[test]
fn transport_sequence_reports_exact_drift_and_stops_on_unbound_repo() {
    let binding = target();
    let binary = if cfg!(windows) {
        "C:/trusted/gh.exe"
    } else {
        "/usr/local/bin/gh"
    };
    let observer = GithubRuleReadOnly::new(std::path::Path::new(binary)).unwrap();
    let mut queries = Vec::new();
    let out = observer.observe_with(&binding, |path| {
        queries.push(path.to_owned());
        Some(json!({"id":74,"full_name":"org/project"}))
    });
    assert_eq!(
        out,
        GithubRuleObservation::Unverified(UnverifiedGithubRuleReason::RepositoryBinding)
    );
    assert_eq!(queries, ["repos/org/project"]);

    queries.clear();
    let oid = "b".repeat(40);
    let out = observer.observe_with(&binding, |path| {
        queries.push(path.to_owned());
        if path == binding.repo_path() {
            Some(repo())
        } else if path == binding.ref_path() {
            Some(reference(&oid))
        } else {
            None
        }
    });
    let GithubRuleObservation::Observed(facts) = out else {
        panic!()
    };
    assert_eq!(facts.observed_oid(), oid);
    assert_eq!(facts.expected_authority_oid(), "a".repeat(40));
    assert!(!facts.matches_expected_authority());
    assert_eq!(facts.visible_rules(), VisibleGithubRules::Unavailable);
    assert_eq!(facts.host_evidence(), HostEvidence::Unverified);
    assert_eq!(
        queries,
        [
            binding.repo_path(),
            binding.ref_path(),
            binding.rules_path(),
            binding.ref_path(),
            binding.repo_path(),
        ]
    );
}
