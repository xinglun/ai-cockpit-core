use cockpit_protocol::superseded_review::{
    HostedReview, ReviewAccess, ReviewState, SupersededReviewAction, SupersessionEvidence,
};
use serde::Serialize;

#[path = "superseded_review/exact_close_rule.rs"]
mod exact_close_rule;
use exact_close_rule::exact_review_close_admission;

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

fn close_exact_review(
    host: &dyn CloseOnlyHost,
    old: &HostedReview,
    basis: ReviewCloseBasis<'_>,
    approved_head: Option<&str>,
    claim: impl FnOnce() -> CloseClaim,
) -> CloseOnlyResult {
    use CloseOnlyResult::*;
    if let ReviewCloseBasis::ReplacedBy(successor) = basis
        && (!old.same_project(successor) || old.number() == successor.number())
    {
        return ScopeMismatch;
    }
    let exact = |target: &HostedReview| {
        host.observe(target)
            .filter(|observation| &observation.target == target)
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
    if approved_head.is_some_and(|head| {
        !matches!(head.len(), 40 | 64)
            || !head.bytes().all(|byte| byte.is_ascii_hexdigit())
            || before.head != head
    }) {
        return ReviewedHeadChanged;
    }
    if let ReviewCloseBasis::ReplacedBy(successor) = basis
        && !exact(successor)
            .is_some_and(|result| matches!(result.state, ReviewState::Open | ReviewState::Merged))
    {
        return ReplacementUnavailable;
    }
    let (supports_exact_close, head_is_bound) = exact_review_close_admission!(
        matches!(basis, ReviewCloseBasis::ReplacedBy(_)),
        host.supports_exact_head_close(old),
        approved_head.is_some()
    );
    if !supports_exact_close {
        return ExactHeadUnsupported;
    }
    let Some(approved_head) = approved_head.filter(|_| head_is_bound) else {
        return ApprovedHeadUnavailable;
    };
    let Some(rechecked) = exact(old) else {
        return CheckProviderState;
    };
    if rechecked.head != approved_head || rechecked.state != ReviewState::Open {
        return ReviewedHeadChanged;
    }
    match claim() {
        CloseClaim::Acquired => {}
        CloseClaim::ExistingOrUncertain => return RefreshWithoutReissuing,
        CloseClaim::AuthorizationDenied => return AuthorizationDenied,
        CloseClaim::AuthorizationUnavailable => return AuthorizationUnavailable,
        CloseClaim::JournalUnavailable => return JournalUnavailable,
    }
    let dispatch = host.request_close(ReviewClosePermit {
        target: old,
        expected_head: approved_head,
    });
    let closed = exact(old)
        .is_some_and(|result| result.state == ReviewState::Closed && result.head == approved_head);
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
    let Some(initial) = host
        .observe(old)
        .filter(|observation| &observation.target == old)
    else {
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
        host.observe(old)
            .filter(|value| &value.target == old && value.state == state && value.head == head)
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
