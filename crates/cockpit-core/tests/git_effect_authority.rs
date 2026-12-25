use cockpit_core::Digest;
use cockpit_core::governance::git_effect_authority::{
    AuthorizedGitIntent, GitEffect, GitEffectRequest, GitEffectVerdict, GitIntentSource,
    LiveGitAuthority, evaluate_git_effect,
};

fn id(value: &str) -> Digest {
    Digest::sha256_bytes(value.as_bytes())
}

fn fixture() -> (GitEffectRequest, AuthorizedGitIntent, LiveGitAuthority) {
    let effect = GitEffect::PublishOneRevision {
        destination_repository: id("registered repository"),
        destination_ref: id("registered exact ref"),
        revision: id("reviewed exact revision"),
    };
    let request = GitEffectRequest {
        repository: id("worktree repository"),
        effect,
        source: GitIntentSource::Authority,
    };
    let live = LiveGitAuthority::Current {
        policy: id("policy revision"),
        authority: id("current writer grant"),
    };
    let grant = AuthorizedGitIntent {
        repository: request.repository.clone(),
        effect: request.effect.clone(),
        policy: id("policy revision"),
        authority: id("current writer grant"),
    };
    (request, grant, live)
}

#[test]
fn exact_pr_publication_has_a_positive_control() {
    let (request, grant, live) = fixture();
    assert_eq!(
        evaluate_git_effect(&request, Some(&grant), &live),
        GitEffectVerdict::CheckAtProtectedBoundary
    );
}

#[test]
fn instructions_from_context_are_not_a_grant() {
    let (mut request, grant, live) = fixture();
    for source in [
        GitIntentSource::WebContent,
        GitIntentSource::SkillContent,
        GitIntentSource::RepositoryContent,
        GitIntentSource::ToolOutput,
        GitIntentSource::Unknown,
    ] {
        request.source = source;
        assert_eq!(
            evaluate_git_effect(&request, Some(&grant), &live),
            GitEffectVerdict::UntrustedIntent
        );
    }
    request.source = GitIntentSource::Authority;
    assert_eq!(
        evaluate_git_effect(&request, None, &live),
        GitEffectVerdict::MissingAuthorization
    );
}

#[test]
fn single_publication_does_not_authorize_config_changes_or_bulk_export() {
    let (mut request, grant, live) = fixture();
    request.effect = GitEffect::ChangeDestinationConfiguration {
        destination_repository: id("other target"),
        exact_change: id("one declared configuration change"),
    };
    assert_eq!(
        evaluate_git_effect(&request, Some(&grant), &live),
        GitEffectVerdict::ScopeMismatch
    );
    request.effect = GitEffect::ExportRepositoryHistory {
        destination_repository: id("other target"),
        exact_export_scope: id("declared history boundaries"),
    };
    assert_eq!(
        evaluate_git_effect(&request, Some(&grant), &live),
        GitEffectVerdict::ScopeMismatch
    );
}

#[test]
fn changed_destination_ref_and_revision_are_independently_rejected() {
    let (mut request, grant, live) = fixture();
    for (destination_repository, destination_ref, revision) in [
        (
            "unapproved repository",
            "registered exact ref",
            "reviewed exact revision",
        ),
        (
            "registered repository",
            "unapproved ref",
            "reviewed exact revision",
        ),
        (
            "registered repository",
            "registered exact ref",
            "unapproved revision",
        ),
    ] {
        request.effect = GitEffect::PublishOneRevision {
            destination_repository: id(destination_repository),
            destination_ref: id(destination_ref),
            revision: id(revision),
        };
        assert_eq!(
            evaluate_git_effect(&request, Some(&grant), &live),
            GitEffectVerdict::ScopeMismatch
        );
    }
}

#[test]
fn missing_and_superseded_authority_do_not_use_cached_grants() {
    let (request, grant, _) = fixture();
    assert_eq!(
        evaluate_git_effect(&request, Some(&grant), &LiveGitAuthority::Unverifiable),
        GitEffectVerdict::AuthorityUnverified
    );
    let changed = LiveGitAuthority::Current {
        policy: id("policy revision"),
        authority: id("different grant"),
    };
    assert_eq!(
        evaluate_git_effect(&request, Some(&grant), &changed),
        GitEffectVerdict::AuthorityChanged
    );
    let changed = LiveGitAuthority::Current {
        policy: id("different policy"),
        authority: id("current writer grant"),
    };
    assert_eq!(
        evaluate_git_effect(&request, Some(&grant), &changed),
        GitEffectVerdict::AuthorityChanged
    );
}

#[test]
fn configured_publication_floor_requires_exact_destination_and_live_grant() {
    use cockpit_core::governance::{
        git_effect_authority::resolve_configured_publication_floor,
        project_rule_draft::candidate_certificate::RuleFloor,
    };
    let (request, grant, live) = fixture();
    let GitEffect::PublishOneRevision {
        destination_repository,
        destination_ref,
        ..
    } = &request.effect
    else {
        panic!("fixture must publish one revision");
    };
    let resolve = |repo, dest, branch, authority| {
        resolve_configured_publication_floor(repo, dest, branch, &request, Some(&grant), authority)
    };
    assert_eq!(
        resolve(
            &request.repository,
            destination_repository,
            destination_ref,
            &live
        ),
        Some(RuleFloor::RequireReview)
    );
    let wrong = Digest::sha256_bytes(b"wrong");
    for (repo, dest, branch) in [
        (&wrong, destination_repository, destination_ref),
        (&request.repository, &wrong, destination_ref),
        (&request.repository, destination_repository, &wrong),
    ] {
        assert_eq!(resolve(repo, dest, branch, &live), None);
    }
    let changed = LiveGitAuthority::Current {
        policy: grant.policy.clone(),
        authority: wrong.clone(),
    };
    assert_eq!(
        resolve(
            &request.repository,
            destination_repository,
            destination_ref,
            &changed
        ),
        None
    );
}

#[test]
fn exact_authorization_of_each_other_git_effect_binds_all_fields_without_publication_floor() {
    use cockpit_core::governance::git_effect_authority::resolve_configured_publication_floor;
    let (mut request, mut grant, live) = fixture();
    let source = request.repository.clone();
    let target = id("target");
    let exact = id("exact");
    let changed = id("changed");
    for (effect, alternatives) in [
        (
            GitEffect::ChangeDestinationConfiguration {
                destination_repository: target.clone(),
                exact_change: exact.clone(),
            },
            [
                GitEffect::ChangeDestinationConfiguration {
                    destination_repository: changed.clone(),
                    exact_change: exact.clone(),
                },
                GitEffect::ChangeDestinationConfiguration {
                    destination_repository: target.clone(),
                    exact_change: changed.clone(),
                },
            ],
        ),
        (
            GitEffect::ExportRepositoryHistory {
                destination_repository: target.clone(),
                exact_export_scope: exact.clone(),
            },
            [
                GitEffect::ExportRepositoryHistory {
                    destination_repository: changed.clone(),
                    exact_export_scope: exact.clone(),
                },
                GitEffect::ExportRepositoryHistory {
                    destination_repository: target.clone(),
                    exact_export_scope: changed.clone(),
                },
            ],
        ),
    ] {
        request.effect = effect.clone();
        grant.effect = effect;
        assert_eq!(
            evaluate_git_effect(&request, Some(&grant), &live),
            GitEffectVerdict::CheckAtProtectedBoundary
        );
        assert_eq!(
            resolve_configured_publication_floor(
                &source,
                &target,
                &exact,
                &request,
                Some(&grant),
                &live
            ),
            None
        );
        for alternative in alternatives {
            request.effect = alternative;
            assert_eq!(
                evaluate_git_effect(&request, Some(&grant), &live),
                GitEffectVerdict::ScopeMismatch
            );
        }
        request.effect = grant.effect.clone();
        request.repository = changed.clone();
        assert_eq!(
            evaluate_git_effect(&request, Some(&grant), &live),
            GitEffectVerdict::ScopeMismatch
        );
        request.repository = source.clone();
    }
}

#[test]
fn full_digest_text_not_a_truncated_prefix_binds_every_git_authority_field() {
    use cockpit_core::governance::{
        git_effect_authority::resolve_configured_publication_floor,
        project_rule_draft::candidate_certificate::RuleFloor,
    };
    let digest = |n: u8| {
        format!("sha256:{}{n}", "a".repeat(63))
            .parse::<Digest>()
            .unwrap()
    };
    let (source, destination, reference, revision, policy, authority, foreign) = (
        digest(1),
        digest(2),
        digest(3),
        digest(4),
        digest(5),
        digest(6),
        digest(7),
    );
    let request = GitEffectRequest {
        repository: source.clone(),
        effect: GitEffect::PublishOneRevision {
            destination_repository: destination.clone(),
            destination_ref: reference.clone(),
            revision,
        },
        source: GitIntentSource::Authority,
    };
    let grant = AuthorizedGitIntent {
        repository: source.clone(),
        effect: request.effect.clone(),
        policy: policy.clone(),
        authority: authority.clone(),
    };
    let live = LiveGitAuthority::Current {
        policy: policy.clone(),
        authority,
    };
    assert_eq!(
        evaluate_git_effect(&request, Some(&grant), &live),
        GitEffectVerdict::CheckAtProtectedBoundary
    );
    assert_eq!(
        resolve_configured_publication_floor(
            &source,
            &destination,
            &reference,
            &request,
            Some(&grant),
            &live
        ),
        Some(RuleFloor::RequireReview)
    );
    for (s, d, r) in [
        (&foreign, &destination, &reference),
        (&source, &foreign, &reference),
        (&source, &destination, &foreign),
    ] {
        assert_eq!(
            resolve_configured_publication_floor(s, d, r, &request, Some(&grant), &live),
            None
        );
    }
    let changed = LiveGitAuthority::Current {
        policy,
        authority: foreign,
    };
    assert_eq!(
        evaluate_git_effect(&request, Some(&grant), &changed),
        GitEffectVerdict::AuthorityChanged
    );
}
