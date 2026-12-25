use cockpit_protocol::superseded_review::{
    HostedReview, ReviewAccess, ReviewProvider, ReviewState, SupersededReviewAction,
    SupersessionEvidence,
};
use serde::Serialize;

#[path = "superseded_review/exact_close_rule.rs"]
mod exact_close_rule;
use exact_close_rule::{
    exact_review_close_admission, review_approved_head_changed, review_close_permit_after_claim,
    review_head_ascii_hex, review_head_matches, review_head_width,
    review_rechecked_open_head_matches, review_replacement_scope_matches,
    review_successor_available, review_target_matches,
};

pub struct ReviewObservation {
    pub target: HostedReview,
    pub state: ReviewState,
    pub head: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseClaim {
    Acquired,
    ExistingOrUncertain,
    AuthorizationDenied,
    AuthorizationUnavailable,
    JournalUnavailable,
}

pub trait CloseOnlyHost {
    fn observe(&self, target: &HostedReview) -> Option<ReviewObservation>;
    fn supports_exact_head_close(&self, _target: &HostedReview) -> bool {
        false
    }

    fn request_close(&self, permit: ReviewClosePermit<'_>) -> CloseDispatch;
}

pub struct ReviewClosePermit<'a> {
    target: &'a HostedReview,
    expected_head: &'a str,
}

impl<'a> ReviewClosePermit<'a> {
    pub fn into_parts(self) -> (&'a HostedReview, &'a str) {
        (self.target, self.expected_head)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseDispatch {
    Acknowledged,
    Indeterminate,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseOnlyResult {
    ClosedNow,
    ClosedObservedWithoutAcknowledgement,
    AcknowledgedNeedsObservation,
    ExactHeadUnsupported,
    ApprovedHeadUnavailable,
    AlreadyClosed,
    AlreadyMerged,
    CheckProviderState,
    ReplacementUnavailable,
    ReviewedHeadChanged,
    ScopeMismatch,
    CloseUnconfirmed,
    RefreshWithoutReissuing,
    AuthorizationDenied,
    AuthorizationUnavailable,
    JournalUnavailable,
}

pub fn close_exact_superseded_review(
    host: &dyn CloseOnlyHost,
    old: &HostedReview,
    successor: &HostedReview,
    approved_head: &str,
    claim: impl FnOnce() -> CloseClaim,
) -> CloseOnlyResult {
    close_exact_review(
        host,
        old,
        ReviewCloseBasis::ReplacedBy(successor),
        Some(approved_head),
        claim,
    )
}

#[derive(Clone, Copy)]
pub enum ReviewCloseBasis<'a> {
    ReplacedBy(&'a HostedReview),
    Withdrawn,
}

#[derive(Clone, Copy)]
enum ExactCloseCapability {
    ObservationOnly,
    HeadConditional,
}

struct ReviewIdentity<'a> {
    provider: ReviewProvider,
    origin: &'a [u8],
    project: &'a [u8],
    number: u64,
    url: &'a [u8],
}

fn review_identity(review: &HostedReview) -> ReviewIdentity<'_> {
    ReviewIdentity {
        provider: review.provider(),
        origin: review.origin().as_bytes(),
        project: review.project().as_bytes(),
        number: review.number(),
        url: review.url().as_bytes(),
    }
}

fn exact_identity_bytes_equal(left: &[u8], right: &[u8]) -> bool {
    left == right
}

fn exact_head_bytes_equal(left: &str, right: &str) -> bool {
    exact_identity_bytes_equal(left.as_bytes(), right.as_bytes())
}

fn valid_approved_review_head(head: &str) -> bool {
    review_head_width!(head.len()) && head.bytes().all(|byte| review_head_ascii_hex!(byte))
}

fn close_exact_review(
    host: &dyn CloseOnlyHost,
    old: &HostedReview,
    basis: ReviewCloseBasis<'_>,
    approved_head: Option<&str>,
    claim: impl FnOnce() -> CloseClaim,
) -> CloseOnlyResult {
    use CloseOnlyResult::*;
    if let ReviewCloseBasis::ReplacedBy(successor) = basis
        && !review_replacement_scope_matches!(
            old,
            successor,
            HostedReview::same_project,
            HostedReview::number
        )
    {
        return ScopeMismatch;
    }
    let exact = |target: &HostedReview| {
        host.observe(target).filter(|observation| {
            review_target_matches!(
                review_identity(&observation.target),
                review_identity(target),
                exact_identity_bytes_equal
            )
        })
    };
    let Some(before) = exact(old) else {
        return CheckProviderState;
    };
    match SupersededReviewAction::from_observations(
        SupersessionEvidence::Verified,
        ReviewAccess::ReadOnly,
        before.state,
    ) {
        SupersededReviewAction::RetainClosed => return AlreadyClosed,
        SupersededReviewAction::RetainMerged => return AlreadyMerged,
        SupersededReviewAction::Observe => return CheckProviderState,
        SupersededReviewAction::RequestAuthorization => {}
        _ => return ScopeMismatch,
    }
    if review_approved_head_changed!(
        approved_head,
        before.head.as_str(),
        valid_approved_review_head,
        exact_head_bytes_equal
    ) {
        return ReviewedHeadChanged;
    }
    if let ReviewCloseBasis::ReplacedBy(successor) = basis
        && !review_successor_available!(exact(successor).map(|result| result.state))
    {
        return ReplacementUnavailable;
    }
    let capability = if host.supports_exact_head_close(old) {
        ExactCloseCapability::HeadConditional
    } else {
        ExactCloseCapability::ObservationOnly
    };
    let (supports_exact_close, head_is_bound) =
        exact_review_close_admission!(basis, capability, approved_head);
    if !supports_exact_close {
        return ExactHeadUnsupported;
    }
    let Some(approved_head) = approved_head.filter(|_| head_is_bound) else {
        return ApprovedHeadUnavailable;
    };
    let Some(rechecked) = exact(old) else {
        return CheckProviderState;
    };
    if !review_rechecked_open_head_matches!(
        approved_head,
        rechecked.head.as_str(),
        rechecked.state,
        exact_head_bytes_equal
    ) {
        return ReviewedHeadChanged;
    }
    let permit = match review_close_permit_after_claim!(claim(), old, approved_head) {
        Ok(permit) => permit,
        Err(reason) => return reason,
    };
    let dispatch = host.request_close(permit);
    let closed = exact(old).is_some_and(|result| {
        result.state == ReviewState::Closed
            && review_head_matches!(
                Some(approved_head),
                result.head.as_str(),
                exact_head_bytes_equal
            )
    });
    match (dispatch, closed) {
        (CloseDispatch::Acknowledged, true) => ClosedNow,
        (CloseDispatch::Indeterminate, true) => ClosedObservedWithoutAcknowledgement,
        (CloseDispatch::Acknowledged, false) => AcknowledgedNeedsObservation,
        (CloseDispatch::Indeterminate, false) => CloseUnconfirmed,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationRecord {
    NotRecorded,
    Recorded,
    JournalUnavailable,
}

pub fn execute_closeout<Grant, E>(
    host: &dyn CloseOnlyHost,
    old: &HostedReview,
    successor: &HostedReview,
    approved_head: Option<&str>,
    authorize: impl Fn() -> Result<Option<Grant>, E>,
    claim: impl FnOnce(&Grant, &str) -> Result<CloseClaim, E>,
    record: impl FnOnce(&ReviewObservation) -> Result<bool, E>,
) -> (CloseOnlyResult, ObservationRecord) {
    execute_review_closeout(
        host,
        old,
        ReviewCloseBasis::ReplacedBy(successor),
        approved_head,
        authorize,
        claim,
        record,
    )
}

pub fn execute_review_closeout<Grant, E>(
    host: &dyn CloseOnlyHost,
    old: &HostedReview,
    basis: ReviewCloseBasis<'_>,
    approved_head: Option<&str>,
    authorize: impl Fn() -> Result<Option<Grant>, E>,
    claim: impl FnOnce(&Grant, &str) -> Result<CloseClaim, E>,
    record: impl FnOnce(&ReviewObservation) -> Result<bool, E>,
) -> (CloseOnlyResult, ObservationRecord) {
    use CloseOnlyResult::*;
    match authorize() {
        Ok(Some(_)) => {}
        Ok(None) => return (AuthorizationDenied, ObservationRecord::NotRecorded),
        Err(_) => return (AuthorizationUnavailable, ObservationRecord::NotRecorded),
    }
    let Some(initial) = host.observe(old).filter(|observation| {
        review_target_matches!(
            review_identity(&observation.target),
            review_identity(old),
            exact_identity_bytes_equal
        )
    }) else {
        return (CheckProviderState, ObservationRecord::NotRecorded);
    };
    let result = close_exact_review(host, old, basis, approved_head, || {
        let grant = match authorize() {
            Ok(Some(grant)) => grant,
            Ok(None) => return CloseClaim::AuthorizationDenied,
            Err(_) => return CloseClaim::AuthorizationUnavailable,
        };
        approved_head.map_or(CloseClaim::AuthorizationDenied, |head| {
            claim(&grant, head).unwrap_or(CloseClaim::JournalUnavailable)
        })
    });
    let terminal = match result {
        ClosedNow | ClosedObservedWithoutAcknowledgement => {
            approved_head.map(|head| (ReviewState::Closed, head))
        }
        AlreadyClosed => Some((ReviewState::Closed, initial.head.as_str())),
        AlreadyMerged => Some((ReviewState::Merged, initial.head.as_str())),
        _ => None,
    };
    let observation = terminal.and_then(|(state, head)| {
        host.observe(old).filter(|value| {
            review_target_matches!(
                review_identity(&value.target),
                review_identity(old),
                exact_identity_bytes_equal
            ) && value.state == state
                && review_head_matches!(Some(head), value.head.as_str(), exact_head_bytes_equal)
        })
    });
    let recorded = match observation.as_ref().map(record) {
        Some(Ok(true)) => ObservationRecord::Recorded,
        Some(Err(_)) => ObservationRecord::JournalUnavailable,
        _ => ObservationRecord::NotRecorded,
    };
    (result, recorded)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, collections::VecDeque};

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

    struct Fixture {
        states: RefCell<VecDeque<(u64, ReviewState, &'static str)>>,
        requests: RefCell<Vec<u64>>,
        dispatch: CloseDispatch,
    }

    impl CloseOnlyHost for Fixture {
        fn supports_exact_head_close(&self, _: &HostedReview) -> bool {
            true
        }

        fn observe(&self, target: &HostedReview) -> Option<ReviewObservation> {
            let (number, state, head) = self.states.borrow_mut().pop_front()?;
            assert_eq!(target.number(), number);
            Some(ReviewObservation {
                target: target.clone(),
                state,
                head: head.into(),
            })
        }

        fn request_close(&self, permit: ReviewClosePermit<'_>) -> CloseDispatch {
            let (target, expected_head) = permit.into_parts();
            assert_eq!(expected_head, HEAD);
            self.requests.borrow_mut().push(target.number());
            self.dispatch
        }
    }

    fn targets(provider: &str, base: &str, marker: &str) -> (HostedReview, HostedReview) {
        let build = |id| HostedReview::parse(provider, &format!("{base}/{marker}/{id}")).unwrap();
        (build(1), build(2))
    }

    #[test]
    fn explicitly_withdrawn_review_requires_authority_but_not_a_fake_successor() {
        use ReviewState::*;
        let (old, _) = targets("github", "https://github.com/example/core", "pull");
        let fixture = Fixture {
            states: RefCell::new(
                [
                    (1, Open, HEAD),
                    (1, Open, HEAD),
                    (1, Open, HEAD),
                    (1, Closed, HEAD),
                    (1, Closed, HEAD),
                ]
                .into(),
            ),
            requests: RefCell::new(vec![]),
            dispatch: CloseDispatch::Acknowledged,
        };
        let denied = execute_review_closeout(
            &fixture,
            &old,
            ReviewCloseBasis::Withdrawn,
            Some(HEAD),
            || Ok::<Option<()>, ()>(None),
            |(), _| panic!("no authorization"),
            |_| panic!("no effect"),
        );
        assert_eq!(
            denied,
            (
                CloseOnlyResult::AuthorizationDenied,
                ObservationRecord::NotRecorded
            )
        );
        assert!(fixture.requests.borrow().is_empty());
        let approved = execute_review_closeout(
            &fixture,
            &old,
            ReviewCloseBasis::Withdrawn,
            Some(HEAD),
            || Ok::<Option<()>, ()>(Some(())),
            |(), _| panic!("the provider cannot enforce an exact-head close"),
            |_| panic!("no effect"),
        );
        assert_eq!(
            approved,
            (
                CloseOnlyResult::ExactHeadUnsupported,
                ObservationRecord::NotRecorded
            )
        );
        assert!(fixture.requests.borrow().is_empty());
    }

    #[test]
    fn use_case_distinguishes_revocation_claim_failure_and_existing_attempt() {
        let (old, successor) = targets("github", "https://github.com/example/core", "pull");
        let issued = std::cell::Cell::new(0);
        for (claim, expected) in [
            (
                CloseClaim::ExistingOrUncertain,
                CloseOnlyResult::RefreshWithoutReissuing,
            ),
            (
                CloseClaim::AuthorizationDenied,
                CloseOnlyResult::AuthorizationDenied,
            ),
            (
                CloseClaim::AuthorizationUnavailable,
                CloseOnlyResult::AuthorizationUnavailable,
            ),
            (
                CloseClaim::JournalUnavailable,
                CloseOnlyResult::JournalUnavailable,
            ),
        ] {
            let result = review_close_permit_after_claim!(
                claim,
                {
                    issued.set(issued.get() + 1);
                    &old
                },
                HEAD
            );
            assert_eq!(result.err(), Some(expected));
        }
        assert_eq!(issued.get(), 0);
        let permit = review_close_permit_after_claim!(
            CloseClaim::Acquired,
            {
                issued.set(issued.get() + 1);
                &old
            },
            HEAD
        )
        .ok()
        .expect("acquired close claim");
        assert_eq!(permit.into_parts(), (&old, HEAD));
        assert_eq!(issued.get(), 1);
        for (revoked, persistence, expected) in [
            (
                true,
                Ok(CloseClaim::Acquired),
                CloseOnlyResult::AuthorizationDenied,
            ),
            (false, Err(()), CloseOnlyResult::JournalUnavailable),
            (
                false,
                Ok(CloseClaim::ExistingOrUncertain),
                CloseOnlyResult::RefreshWithoutReissuing,
            ),
        ] {
            let checks = std::cell::Cell::new(0);
            let fixture = Fixture {
                states: RefCell::new(
                    [
                        (1, ReviewState::Open, HEAD),
                        (1, ReviewState::Open, HEAD),
                        (2, ReviewState::Merged, HEAD),
                        (1, ReviewState::Open, HEAD),
                    ]
                    .into(),
                ),
                requests: RefCell::new(vec![]),
                dispatch: CloseDispatch::Acknowledged,
            };
            let result = execute_closeout(
                &fixture,
                &old,
                &successor,
                Some(HEAD),
                || {
                    let count = checks.replace(checks.get() + 1);
                    Ok((count == 0 || !revoked).then_some(()))
                },
                |(), _| persistence,
                |_| panic!("no terminal observation to record"),
            );
            assert_eq!(result, (expected, ObservationRecord::NotRecorded));
            assert_eq!(checks.get(), 2);
            assert!(fixture.requests.borrow().is_empty());
        }
    }

    #[test]
    fn use_case_preserves_confirmed_remote_state_when_recording_fails() {
        let (old, successor) = targets("github", "https://github.com/example/core", "pull");
        let fixture = Fixture {
            states: RefCell::new(
                [
                    (1, ReviewState::Open, HEAD),
                    (1, ReviewState::Open, HEAD),
                    (2, ReviewState::Merged, HEAD),
                    (1, ReviewState::Open, HEAD),
                    (1, ReviewState::Closed, HEAD),
                    (1, ReviewState::Closed, HEAD),
                ]
                .into(),
            ),
            requests: RefCell::new(vec![]),
            dispatch: CloseDispatch::Acknowledged,
        };
        let result = execute_closeout(
            &fixture,
            &old,
            &successor,
            Some(HEAD),
            || Ok(Some(())),
            |(), _| Ok(CloseClaim::Acquired),
            |_| Err(()),
        );
        assert_eq!(
            result,
            (
                CloseOnlyResult::ClosedNow,
                ObservationRecord::JournalUnavailable
            )
        );
        assert_eq!(fixture.requests.borrow().len(), 1);
    }

    #[test]
    fn both_platforms_require_a_confirmed_close_and_never_write_on_replay() {
        for (provider, base, marker) in [
            ("github", "https://github.com/example/core", "pull"),
            (
                "gitlab",
                "https://git.example.test/group/sub/core",
                "-/merge_requests",
            ),
        ] {
            use ReviewState::*;
            let (old, successor) = targets(provider, base, marker);
            let fixture = Fixture {
                states: RefCell::new(
                    [
                        (1, Open, HEAD),
                        (2, Merged, HEAD),
                        (1, Open, HEAD),
                        (1, Closed, HEAD),
                        (1, Closed, HEAD),
                    ]
                    .into(),
                ),
                requests: RefCell::new(vec![]),
                dispatch: CloseDispatch::Acknowledged,
            };
            assert_eq!(
                close_exact_superseded_review(&fixture, &old, &successor, HEAD, || {
                    CloseClaim::Acquired
                }),
                CloseOnlyResult::ClosedNow
            );
            assert_eq!(
                close_exact_superseded_review(&fixture, &old, &successor, HEAD, || {
                    CloseClaim::Acquired
                }),
                CloseOnlyResult::AlreadyClosed
            );
            assert_eq!(*fixture.requests.borrow(), [1]);
        }
    }

    #[test]
    fn an_unknown_write_result_is_never_reported_as_closed_or_retried_in_place() {
        use ReviewState::*;
        let (old, successor) = targets(
            "gitlab",
            "https://git.example.test/group/core",
            "-/merge_requests",
        );
        let fixture = Fixture {
            states: RefCell::new([(1, Open, HEAD), (2, Open, HEAD), (1, Open, HEAD)].into()),
            requests: RefCell::new(vec![]),
            dispatch: CloseDispatch::Indeterminate,
        };
        assert_eq!(
            close_exact_superseded_review(&fixture, &old, &successor, HEAD, || {
                CloseClaim::Acquired
            }),
            CloseOnlyResult::CloseUnconfirmed
        );
        assert_eq!(fixture.requests.borrow().len(), 1);
    }

    #[test]
    fn observed_close_without_provider_acknowledgement_is_not_attributed_to_the_request() {
        let (old, successor) = targets("github", "https://github.com/example/core", "pull");
        let fixture = Fixture {
            states: RefCell::new(
                [
                    (1, ReviewState::Open, HEAD),
                    (2, ReviewState::Open, HEAD),
                    (1, ReviewState::Open, HEAD),
                    (1, ReviewState::Closed, HEAD),
                ]
                .into(),
            ),
            requests: RefCell::new(vec![]),
            dispatch: CloseDispatch::Indeterminate,
        };
        assert_eq!(
            close_exact_superseded_review(&fixture, &old, &successor, HEAD, || {
                CloseClaim::Acquired
            }),
            CloseOnlyResult::ClosedObservedWithoutAcknowledgement
        );
        assert_eq!(*fixture.requests.borrow(), [1]);
    }

    #[test]
    fn observation_only_host_never_claims_or_sends_even_with_matching_head() {
        use ReviewState::*;
        struct ObservationOnly(Fixture);
        impl CloseOnlyHost for ObservationOnly {
            fn observe(&self, target: &HostedReview) -> Option<ReviewObservation> {
                self.0.observe(target)
            }
            fn request_close(&self, _: ReviewClosePermit<'_>) -> CloseDispatch {
                panic!("unconditional close must not be dispatched")
            }
        }
        let (old, successor) = targets("github", "https://github.com/example/core", "pull");
        let host = ObservationOnly(Fixture {
            states: RefCell::new([(1, Open, HEAD), (2, Open, HEAD), (1, Open, HEAD)].into()),
            requests: RefCell::new(vec![]),
            dispatch: CloseDispatch::Indeterminate,
        });
        let claimed = std::cell::Cell::new(false);
        assert_eq!(
            close_exact_superseded_review(&host, &old, &successor, HEAD, || {
                claimed.set(true);
                CloseClaim::Acquired
            }),
            CloseOnlyResult::ExactHeadUnsupported
        );
        assert!(!claimed.get());
        host.0
            .states
            .replace([(1, Merged, HEAD), (1, Merged, HEAD), (1, Merged, HEAD)].into());
        assert_eq!(
            execute_closeout(
                &host,
                &old,
                &successor,
                None,
                || Ok::<_, ()>(Some(())),
                |(), _| panic!("already terminal is observation only"),
                |observation| {
                    assert_eq!(observation.target, old);
                    assert_eq!(observation.head, HEAD);
                    assert_eq!(observation.state, Merged);
                    Ok(true)
                },
            ),
            (CloseOnlyResult::AlreadyMerged, ObservationRecord::Recorded)
        );
    }

    #[test]
    fn approved_head_binding_preserves_exact_bytes_without_normalizing() {
        let approved = "a".repeat(40);
        let different = "b".repeat(40);
        let upper = approved.to_uppercase();
        assert!(review_head_matches!(
            Some(approved.as_str()),
            approved.as_str(),
            exact_head_bytes_equal
        ));
        assert!(!review_head_matches!(
            Some(approved.as_str()),
            different.as_str(),
            exact_head_bytes_equal
        ));
        assert!(!review_head_matches!(
            Some(approved.as_str()),
            upper.as_str(),
            exact_head_bytes_equal
        ));
        assert!(!review_head_matches!(
            None::<&str>,
            approved.as_str(),
            exact_head_bytes_equal
        ));
        assert!(valid_approved_review_head(&"A".repeat(64)));
        assert!(!valid_approved_review_head(&"a".repeat(39)));
        assert!(!valid_approved_review_head(&"a".repeat(41)));
        assert!(!valid_approved_review_head(&"z".repeat(40)));
        assert!(!valid_approved_review_head(&"é".repeat(20)));
        assert!(review_approved_head_changed!(
            Some("a"),
            "a",
            valid_approved_review_head,
            exact_head_bytes_equal
        ));
        assert!(!review_approved_head_changed!(
            None::<&str>,
            approved.as_str(),
            valid_approved_review_head,
            exact_head_bytes_equal
        ));
    }

    #[test]
    fn typed_admission_and_full_observation_identity_match_native_authority() {
        let (old, successor) = targets("github", "https://github.com/example/core", "pull");
        let (_, differently_spelled) = targets("github", "https://github.com/Example/Core", "pull");
        assert!(old.same_project(&differently_spelled));
        assert!(!review_target_matches!(
            review_identity(&successor),
            review_identity(&differently_spelled),
            exact_identity_bytes_equal
        ));
        let targets = [
            old.clone(),
            successor.clone(),
            differently_spelled,
            HostedReview::parse(
                "gitlab",
                "https://git.example.test/group/core/-/merge_requests/1",
            )
            .unwrap(),
            HostedReview::parse(
                "gitlab",
                "https://git.example.test:8443/group/core/-/merge_requests/1",
            )
            .unwrap(),
            HostedReview::parse(
                "gitlab",
                "https://git.example.test/group/Core/-/merge_requests/1",
            )
            .unwrap(),
            HostedReview::parse(
                "gitlab",
                "https://other.example.test/group/core/-/merge_requests/1",
            )
            .unwrap(),
            HostedReview::parse(
                "gitlab",
                "https://git.example.test/group/core/-/merge_requests/2",
            )
            .unwrap(),
        ];
        for observed in &targets {
            for expected in &targets {
                assert_eq!(
                    review_target_matches!(
                        review_identity(observed),
                        review_identity(expected),
                        exact_identity_bytes_equal
                    ),
                    observed == expected
                );
            }
        }
        for basis in [
            ReviewCloseBasis::ReplacedBy(&successor),
            ReviewCloseBasis::Withdrawn,
        ] {
            for capability in [
                ExactCloseCapability::ObservationOnly,
                ExactCloseCapability::HeadConditional,
            ] {
                for approved in [None, Some(HEAD)] {
                    let (enabled, bound) =
                        exact_review_close_admission!(basis, capability, approved);
                    let expected = matches!(basis, ReviewCloseBasis::ReplacedBy(_))
                        && matches!(capability, ExactCloseCapability::HeadConditional);
                    assert_eq!((enabled, bound), (expected, expected && approved.is_some()));
                }
            }
        }
    }

    #[test]
    fn a_capable_host_requires_independently_approved_head_before_claiming() {
        let (old, successor) = targets("github", "https://github.com/example/core", "pull");
        let fixture = Fixture {
            states: RefCell::new(
                [
                    (1, ReviewState::Open, HEAD),
                    (1, ReviewState::Open, HEAD),
                    (2, ReviewState::Merged, HEAD),
                ]
                .into(),
            ),
            requests: RefCell::new(vec![]),
            dispatch: CloseDispatch::Acknowledged,
        };
        assert_eq!(
            execute_closeout(
                &fixture,
                &old,
                &successor,
                None,
                || Ok::<_, ()>(Some(())),
                |(), _| panic!("the just-observed head is not an approval"),
                |_| panic!("nothing terminal observed"),
            ),
            (
                CloseOnlyResult::ApprovedHeadUnavailable,
                ObservationRecord::NotRecorded
            )
        );
        assert!(fixture.requests.borrow().is_empty());
    }

    #[test]
    fn an_atomic_adapter_rejects_a_head_change_after_the_last_observation() {
        use std::cell::Cell;
        struct AtomicHost {
            open_head: Cell<&'static str>,
            observed: Cell<usize>,
            issued: Cell<usize>,
        }
        impl CloseOnlyHost for AtomicHost {
            fn supports_exact_head_close(&self, _: &HostedReview) -> bool {
                true
            }

            fn observe(&self, target: &HostedReview) -> Option<ReviewObservation> {
                self.observed.set(self.observed.get() + 1);
                Some(ReviewObservation {
                    target: target.clone(),
                    state: ReviewState::Open,
                    head: self.open_head.get().into(),
                })
            }

            fn request_close(&self, permit: ReviewClosePermit<'_>) -> CloseDispatch {
                let (target, expected_head) = permit.into_parts();
                assert_eq!(target.number(), 1);
                assert_eq!(expected_head, HEAD);
                assert_ne!(self.open_head.get(), expected_head);
                self.issued.set(self.issued.get() + 1);
                CloseDispatch::Indeterminate
            }
        }
        let (old, successor) = targets("github", "https://github.com/example/core", "pull");
        let host = AtomicHost {
            open_head: Cell::new(HEAD),
            observed: Cell::new(0),
            issued: Cell::new(0),
        };
        assert_eq!(
            close_exact_superseded_review(&host, &old, &successor, HEAD, || {
                assert_eq!(host.observed.get(), 3);
                host.open_head
                    .set("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
                CloseClaim::Acquired
            }),
            CloseOnlyResult::CloseUnconfirmed
        );
        assert_eq!(host.issued.get(), 1);
    }

    #[test]
    fn a_changed_head_or_wrong_project_does_not_write() {
        let (old, successor) = targets("github", "https://github.com/example/core", "pull");
        let (_, foreign) = targets("github", "https://github.com/other/core", "pull");
        let (_, upper_case) = targets("github", "https://github.com/Example/Core", "pull");
        let (gitlab_old, _) = targets(
            "gitlab",
            "https://git.example.test/group/core",
            "-/merge_requests",
        );
        let (_, gitlab_case) = targets(
            "gitlab",
            "https://git.example.test/Group/core",
            "-/merge_requests",
        );
        for (first, next, expected) in [
            (&old, &successor, true),
            (&old, &old, false),
            (&old, &foreign, false),
            (&old, &upper_case, true),
            (&gitlab_old, &gitlab_case, false),
            (&old, &gitlab_case, false),
        ] {
            assert_eq!(
                review_replacement_scope_matches!(
                    first,
                    next,
                    HostedReview::same_project,
                    HostedReview::number
                ),
                expected
            );
        }
        assert!(!review_target_matches!(
            review_identity(&successor),
            review_identity(&old),
            exact_identity_bytes_equal
        ));
        assert!(review_target_matches!(
            review_identity(&old),
            review_identity(&old),
            exact_identity_bytes_equal
        ));
        assert!(review_successor_available!(Some(ReviewState::Open)));
        assert!(review_successor_available!(Some(ReviewState::Merged)));
        assert!(!review_successor_available!(Some(ReviewState::Closed)));
        assert!(!review_successor_available!(Some(ReviewState::Unknown)));
        assert!(!review_successor_available!(None::<ReviewState>));
        assert!(review_rechecked_open_head_matches!(
            HEAD,
            HEAD,
            ReviewState::Open,
            exact_head_bytes_equal
        ));
        assert!(!review_rechecked_open_head_matches!(
            HEAD,
            HEAD,
            ReviewState::Closed,
            exact_head_bytes_equal
        ));
        assert!(!review_rechecked_open_head_matches!(
            HEAD,
            "different",
            ReviewState::Open,
            exact_head_bytes_equal
        ));
        let fixture = Fixture {
            states: RefCell::new([(1, ReviewState::Open, HEAD)].into()),
            requests: RefCell::new(vec![]),
            dispatch: CloseDispatch::Acknowledged,
        };
        assert_eq!(
            close_exact_superseded_review(&fixture, &old, &foreign, HEAD, || CloseClaim::Acquired),
            CloseOnlyResult::ScopeMismatch
        );
        assert_eq!(
            close_exact_superseded_review(&fixture, &old, &successor, &"f".repeat(40), || {
                CloseClaim::Acquired
            }),
            CloseOnlyResult::ReviewedHeadChanged
        );
        assert!(fixture.requests.borrow().is_empty());
    }
}

#[cfg(test)]
mod attempt_tests {
    use super::*;
    use std::cell::Cell;

    struct OpenHost {
        calls: Cell<usize>,
    }

    impl CloseOnlyHost for OpenHost {
        fn supports_exact_head_close(&self, _: &HostedReview) -> bool {
            true
        }

        fn observe(&self, target: &HostedReview) -> Option<ReviewObservation> {
            Some(ReviewObservation {
                target: target.clone(),
                state: ReviewState::Open,
                head: "a".repeat(40),
            })
        }

        fn request_close(&self, _: ReviewClosePermit<'_>) -> CloseDispatch {
            self.calls.set(self.calls.get() + 1);
            CloseDispatch::Indeterminate
        }
    }

    #[test]
    fn an_unconfirmed_attempt_returns_to_observation_without_sending_again() {
        let host = OpenHost {
            calls: Cell::new(0),
        };
        let target = |number| {
            HostedReview::parse(
                "github",
                &format!("https://github.com/example/core/pull/{number}"),
            )
            .unwrap()
        };
        let old = target(1);
        let new = target(2);
        let head = "a".repeat(40);
        assert_eq!(
            close_exact_superseded_review(&host, &old, &new, &head, || CloseClaim::Acquired),
            CloseOnlyResult::CloseUnconfirmed,
        );
        assert_eq!(
            close_exact_superseded_review(&host, &old, &new, &head, || {
                CloseClaim::ExistingOrUncertain
            }),
            CloseOnlyResult::RefreshWithoutReissuing,
        );
        assert_eq!(host.calls.get(), 1);
    }
}
