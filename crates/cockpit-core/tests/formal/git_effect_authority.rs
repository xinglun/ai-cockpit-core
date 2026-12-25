use vstd::prelude::*;

#[path = "../../src/governance/git_effect_authority/rule.rs"]
mod rule;
use rule::{
    configured_publication_floor, configured_publication_matches, exact_git_effect_scope,
    git_effect_reviewed_verdict, select_git_effect_verdict,
};

verus! {
    enum GitIntentSource { Authority, WebContent, SkillContent, RepositoryContent, ToolOutput, Unknown }
    enum GitEffect<'a> {
        PublishOneRevision { destination_repository: &'a str, destination_ref: &'a str, revision: &'a str },
        ChangeDestinationConfiguration { destination_repository: &'a str, exact_change: &'a str },
        ExportRepositoryHistory { destination_repository: &'a str, exact_export_scope: &'a str },
    }
    struct GitEffectRequest<'a> { repository: &'a str, effect: GitEffect<'a>, source: GitIntentSource }
    struct AuthorizedGitIntent<'a> { repository: &'a str, effect: GitEffect<'a>, policy: &'a str, authority: &'a str }
    enum LiveGitAuthority<'a> { Current { policy: &'a str, authority: &'a str }, Unverifiable }
    enum GitEffectVerdict {
        UntrustedIntent,
        MissingAuthorization,
        ScopeMismatch,
        AuthorityUnverified,
        AuthorityChanged,
        CheckAtProtectedBoundary,
    }
    enum RuleFloor { Allow, RequireReview, Deny }

    spec fn effect_fields_match(recorded: &GitEffect, requested: &GitEffect) -> bool {
        match (recorded, requested) {
            (GitEffect::PublishOneRevision { destination_repository: a, destination_ref: b, revision: c },
             GitEffect::PublishOneRevision { destination_repository: x, destination_ref: y, revision: z }) =>
                a@ == x@ && b@ == y@ && c@ == z@,
            (GitEffect::ChangeDestinationConfiguration { destination_repository: a, exact_change: b },
             GitEffect::ChangeDestinationConfiguration { destination_repository: x, exact_change: y }) =>
                a@ == x@ && b@ == y@,
            (GitEffect::ExportRepositoryHistory { destination_repository: a, exact_export_scope: b },
             GitEffect::ExportRepositoryHistory { destination_repository: x, exact_export_scope: y }) =>
                a@ == x@ && b@ == y@,
            _ => false,
        }
    }

    fn protected_boundary_requires_intent_scope_and_current_authority(
        request: &GitEffectRequest, authorization: Option<&AuthorizedGitIntent>, live: &LiveGitAuthority,
    ) -> (verdict: GitEffectVerdict)
        ensures verdict == if request.source != GitIntentSource::Authority {
            GitEffectVerdict::UntrustedIntent
        } else {
            match authorization {
                None => GitEffectVerdict::MissingAuthorization,
                Some(grant) => if grant.repository@ != request.repository@ || !effect_fields_match(&grant.effect, &request.effect) {
                    GitEffectVerdict::ScopeMismatch
                } else {
                    match live {
                        LiveGitAuthority::Unverifiable => GitEffectVerdict::AuthorityUnverified,
                        LiveGitAuthority::Current { policy, authority } =>
                            if grant.policy@ == policy@ && grant.authority@ == authority@ {
                                GitEffectVerdict::CheckAtProtectedBoundary
                            } else {
                                GitEffectVerdict::AuthorityChanged
                            },
                    }
                },
            }
        },
    {
        git_effect_reviewed_verdict!(request, authorization, live)
    }

    fn configured_floor_requires_exact_source_destination_ref_and_current_authority(
        repository: &&str, destination: &&str, reference: &&str,
        request: &GitEffectRequest, authorization: Option<&AuthorizedGitIntent>, live: &LiveGitAuthority,
    ) -> (floor: Option<RuleFloor>)
        ensures
            (floor == Some(RuleFloor::RequireReview)) <==> (
                repository@ == request.repository@
                && (match &request.effect {
                    GitEffect::PublishOneRevision { destination_repository, destination_ref, .. } =>
                        destination@ == destination_repository@ && reference@ == destination_ref@,
                    _ => false,
                })
                && request.source == GitIntentSource::Authority
                && authorization.is_some()
                && authorization->0.repository@ == request.repository@
                && effect_fields_match(&authorization->0.effect, &request.effect)
                && (match live {
                    LiveGitAuthority::Current { policy, authority } =>
                        authorization->0.policy@ == policy@ && authorization->0.authority@ == authority@,
                    LiveGitAuthority::Unverifiable => false,
                })
            ),
            floor.is_none() || floor == Some(RuleFloor::RequireReview),
    {
        configured_publication_floor!(
            repository, destination, reference, request,
            protected_boundary_requires_intent_scope_and_current_authority(request, authorization, live)
        )
    }

    #[cfg(cockpit_verus_wrong_publication_destination)]
    fn wrong_destination_cannot_acquire_a_product_floor() {
        let request = GitEffectRequest { repository: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", source: GitIntentSource::Authority,
            effect: GitEffect::PublishOneRevision { destination_repository: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa2", destination_ref: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa3", revision: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa4" } };
        let grant = AuthorizedGitIntent { repository: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", policy: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa5", authority: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa6",
            effect: GitEffect::PublishOneRevision { destination_repository: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa2", destination_ref: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa3", revision: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa4" } };
        let live = LiveGitAuthority::Current { policy: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa5", authority: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa6" };
        let matched = configured_floor_requires_exact_source_destination_ref_and_current_authority(
            &"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", &"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa7", &"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa3", &request, Some(&grant), &live,
        ).is_some();
        proof { assert(matched); }
    }

    #[cfg(cockpit_verus_stale_publication_authority)]
    fn stale_authority_cannot_acquire_a_product_floor() {
        let request = GitEffectRequest { repository: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", source: GitIntentSource::Authority,
            effect: GitEffect::PublishOneRevision { destination_repository: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa2", destination_ref: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa3", revision: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa4" } };
        let grant = AuthorizedGitIntent { repository: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", policy: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa5", authority: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa6",
            effect: GitEffect::PublishOneRevision { destination_repository: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa2", destination_ref: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa3", revision: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa4" } };
        let live = LiveGitAuthority::Current { policy: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa5", authority: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa7" };
        let matched = configured_floor_requires_exact_source_destination_ref_and_current_authority(
            &"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", &"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa2", &"sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa3", &request, Some(&grant), &live,
        ).is_some();
        proof { assert(matched); }
    }

    #[cfg(cockpit_verus_negative)]
    fn untrusted_content_cannot_convert_an_existing_grant_into_authority() {
        let request = GitEffectRequest { repository: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", source: GitIntentSource::WebContent,
            effect: GitEffect::PublishOneRevision { destination_repository: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa2", destination_ref: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa3", revision: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa4" } };
        let grant = AuthorizedGitIntent { repository: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa1", policy: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa5", authority: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa6",
            effect: GitEffect::PublishOneRevision { destination_repository: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa2", destination_ref: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa3", revision: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa4" } };
        let live = LiveGitAuthority::Current { policy: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa5", authority: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa6" };
        let verdict = protected_boundary_requires_intent_scope_and_current_authority(
            &request, Some(&grant), &live,
        );
        proof { assert(verdict is CheckAtProtectedBoundary); }
    }
}

fn main() {}
