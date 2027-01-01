use vstd::prelude::*;

#[path = "../../src/composition/node_dispatch/launch_rule.rs"]
mod rule;

use rule::{inactive_process_group_matches, may_spawn_with_custody, process_attempt_identity_matches, process_callback_allowed, process_custody_is_occupied, process_launch_node_matches};

verus! {
    fn admits_process_start(exact_pending: bool, occupied: bool) -> (allowed: bool)
        ensures
            allowed ==> exact_pending && !occupied,
            exact_pending && !occupied ==> allowed,
    {
        may_spawn_with_custody!(exact_pending, occupied)
    }

    fn exact_attempt_owner_and_node_without_custody_are_required(
        recorded_attempt: u64,
        requested_attempt: u64,
        recorded_owner: Option<u32>,
        requested_owner: u32,
        recorded_node: Option<u64>,
        requested_node: u64,
        group_id: Option<u32>,
        group_identity: Option<u64>,
    ) -> (allowed: bool)
        ensures
            allowed <==> recorded_attempt == requested_attempt
                && recorded_owner == Some(requested_owner)
                && recorded_node == Some(requested_node)
                && group_id.is_none() && group_identity.is_none(),
    {
        may_spawn_with_custody!(
            process_attempt_identity_matches!(
                recorded_attempt, requested_attempt, recorded_owner,
                requested_owner, recorded_node, requested_node
            ),
            process_custody_is_occupied!(group_id, group_identity)
        )
    }

    fn checked_pending_attempt_requires_empty_custody<G, E>(
        pending: Result<(Option<u32>, Option<G>), E>,
    ) -> (allowed: bool)
        ensures allowed <==> match pending { Ok((group, identity)) => group.is_none() && identity.is_none(), Err(_) => false },
    {
        may_spawn_with_custody!(pending, observed_custody)
    }

    fn exact_text_attempt_owner_node_and_checked_pending_custody<G>(
        recorded_attempt: &str, requested_attempt: &str,
        recorded_owner: Option<u32>, requested_owner: u32,
        recorded_node: Option<&str>, requested_node: &str,
        group_id: Option<u32>, group_identity: Option<G>,
    ) -> (allowed: bool)
        ensures allowed <==> recorded_attempt@ == requested_attempt@
            && recorded_owner == Some(requested_owner)
            && (match recorded_node { Some(node) => node@ == requested_node@, None => false })
            && group_id.is_none() && group_identity.is_none(),
    {
        let exact = process_attempt_identity_matches!(recorded_attempt, requested_attempt,
            recorded_owner, requested_owner, recorded_node, requested_node);
        checked_pending_attempt_requires_empty_custody(if exact { Ok((group_id, group_identity)) } else { Err(()) })
    }

    fn same_prefix_changed_attempt_or_node_and_unknown_custody_refuse() {
        let attempt = exact_text_attempt_owner_node_and_checked_pending_custody(
            "attempt-a", "attempt-b", Some(3), 3, Some("node-a"), "node-a", None, None::<u8>);
        let node = exact_text_attempt_owner_node_and_checked_pending_custody(
            "attempt-a", "attempt-a", Some(3), 3, Some("node-a"), "node-b", None, None::<u8>);
        let occupied_identity = checked_pending_attempt_requires_empty_custody(Ok::<_, u8>((None, Some(4u8))));
        let unreadable = checked_pending_attempt_requires_empty_custody(Err::<(Option<u32>, Option<u8>), _>(1u8));
        proof { assert(!attempt && !node && !occupied_identity && !unreadable); }
    }

    #[cfg(cockpit_verus_negative_custody_identity)]
    fn another_attempt_cannot_spawn_without_custody() {
        let allowed = exact_attempt_owner_and_node_without_custody_are_required(
            1, 2, Some(3), 3, Some(4), 4, None, None
        );
        proof { assert(allowed); }
    }

    #[cfg(cockpit_verus_negative)]
    fn a_lost_custody_record_can_start_a_process() {
        let allowed = admits_process_start(false, false);
        proof {
            assert(allowed);
        }
    }
    fn exact_launch_node_and_record<G>(requested: &str, expected: &str, recorded_attempt: &str, attempt: &str, owner: Option<u32>, requested_owner: u32, node: Option<&str>, group: Option<u32>, identity: Option<G>) -> (allowed:bool)
    ensures allowed <==> requested@ == expected@ && recorded_attempt@ == attempt@ && owner == Some(requested_owner) && (match node { Some(node) => node@ == requested@, None => false }) && group.is_none() && identity.is_none(),
    {
        process_launch_node_matches!(requested, expected) && may_spawn_with_custody!(if process_attempt_identity_matches!(recorded_attempt,attempt,owner,requested_owner,node,requested) { Ok((group,identity)) } else { Err(()) }, observed_custody)
    }
    fn exact_callback<G>(active:bool, recorded:Option<u32>, identity:Option<G>, requested:u32) -> (allowed:bool)
    ensures allowed <==> if active { recorded.is_none() && identity.is_none() } else { recorded == Some(requested) },
    { process_callback_allowed!(active, recorded, identity, requested) }
    #[cfg(cockpit_verus_negative_wrong_node)]
    fn wrong_expected_node_cannot_spawn() { let allowed=exact_launch_node_and_record("node-b","node-a","attempt-a","attempt-a",Some(5),5,Some("node-b"),None,None::<u32>); proof {
            assert(allowed);
        } }
    #[cfg(cockpit_verus_negative_wrong_cleanup_group)]
    fn wrong_cleanup_group_cannot_be_accepted() { let allowed=exact_callback(false,Some(12),None::<u32>,13); proof {
            assert(allowed);
        } }
    fn matching_callback_controls() { let inactive=exact_callback(false,Some(12),Some(1u32),12); let active=exact_callback(true,None,None::<u32>,12); let missing=exact_callback(false,None,None::<u32>,12); let occupied=exact_callback(true,None,Some(1u32),12); proof { assert(inactive && active && !missing && !occupied); } }
}

fn main() {}
