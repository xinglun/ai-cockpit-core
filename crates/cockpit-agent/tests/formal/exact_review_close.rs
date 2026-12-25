use vstd::prelude::*;

#[path = "../../src/superseded_review/exact_close_rule.rs"]
mod rule;
#[path = "../../../cockpit-protocol/src/superseded_review_identity_rule.rs"]
mod identity_rule;
use identity_rule::{hosted_review_ascii_fold, hosted_review_same_project};
use rule::{
    exact_review_close_admission, review_approved_head_changed, review_close_permit_after_claim,
    review_head_ascii_hex, review_head_width, review_head_matches, review_rechecked_open_head_matches,
    review_replacement_scope_matches, review_successor_available, review_target_matches,
};

verus! {
    spec fn exact_head_bytes_equal(left: Seq<u8>, right: Seq<u8>) -> bool {
        left == right
    }

    proof fn approved_head_binding_requires_exact_current_bytes(
        approved: Option<Seq<u8>>, before: Seq<u8>, rechecked: Seq<u8>,
    )
        ensures
            review_head_matches!(approved, before, exact_head_bytes_equal) <==> approved == Some(before),
            review_head_matches!(approved, rechecked, exact_head_bytes_equal) <==> approved == Some(rechecked),
            review_head_matches!(approved, before, exact_head_bytes_equal) && review_head_matches!(approved, rechecked, exact_head_bytes_equal)
                ==> before == rechecked && approved.is_some(),
    {
        match approved { Some(_) => {}, None => {} }
    }

    #[cfg(cockpit_verus_negative_close_head_mismatch)]
    proof fn a_different_approved_head_cannot_match_current_bytes() {
        let approved = seq![97u8, 98u8];
        let current = seq![97u8, 99u8];
        assert(review_head_matches!(Some(approved), current, exact_head_bytes_equal));
    }

    enum ReviewProvider {
        Github,
        Gitlab,
    }

    ghost struct ReviewIdentity {
        provider: ReviewProvider,
        origin: Seq<u8>,
        project: Seq<u8>,
        number: u64,
        url: Seq<u8>,
    }

    enum ReviewState {
        Open,
        Closed,
        Merged,
        Unknown,
    }

    ghost enum ReviewCloseBasis {
        ReplacedBy(ReviewIdentity),
        Withdrawn,
    }

    enum ExactCloseCapability {
        ObservationOnly,
        HeadConditional,
    }

    proof fn admission(basis: ReviewCloseBasis, capability: ExactCloseCapability, approved: Option<Seq<u8>>)
        -> (result: (bool, bool))
        ensures
            result.0 <==> basis is ReplacedBy && capability is HeadConditional,
            result.1 <==> basis is ReplacedBy && capability is HeadConditional && approved.is_some(),
    {
        exact_review_close_admission!(basis, capability, approved)
    }

    proof fn fresh_observation_never_substitutes_for_head_binding_or_atomic_capability(
        basis: ReviewCloseBasis, capability: ExactCloseCapability,
        approved: Option<Seq<u8>>, fresh_observation: Seq<u8>,
    ) -> (result: (bool, bool))
        ensures
            result.0 <==> basis is ReplacedBy && capability is HeadConditional,
            result.1 <==> basis is ReplacedBy && capability is HeadConditional
                && approved == Some(fresh_observation) && valid_review_head_bytes(fresh_observation),
            valid_review_head_bytes(fresh_observation) && approved.is_none() ==> !result.1,
            capability is ObservationOnly ==> !result.1,
            basis is Withdrawn ==> !result.1,
    {
        let (enabled, bound) = admission(basis, capability, approved);
        let changed = review_approved_head_changed!(
            approved, fresh_observation, valid_review_head_bytes, exact_head_bytes_equal
        );
        (enabled, bound && !changed)
    }

    spec fn ascii_project_equal(left: Seq<u8>, right: Seq<u8>) -> bool {
        left.len() == right.len()
            && forall |i: int| 0 <= i < left.len() ==> {
                let lhs = #[trigger] left[i];
                let rhs = right[i];
                hosted_review_ascii_fold!(lhs) == hosted_review_ascii_fold!(rhs)
            }
    }

    fn ascii_project_equal_from_bytes(left: &[u8], right: &[u8]) -> (equal: bool)
        ensures equal <==> ascii_project_equal(left@, right@),
    {
        if left.len() != right.len() { return false; }
        let mut index = 0;
        while index < left.len()
            invariant
                left.len() == right.len(),
                0 <= index <= left.len(),
                forall |i: int| 0 <= i < index ==> {
                    let lhs = #[trigger] left@[i];
                    let rhs = right@[i];
                    hosted_review_ascii_fold!(lhs) == hosted_review_ascii_fold!(rhs)
                },
            decreases left.len() - index,
        {
            if hosted_review_ascii_fold!(left[index]) != hosted_review_ascii_fold!(right[index]) {
                return false;
            }
            index += 1;
        }
        true
    }

    spec fn same_review_project_identity(left: ReviewIdentity, right: ReviewIdentity) -> bool {
        left.provider == right.provider && left.origin == right.origin
            && match left.provider {
                ReviewProvider::Github => ascii_project_equal(left.project, right.project),
                ReviewProvider::Gitlab => left.project == right.project,
            }
    }

    spec fn shared_review_project_identity(left: ReviewIdentity, right: ReviewIdentity) -> bool {
        hosted_review_same_project!(
            left.provider, left.origin, left.project,
            right.provider, right.origin, right.project, ascii_project_equal, exact_head_bytes_equal
        )
    }

    spec fn review_identity_number(review: ReviewIdentity) -> u64 {
        review.number
    }

    spec fn exact_review_identity(left: ReviewIdentity, right: ReviewIdentity) -> bool {
        left == right
    }

    spec fn valid_review_head_bytes(head: Seq<u8>) -> bool {
        (head.len() == 40 || head.len() == 64)
            && forall|i: int| 0 <= i < head.len() ==> {
                let byte = #[trigger] head[i];
                review_head_ascii_hex!(byte)
            }
    }

    fn valid_head_bytes_from_data(head: &[u8]) -> (valid: bool)
        ensures valid <==> valid_review_head_bytes(head@),
    {
        if !review_head_width!(head.len()) { return false; }
        let mut index = 0;
        while index < head.len()
            invariant
                review_head_width!(head.len()),
                0 <= index <= head.len(),
                forall |i: int| 0 <= i < index ==> {
                    let byte = #[trigger] head@[i];
                    review_head_ascii_hex!(byte)
                },
            decreases head.len() - index,
        {
            if !review_head_ascii_hex!(head[index]) { return false; }
            index += 1;
        }
        true
    }

    proof fn replacement_scope_requires_distinct_reviews_in_same_project(
        old: ReviewIdentity, successor: ReviewIdentity,
    ) -> (accepted: bool)
        ensures
            accepted <==> same_review_project_identity(old, successor)
                && old.number != successor.number,
            accepted ==> old.provider == successor.provider && old.origin == successor.origin,
            accepted && old.provider is Gitlab ==> old.project == successor.project,
            accepted ==> old.number != successor.number,
    {
        let accepted = review_replacement_scope_matches!(
            old, successor, shared_review_project_identity, review_identity_number
        );
        match (old.provider, successor.provider) {
            (ReviewProvider::Github, ReviewProvider::Github) => {},
            (ReviewProvider::Gitlab, ReviewProvider::Gitlab) => {},
            _ => {},
        }
        accepted
    }

    #[cfg(cockpit_verus_negative_replacement_scope)]
    proof fn different_project_or_same_review_cannot_pass_replacement_scope() {
        let old = ReviewIdentity {
            provider: ReviewProvider::Gitlab, origin: seq![1u8], project: seq![2u8],
            number: 1, url: seq![3u8],
        };
        let elsewhere = ReviewIdentity {
            provider: ReviewProvider::Gitlab, origin: seq![4u8], project: seq![2u8],
            number: 2, url: seq![5u8],
        };
        let foreign = replacement_scope_requires_distinct_reviews_in_same_project(old, elsewhere);
        let same_review = replacement_scope_requires_distinct_reviews_in_same_project(old, old);
        assert(foreign || same_review);
    }

    proof fn approved_head_check_requires_valid_exact_bytes(
        approved: Option<Seq<u8>>, before: Seq<u8>,
    ) -> (changed: bool)
        ensures
            changed <==> match approved {
                Some(head) => !valid_review_head_bytes(head) || head != before,
                None => false,
            },
            approved.is_some() && !changed ==> valid_review_head_bytes(approved.unwrap())
                && approved == Some(before),
    {
        review_approved_head_changed!(
            approved, before, valid_review_head_bytes, exact_head_bytes_equal
        )
    }

    #[cfg(cockpit_verus_negative_approved_head_format)]
    proof fn malformed_approved_head_cannot_pass_precheck() {
        let head = seq![b'a'];
        let changed = approved_head_check_requires_valid_exact_bytes(Some(head), head);
        assert(!changed);
    }

    proof fn successor_and_rechecked_open_require_exact_observations(
        expected_successor: ReviewIdentity,
        successor: Option<(ReviewIdentity, ReviewState)>,
        expected_old: ReviewIdentity,
        rechecked: Option<(ReviewIdentity, ReviewState, Seq<u8>)>,
        approved: Seq<u8>,
    ) -> (out: (bool, bool))
        ensures
            out.0 <==> match successor {
                Some((target, state)) => exact_review_identity(target, expected_successor)
                    && (state is Open || state is Merged),
                None => false,
            },
            out.1 <==> match rechecked {
                Some((target, state, head)) => exact_review_identity(target, expected_old) && state is Open
                    && head == approved,
                None => false,
            },
    {
        let available = match successor {
            Some((target, state)) =>
                review_target_matches!(target, expected_successor, exact_head_bytes_equal)
                    && review_successor_available!(Some(state)),
            None => false,
        };
        let open = match rechecked {
            Some((target, state, head)) =>
                review_target_matches!(target, expected_old, exact_head_bytes_equal)
                    && review_rechecked_open_head_matches!(approved, head, state, exact_head_bytes_equal),
            None => false,
        };
        (available, open)
    }

    #[cfg(cockpit_verus_negative_rechecked_open)]
    proof fn closed_rechecked_review_cannot_authorize_request() {
        let old = ReviewIdentity {
            provider: ReviewProvider::Github, origin: seq![1u8], project: seq![2u8],
            number: 1, url: seq![3u8],
        };
        let successor = ReviewIdentity {
            provider: ReviewProvider::Github, origin: seq![1u8], project: seq![2u8],
            number: 2, url: seq![4u8],
        };
        let head = seq![b'a'];
        let (_, rechecked) = successor_and_rechecked_open_require_exact_observations(
            successor, Some((successor, ReviewState::Merged)),
            old, Some((old, ReviewState::Closed, head)), head,
        );
        assert(rechecked);
    }

    enum CloseClaim {
        Acquired,
        ExistingOrUncertain,
        AuthorizationDenied,
        AuthorizationUnavailable,
        JournalUnavailable,
    }

    enum CloseOnlyResult {
        RefreshWithoutReissuing,
        AuthorizationDenied,
        AuthorizationUnavailable,
        JournalUnavailable,
    }

    ghost struct ReviewClosePermit {
        target: ReviewIdentity,
        expected_head: Seq<u8>,
    }

    proof fn only_acquired_claim_can_issue_exact_permit(
        claim: CloseClaim, target: ReviewIdentity, approved_head: Seq<u8>,
    ) -> (result: Result<ReviewClosePermit, CloseOnlyResult>)
        ensures
            result.is_ok() <==> claim is Acquired,
            claim is Acquired ==> result == Ok(ReviewClosePermit { target, expected_head: approved_head }),
            claim is ExistingOrUncertain ==> result == Err(CloseOnlyResult::RefreshWithoutReissuing),
            claim is AuthorizationDenied ==> result == Err(CloseOnlyResult::AuthorizationDenied),
            claim is AuthorizationUnavailable ==> result == Err(CloseOnlyResult::AuthorizationUnavailable),
            claim is JournalUnavailable ==> result == Err(CloseOnlyResult::JournalUnavailable),
    {
        review_close_permit_after_claim!(claim, target, approved_head)
    }

    proof fn acquired_close_permit_requires_all_current_exact_bindings(
        old: ReviewIdentity, basis: ReviewCloseBasis,
        before: Option<(ReviewIdentity, ReviewState, Seq<u8>)>,
        observed_successor: Option<(ReviewIdentity, ReviewState)>,
        rechecked: Option<(ReviewIdentity, ReviewState, Seq<u8>)>,
        approved: Option<Seq<u8>>, capability: ExactCloseCapability, claim: CloseClaim,
    ) -> (result: Option<ReviewClosePermit>)
        ensures
            result.is_some() ==> claim is Acquired && capability is HeadConditional
                && approved.is_some() && valid_review_head_bytes(approved.unwrap())
                && result.unwrap().target == old && result.unwrap().expected_head == approved.unwrap()
                && (match before {
                    Some((target, state, head)) => target == old && state is Open && approved == Some(head),
                    None => false,
                })
                && (match basis {
                    ReviewCloseBasis::ReplacedBy(successor) => same_review_project_identity(old, successor)
                        && old.number != successor.number
                        && (match observed_successor {
                            Some((target, state)) => target == successor && (state is Open || state is Merged),
                            None => false,
                        }),
                    ReviewCloseBasis::Withdrawn => false,
                })
                && (match rechecked {
                    Some((target, state, head)) => target == old && state is Open && approved == Some(head),
                    None => false,
                }),
    {
        let successor = match basis {
            ReviewCloseBasis::ReplacedBy(successor) => successor,
            ReviewCloseBasis::Withdrawn => return None,
        };
        if !replacement_scope_requires_distinct_reviews_in_same_project(old, successor) {
            return None;
        }
        let (before_target, before_state, before_head) = match before {
            Some(observation) => observation,
            None => return None,
        };
        if !review_target_matches!(before_target, old, exact_head_bytes_equal)
            || !matches!(before_state, ReviewState::Open)
        {
            return None;
        }
        let (_, bound) = fresh_observation_never_substitutes_for_head_binding_or_atomic_capability(
            basis, capability, approved, before_head
        );
        if !bound { return None; }
        let head = match approved {
            Some(head) => head,
            None => return None,
        };
        let (available, open) = successor_and_rechecked_open_require_exact_observations(
            successor, observed_successor, old, rechecked, head
        );
        if !available || !open { return None; }
        match only_acquired_claim_can_issue_exact_permit(claim, old, head) {
            Ok(permit) => Some(permit),
            Err(_) => None,
        }
    }

    #[cfg(cockpit_verus_negative_close_claim_permit)]
    proof fn claim_uncertainty_cannot_issue_close_permit() {
        let old = ReviewIdentity { provider: ReviewProvider::Github, origin: seq![1u8],
            project: seq![2u8], number: 1, url: seq![3u8] };
        let permit = only_acquired_claim_can_issue_exact_permit(CloseClaim::ExistingOrUncertain, old, seq![b'a']);
        assert(permit.is_ok());
    }

    #[cfg(cockpit_verus_negative)]
    proof fn an_observation_only_adapter_cannot_acquire_a_close_claim() {
        let successor = ReviewIdentity { provider: ReviewProvider::Github, origin: seq![1u8],
            project: seq![2u8], number: 2, url: seq![4u8] };
        let fresh = Seq::new(40, |i: int| b'a');
        let unsupported = fresh_observation_never_substitutes_for_head_binding_or_atomic_capability(
            ReviewCloseBasis::ReplacedBy(successor), ExactCloseCapability::ObservationOnly, Some(fresh), fresh
        );
        assert(unsupported.1);
    }

    #[cfg(cockpit_verus_negative_close_head)]
    proof fn a_missing_approved_head_cannot_acquire_a_close_claim() {
        let successor = ReviewIdentity { provider: ReviewProvider::Github, origin: seq![1u8],
            project: seq![2u8], number: 2, url: seq![4u8] };
        let fresh = Seq::new(40, |i: int| b'a');
        let unbound = fresh_observation_never_substitutes_for_head_binding_or_atomic_capability(
            ReviewCloseBasis::ReplacedBy(successor), ExactCloseCapability::HeadConditional, None, fresh
        );
        assert(unbound.1);
    }

}

fn main() {}
