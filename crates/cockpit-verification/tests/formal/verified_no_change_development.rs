use vstd::prelude::*;

#[path = "../../src/incremental_impact/verified_no_change_rule.rs"]
mod rule;

use rule::{exact_clean_snapshot, skip_verified_no_change};

verus! {
    fn development_skip_is_bound(
        exact_clean_snapshot: bool,
        development_stage: bool,
        final_candidate: bool,
        has_contract: bool,
        escalated: bool,
    ) -> (skip: bool)
        ensures
            skip <==> (exact_clean_snapshot && development_stage
                && !final_candidate && !has_contract && !escalated),
            !exact_clean_snapshot || final_candidate || !development_stage ==> !skip,
    {
        skip_verified_no_change!(exact_clean_snapshot, development_stage, final_candidate, has_contract, escalated)
    }

    fn skip_requires_exact_equal_revisions_and_empty_change_set(
        clean_checkout: bool,
        base_revision: u64,
        head_revision: u64,
        changed_paths: usize,
        development_stage: bool,
        final_candidate: bool,
        has_contract: bool,
        escalated: bool,
    ) -> (skip: bool)
        ensures
            skip <==> clean_checkout && base_revision == head_revision && changed_paths == 0
                && development_stage && !final_candidate && !has_contract && !escalated,
            base_revision != head_revision || changed_paths > 0 ==> !skip,
    {
        skip_verified_no_change!(
            exact_clean_snapshot!(clean_checkout, base_revision, head_revision, changed_paths),
            development_stage, final_candidate, has_contract, escalated
        )
    }

    spec fn exact_revision_bytes(base: Seq<u8>, head: Seq<u8>) -> bool { base == head }

    spec fn complete_path_list_is_empty<T>(paths: Seq<T>) -> bool { paths.len() == 0 }

    proof fn skip_requires_exact_revision_bytes_and_complete_changed_path_list<T>(
        clean_checkout: bool,
        base_revision: Seq<u8>,
        head_revision: Seq<u8>,
        changed_paths: Seq<T>,
        development_stage: bool,
        final_candidate: bool,
        has_contract: bool,
        escalated: bool,
    ) -> (skip: bool)
        ensures
            skip <==> clean_checkout && base_revision == head_revision && changed_paths.len() == 0
                && development_stage && !final_candidate && !has_contract && !escalated,
            base_revision != head_revision || changed_paths.len() != 0 ==> !skip,
            final_candidate || !development_stage ==> !skip,
    {
        skip_verified_no_change!(
            exact_clean_snapshot!(
                clean_checkout, base_revision, head_revision, changed_paths;
                exact_revision_bytes, complete_path_list_is_empty
            ),
            development_stage, final_candidate, has_contract, escalated
        )
    }

    #[cfg(cockpit_verus_negative_snapshot_revision_bytes)]
    proof fn different_revision_suffix_cannot_skip_with_empty_paths() {
        let skip = skip_requires_exact_revision_bytes_and_complete_changed_path_list(
            true, seq![0u8, 255u8, 1u8], seq![0u8, 255u8, 2u8],
            Seq::<Seq<u8>>::empty(), true, false, false, false,
        );
        assert(skip);
    }

    #[cfg(cockpit_verus_negative_snapshot_nonempty_paths)]
    proof fn equal_revision_bytes_cannot_skip_nonempty_paths() {
        let revision = seq![0u8, 255u8, 1u8];
        let skip = skip_requires_exact_revision_bytes_and_complete_changed_path_list(
            true, revision, revision, seq![seq![7u8]],
            true, false, false, false,
        );
        assert(skip);
    }

    #[cfg(cockpit_verus_negative_snapshot_identity)]
    fn empty_paths_cannot_skip_different_revisions() {
        let skip = skip_requires_exact_equal_revisions_and_empty_change_set(
            true, 1, 2, 0, true, false, false, false
        );
        proof { assert(skip); }
    }

    #[cfg(cockpit_verus_negative)]
    fn final_candidate_cannot_reuse_development_skip() {
        let skip = development_skip_is_bound(true, true, true, false, false);
        proof { assert(skip); }
    }
}
