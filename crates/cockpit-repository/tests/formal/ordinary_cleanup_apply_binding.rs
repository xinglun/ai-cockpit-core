use vstd::prelude::*;

#[path = "../../src/resource_lifecycle/ordinary_cleanup_binding_rule.rs"]
mod rule;
use rule::{
    ordinary_cleanup_apply_binding_matches, ordinary_cleanup_archive_matches,
    ordinary_cleanup_custody_matches,
};

verus! {
    fn cleanup_bindings_are_current(
        contract_matches: bool,
        manifest_matches: bool,
        requested_apply: Option<u64>,
        current_apply: u64,
    ) -> (bound: bool)
        ensures
            bound <==> (
                contract_matches && manifest_matches && requested_apply == Some(current_apply)
            ),
            requested_apply.is_none() ==> !bound,
    {
        ordinary_cleanup_archive_matches!(contract_matches, manifest_matches)
            && match requested_apply {
                Some(binding) => ordinary_cleanup_apply_binding_matches!(binding, current_apply),
                None => false,
            }
    }

    fn only_unchanged_persisted_custody_allows_cleanup(
        copy_read_back: bool, exact_source: bool, exact_revision: bool,
    ) -> (allowed: bool)
        ensures allowed == (copy_read_back && exact_source && exact_revision),
    {
        ordinary_cleanup_custody_matches!(copy_read_back, exact_source, exact_revision)
    }

    #[cfg(cockpit_verus_negative)]
    fn stale_approval_does_not_bind_current_cleanup() {
        let bound = cleanup_bindings_are_current(true, true, Some(1), 2);
        let missing = only_unchanged_persisted_custody_allows_cleanup(false, true, true);
        let changed_source = only_unchanged_persisted_custody_allows_cleanup(true, false, true);
        let changed_revision = only_unchanged_persisted_custody_allows_cleanup(true, true, false);
        proof {
            assert(bound || missing || changed_source || changed_revision);
        }
    }
}
