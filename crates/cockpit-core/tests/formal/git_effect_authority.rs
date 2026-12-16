use vstd::prelude::*;

#[path = "../../src/governance/git_effect_authority/rule.rs"]
mod rule;
use rule::{configured_publication_matches, select_git_effect_verdict};

verus! {
    enum GitEffectVerdict {
        UntrustedIntent,
        MissingAuthorization,
        ScopeMismatch,
        AuthorityUnverified,
        AuthorityChanged,
        CheckAtProtectedBoundary,
    }

    fn protected_boundary_requires_intent_scope_and_current_authority(
        trusted_intent: bool, has_grant: bool, scope_matches: bool, authority_matches: Option<bool>,
    ) -> (verdict: GitEffectVerdict)
        ensures verdict is CheckAtProtectedBoundary <==> trusted_intent && has_grant
            && scope_matches && authority_matches == Some(true),
    {
        select_git_effect_verdict!(trusted_intent, has_grant, scope_matches, authority_matches)
    }

    fn configured_floor_requires_exact_source_destination_ref_and_current_authority(
        source: bool, destination: bool, reference: bool, authority: bool,
    ) -> (matched: bool)
        ensures matched <==> source && destination && reference && authority,
    {
        configured_publication_matches!(source, destination, reference, authority)
    }

    #[cfg(cockpit_verus_wrong_publication_destination)]
    fn wrong_destination_cannot_acquire_a_product_floor() {
        let matched = configured_floor_requires_exact_source_destination_ref_and_current_authority(
            true, false, true, true,
        );
        proof { assert(matched); }
    }

    #[cfg(cockpit_verus_stale_publication_authority)]
    fn stale_authority_cannot_acquire_a_product_floor() {
        let matched = configured_floor_requires_exact_source_destination_ref_and_current_authority(
            true, true, true, false,
        );
        proof { assert(matched); }
    }

    #[cfg(cockpit_verus_negative)]
    fn untrusted_content_cannot_convert_an_existing_grant_into_authority() {
        let verdict = protected_boundary_requires_intent_scope_and_current_authority(
            false, true, true, Some(true),
        );
        proof { assert(verdict is CheckAtProtectedBoundary); }
    }
}

fn main() {}
