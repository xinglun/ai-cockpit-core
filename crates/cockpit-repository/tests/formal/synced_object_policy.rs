use vstd::prelude::*;

#[path = "../../src/governance/runtime/managed_project_effect/configured_policy_session/selection_rule.rs"]
mod rule;
use rule::select_synced_object_policy;

verus! {
    enum LocalObjectRuleConsistency {
        MatchesSynced,
        DivergedFromSync,
        Unavailable,
    }

    fn synchronized_rule_never_falls_back_to_local(
        synchronized: Option<Option<u64>>,
        endpoint_matches: bool,
        local: Option<Option<u64>>,
    ) -> (selection: Option<(Option<u64>, LocalObjectRuleConsistency)>)
        ensures
            selection.is_some() <==> synchronized.is_some() && endpoint_matches,
            match selection {
                Some((effective, status)) =>
                    synchronized == Some(effective) &&
                    (matches!(status, LocalObjectRuleConsistency::MatchesSynced) <==>
                        local == Some(effective)) &&
                    (matches!(status, LocalObjectRuleConsistency::Unavailable) <==>
                        local.is_none()),
                None => true,
            },
    {
        select_synced_object_policy!(
            synchronized,
            approved,
            endpoint_matches,
            local,
            observed,
            observed == approved
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn local_rule_or_wrong_endpoint_cannot_mint_a_sync() {
        let local_only = synchronized_rule_never_falls_back_to_local(None, true, Some(Some(7)));
        let wrong_endpoint =
            synchronized_rule_never_falls_back_to_local(Some(None), false, Some(None));
        proof { assert(local_only.is_some() || wrong_endpoint.is_some()); }
    }
}

fn main() {}
