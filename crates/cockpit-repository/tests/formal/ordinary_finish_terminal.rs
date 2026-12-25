use vstd::prelude::*;

#[path = "../../src/lifecycle_lock_guard/ordinary_finish_rule.rs"]
mod rule;

use rule::{finish_prefix_step, old_finish_write_route, unbound_finish_record_present};

verus! {
    enum OldFinishWrite {
        Hold,
        RetireCommittedIntent,
        ReadCommitted,
        CommitPendingSummary,
    }

    fn select_old_finish_write(
        terminal: bool,
        prefix_complete: bool,
        explicit_native_finish: bool,
        currently_admitted: bool,
    ) -> (route: OldFinishWrite)
        ensures
            terminal ==> route is Hold,
            (route is RetireCommittedIntent) <==>
                !terminal && prefix_complete && !explicit_native_finish,
            (route is ReadCommitted) <==>
                !terminal && prefix_complete && explicit_native_finish,
            (route is CommitPendingSummary) <==>
                !terminal && !prefix_complete && explicit_native_finish && currently_admitted,
            !prefix_complete && !currently_admitted ==> route is Hold,
            !prefix_complete && !explicit_native_finish ==> route is Hold,
    {
        old_finish_write_route!(terminal, prefix_complete, explicit_native_finish, currently_admitted)
    }

    fn unbound_observation_must_hold(
        plan_exists: bool,
        terminal_exists: bool,
    ) -> (unconfirmed: bool)
        ensures
            unconfirmed <==> plan_exists || terminal_exists,
            plan_exists ==> unconfirmed,
            terminal_exists ==> unconfirmed,
    {
        unbound_finish_record_present!(plan_exists, terminal_exists)
    }

    type FinishMember = (Option<u128>, u128, Option<u128>, Option<u128>);

    spec fn member_after(member: FinishMember) -> bool {
        member.0 == Some(member.1)
    }

    spec fn member_before(member: FinishMember) -> bool {
        member.2 == member.3
    }

    fn exact_finish_prefix_member(gap: bool, member: FinishMember)
        -> (step: Option<(bool, bool)>)
        requires member.0.is_some() == member.2.is_some(),
        ensures
            step == if member_before(member) || (!gap && member_after(member)) {
                Some((gap || !member_after(member), member_after(member)))
            } else { None },
    {
        finish_prefix_step!(gap, member.0, member.1, member.2, member.3)
    }

    fn exact_five_member_finish_prefix(
        m0: FinishMember, m1: FinishMember, m2: FinishMember, m3: FinishMember, m4: FinishMember,
    ) -> (result: Option<(bool, bool, bool, bool, bool)>)
        requires
            m0.0.is_some() == m0.2.is_some(),
            m1.0.is_some() == m1.2.is_some(),
            m2.0.is_some() == m2.2.is_some(),
            m3.0.is_some() == m3.2.is_some(),
            m4.0.is_some() == m4.2.is_some(),
        ensures
            result == if
                (member_before(m0) || member_after(m0))
                && (member_before(m1) || (member_after(m1) && member_after(m0)))
                && (member_before(m2) || (member_after(m2) && member_after(m0) && member_after(m1)))
                && (member_before(m3) || (member_after(m3) && member_after(m0) && member_after(m1)
                    && member_after(m2)))
                && (member_before(m4) || (member_after(m4) && member_after(m0) && member_after(m1)
                    && member_after(m2) && member_after(m3)))
            {
                Some((member_after(m0), member_after(m1), member_after(m2), member_after(m3), member_after(m4)))
            } else { None },
            result == Some((true, true, true, true, true)) <==>
                (member_after(m0) && member_after(m1) && member_after(m2) && member_after(m3) && member_after(m4)),
    {
        match exact_finish_prefix_member(false, m0) {
            Some((g0, a0)) => match exact_finish_prefix_member(g0, m1) {
                Some((g1, a1)) => match exact_finish_prefix_member(g1, m2) {
                    Some((g2, a2)) => match exact_finish_prefix_member(g2, m3) {
                        Some((g3, a3)) => match exact_finish_prefix_member(g3, m4) {
                            Some((_, a4)) => Some((a0, a1, a2, a3, a4)),
                            None => None,
                        },
                        None => None,
                    },
                    None => None,
                },
                None => None,
            },
            None => None,
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn terminal_finish_can_write_its_old_summary() {
        let route = select_old_finish_write(true, false, true, true);
        proof {
            assert(route is CommitPendingSummary);
        }
    }
}

fn main() {}
