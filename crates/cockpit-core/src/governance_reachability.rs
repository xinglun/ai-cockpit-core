use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GovernanceTransition<State, Action> {
    pub from: State,
    pub action: Action,
    pub to: State,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GovernanceReachability<State> {
    pub completion_reachable: bool,
    pub states_without_exit: BTreeSet<State>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreparedStartRoute {
    Checkpoint,
    HumanReview,
    Blocked,
}

impl PreparedStartRoute {
    pub fn code(self) -> &'static str {
        match self {
            Self::Checkpoint => "checkpoint",
            Self::HumanReview => "human_review",
            Self::Blocked => "blocked",
        }
    }
}

macro_rules! prepared_start_route {
    ($allows_implementation:expr, $has_blockers:expr, $needs_human_review:expr) => {
        if $needs_human_review {
            PreparedStartRoute::HumanReview
        } else if $allows_implementation && !$has_blockers {
            PreparedStartRoute::Checkpoint
        } else {
            PreparedStartRoute::Blocked
        }
    };
}

pub(crate) use prepared_start_route;

macro_rules! human_review_token_bytes {
    () => {
        &[
            b'n', b'e', b'e', b'd', b's', b'_', b'h', b'u', b'm', b'a', b'n', b'_', b'c', b'o',
            b'n', b'f', b'i', b'r', b'm', b'a', b't', b'i', b'o', b'n',
        ]
    };
}
pub(crate) use human_review_token_bytes;

macro_rules! prepared_start_decision_facts {
    ($state:expr, $blocker_count:expr, $review_state:expr) => {{
        let needs_review = match $review_state {
            None => false,
            Some(review) => {
                let expected = human_review_token_bytes!();
                review.len() == expected.len()
                    && review[0] == expected[0]
                    && review[1] == expected[1]
                    && review[2] == expected[2]
                    && review[3] == expected[3]
                    && review[4] == expected[4]
                    && review[5] == expected[5]
                    && review[6] == expected[6]
                    && review[7] == expected[7]
                    && review[8] == expected[8]
                    && review[9] == expected[9]
                    && review[10] == expected[10]
                    && review[11] == expected[11]
                    && review[12] == expected[12]
                    && review[13] == expected[13]
                    && review[14] == expected[14]
                    && review[15] == expected[15]
                    && review[16] == expected[16]
                    && review[17] == expected[17]
                    && review[18] == expected[18]
                    && review[19] == expected[19]
                    && review[20] == expected[20]
                    && review[21] == expected[21]
                    && review[22] == expected[22]
                    && review[23] == expected[23]
            }
        };
        (
            matches!($state, DecisionState::Green | DecisionState::Yellow),
            $blocker_count != 0,
            needs_review,
        )
    }};
}
pub(crate) use prepared_start_decision_facts;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PreparedStartExit {
    RecheckPreflight,
    AwaitOwnerReview,
    RecoverCheckpoint,
    RefreshStatus,
    ImplementationReady,
}

macro_rules! prepared_start_exit {
    ($route:expr, $committed:expr, $status_read:expr) => {
        match ($route, $committed, $status_read) {
            (PreparedStartRoute::HumanReview, _, _) => PreparedStartExit::AwaitOwnerReview,
            (PreparedStartRoute::Blocked, _, _) => PreparedStartExit::RecheckPreflight,
            (PreparedStartRoute::Checkpoint, false, _) => PreparedStartExit::RecoverCheckpoint,
            (PreparedStartRoute::Checkpoint, true, false) => PreparedStartExit::RefreshStatus,
            (PreparedStartRoute::Checkpoint, true, true) => PreparedStartExit::ImplementationReady,
        }
    };
}

pub(crate) use prepared_start_exit;

impl PreparedStartRoute {
    pub fn exit(self, committed: bool, status_read: bool) -> PreparedStartExit {
        self::prepared_start_exit!(self, committed, status_read)
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PreparedStartStage {
    Preflight,
    CheckpointAttempt,
    HumanReview,
    Blocked,
}

pub fn prepared_start_transition(
    allows_implementation: bool,
    has_blockers: bool,
    needs_human_review: bool,
) -> GovernanceTransition<PreparedStartStage, PreparedStartRoute> {
    let action =
        self::prepared_start_route!(allows_implementation, has_blockers, needs_human_review);
    let to = match action {
        PreparedStartRoute::Checkpoint => PreparedStartStage::CheckpointAttempt,
        PreparedStartRoute::HumanReview => PreparedStartStage::HumanReview,
        PreparedStartRoute::Blocked => PreparedStartStage::Blocked,
    };
    GovernanceTransition {
        from: PreparedStartStage::Preflight,
        action,
        to,
    }
}

macro_rules! reachable_edge_step {
    ($origin:expr, $destination:expr, |$from:ident| $contains:expr, |$to:ident| $insert:expr) => {{
        let $from = $origin;
        if $contains {
            let $to = $destination;
            $insert
        }
    }};
}

pub(crate) use reachable_edge_step;

fn expand<State: Copy + Ord, Action>(
    mut discovered: BTreeSet<State>,
    transitions: &[&GovernanceTransition<State, Action>],
    reverse: bool,
) -> BTreeSet<State> {
    loop {
        let previous_size = discovered.len();
        for transition in transitions {
            let (origin, destination) = if reverse {
                (transition.to, transition.from)
            } else {
                (transition.from, transition.to)
            };
            self::reachable_edge_step!(
                origin,
                destination,
                |from| discovered.contains(&from),
                |to| {
                    discovered.insert(to);
                }
            );
        }
        if previous_size == discovered.len() {
            return discovered;
        }
    }
}

pub fn inspect<State: Copy + Ord, Action>(
    initial: State,
    completed: &[State],
    safe_handoffs: &[State],
    transitions: &[GovernanceTransition<State, Action>],
) -> GovernanceReachability<State> {
    inspect_enabled(initial, completed, safe_handoffs, transitions, |_| true)
}

pub fn inspect_enabled<State: Copy + Ord, Action>(
    initial: State,
    completed: &[State],
    safe_handoffs: &[State],
    transitions: &[GovernanceTransition<State, Action>],
    enabled: impl Fn(&GovernanceTransition<State, Action>) -> bool,
) -> GovernanceReachability<State> {
    let enabled_transitions = transitions
        .iter()
        .filter(|transition| enabled(transition))
        .collect::<Vec<_>>();
    let reachable = expand(BTreeSet::from([initial]), &enabled_transitions, false);
    inspect_reachable(completed, safe_handoffs, &enabled_transitions, &reachable)
}

fn inspect_reachable<State: Copy + Ord, Action>(
    completed: &[State],
    safe_handoffs: &[State],
    enabled_transitions: &[&GovernanceTransition<State, Action>],
    reachable: &BTreeSet<State>,
) -> GovernanceReachability<State> {
    let can_exit = expand(
        completed.iter().chain(safe_handoffs).copied().collect(),
        enabled_transitions,
        true,
    );

    GovernanceReachability {
        completion_reachable: completed.iter().any(|state| reachable.contains(state)),
        states_without_exit: reachable.difference(&can_exit).copied().collect(),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GovernanceContinuation {
    Automatic,
    ExplicitResume,
}

macro_rules! automatic_edge_progresses {
    ($from_rank:expr, $to_rank:expr) => {
        $to_rank < $from_rank
    };
}

pub(crate) use automatic_edge_progresses;

macro_rules! reachable_automatic_edge_nonprogressing {
    ($continuation:expr, $from:expr, $to:expr,
        |$origin:ident| $reached:expr, |$node:ident| $rank:expr,
        |$from_rank:ident, $to_rank:ident| $progress:expr) => {{
        let from = $from;
        let to = $to;
        matches!($continuation, GovernanceContinuation::Automatic)
            && {
                let $origin = from;
                $reached
            }
            && !{
                let $from_rank = {
                    let $node = from;
                    $rank
                };
                let $to_rank = {
                    let $node = to;
                    $rank
                };
                $progress
            }
    }};
}

pub(crate) use reachable_automatic_edge_nonprogressing;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GovernanceProgress<State> {
    pub reachability: GovernanceReachability<State>,
    pub non_progressing_automatic_edges: BTreeSet<(State, State)>,
}

pub fn inspect_progress<State: Copy + Ord, Action>(
    initial: State,
    completed: &[State],
    safe_handoffs: &[State],
    transitions: &[GovernanceTransition<State, Action>],
    continuation: impl Fn(&GovernanceTransition<State, Action>) -> Option<GovernanceContinuation>,
    rank: impl Fn(State) -> usize,
) -> GovernanceProgress<State> {
    let enabled = transitions
        .iter()
        .filter_map(|transition| Some((transition, continuation(transition)?)))
        .collect::<Vec<_>>();
    let enabled_transitions = enabled
        .iter()
        .map(|(transition, _)| *transition)
        .collect::<Vec<_>>();
    let reachable = expand(BTreeSet::from([initial]), &enabled_transitions, false);
    let non_progressing_automatic_edges = enabled
        .into_iter()
        .filter(|(transition, continuation)| {
            self::reachable_automatic_edge_nonprogressing!(
                *continuation,
                transition.from,
                transition.to,
                |origin| reachable.contains(&origin),
                |state| rank(state),
                |from_rank, to_rank| self::automatic_edge_progresses!(from_rank, to_rank)
            )
        })
        .map(|(transition, _)| (transition.from, transition.to))
        .collect();
    GovernanceProgress {
        reachability: inspect_reachable(completed, safe_handoffs, &enabled_transitions, &reachable),
        non_progressing_automatic_edges,
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum WorkflowCheckGap {
    MissingNormalPathCheck,
    StaleNormalPathCheck,
    MissingFormalProof,
    StaleFormalProof,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct WorkflowCheckRevision<Revision> {
    pub rules: Revision,
    pub normal_path: Option<Revision>,
    pub formal_proof: Option<Revision>,
}

impl<Revision: Eq> WorkflowCheckRevision<Revision> {
    pub fn gaps(&self) -> BTreeSet<WorkflowCheckGap> {
        use WorkflowCheckGap::*;
        [
            (
                &self.normal_path,
                MissingNormalPathCheck,
                StaleNormalPathCheck,
            ),
            (&self.formal_proof, MissingFormalProof, StaleFormalProof),
        ]
        .into_iter()
        .filter_map(|(checked, absent, stale)| match checked {
            Some(revision) if revision == &self.rules => None,
            Some(_) => Some(stale),
            None => Some(absent),
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
    enum State {
        Archive,
        Closed,
        Cleaned,
        Done,
        Tracking,
    }

    fn edge(
        from: State,
        action: &'static str,
        to: State,
    ) -> GovernanceTransition<State, &'static str> {
        GovernanceTransition { from, action, to }
    }

    #[test]
    fn actual_prepared_start_decision_classifies_state_blockers_and_review_token() {
        use crate::{DecisionState, GovernanceDecision};
        for (state, allows) in [
            (DecisionState::Green, true),
            (DecisionState::Yellow, true),
            (DecisionState::Red, false),
        ] {
            for has_blocker in [false, true] {
                for review_state in [
                    None,
                    Some("needs_human_confirmation"),
                    Some("Needs_human_confirmation"),
                    Some("needs_human_confirmation "),
                ] {
                    let decision = GovernanceDecision {
                        state: state.clone(),
                        blockers: if has_blocker {
                            vec!["blocked".into()]
                        } else {
                            vec![]
                        },
                        unknowns: vec![],
                        raw_scanner_unknowns: vec![],
                        material_manifest_digest: None,
                        review_receipt_digest: None,
                        review_assurance: None,
                        effective_unknowns: vec![],
                        safe_actions: vec![],
                        required_checks: vec![],
                        authority: String::new(),
                        outcome_state: String::new(),
                        review_state: review_state.map(str::to_owned),
                        human_decision_request: None,
                    };
                    let expected = if review_state == Some("needs_human_confirmation") {
                        PreparedStartRoute::HumanReview
                    } else if allows && !has_blocker {
                        PreparedStartRoute::Checkpoint
                    } else {
                        PreparedStartRoute::Blocked
                    };
                    assert_eq!(decision.prepared_start_transition().action, expected);
                }
            }
        }
    }

    #[test]
    fn prepared_start_normal_admission_reaches_the_checkpoint_attempt() {
        use PreparedStartStage::*;
        let transition = prepared_start_transition(true, false, false);
        let report = inspect(
            Preflight,
            &[CheckpointAttempt],
            &[HumanReview],
            &[transition],
        );
        assert_eq!(transition.action, PreparedStartRoute::Checkpoint);
        assert_eq!(
            transition.action.exit(false, false),
            PreparedStartExit::RecoverCheckpoint
        );
        assert_eq!(
            transition.action.exit(true, false),
            PreparedStartExit::RefreshStatus
        );
        assert_eq!(
            transition.action.exit(true, true),
            PreparedStartExit::ImplementationReady
        );
        assert!(report.completion_reachable);
        assert!(report.states_without_exit.is_empty());
    }

    #[test]
    fn prepared_start_closed_admission_never_offers_checkpoint_attempt() {
        use PreparedStartStage::*;
        for allows_implementation in [false, true] {
            for has_blockers in [false, true] {
                for needs_human_review in [false, true] {
                    if allows_implementation && !has_blockers && !needs_human_review {
                        continue;
                    }
                    let transition = prepared_start_transition(
                        allows_implementation,
                        has_blockers,
                        needs_human_review,
                    );
                    let report = inspect(
                        Preflight,
                        &[CheckpointAttempt],
                        &[HumanReview],
                        &[transition],
                    );
                    assert_eq!(
                        transition.to,
                        if needs_human_review {
                            HumanReview
                        } else {
                            Blocked
                        }
                    );
                    assert!(!report.completion_reachable);
                    assert_eq!(
                        transition.action.exit(false, false),
                        if needs_human_review {
                            PreparedStartExit::AwaitOwnerReview
                        } else {
                            PreparedStartExit::RecheckPreflight
                        }
                    );
                    let expected = if needs_human_review {
                        BTreeSet::new()
                    } else {
                        BTreeSet::from([Preflight, Blocked])
                    };
                    assert_eq!(report.states_without_exit, expected);
                }
            }
        }
    }

    #[test]
    fn prepared_start_automatic_self_loop_fails_even_with_a_success_exit() {
        use PreparedStartStage::*;

        let admitted = prepared_start_transition(true, false, false);
        let automatic_retry = GovernanceTransition {
            from: Preflight,
            action: admitted.action,
            to: Preflight,
        };
        let report = inspect_progress(
            Preflight,
            &[CheckpointAttempt],
            &[],
            &[admitted, automatic_retry],
            |_| Some(GovernanceContinuation::Automatic),
            |state| usize::from(state == Preflight),
        );
        assert!(report.reachability.completion_reachable);
        assert!(report.reachability.states_without_exit.is_empty());
        assert_eq!(
            report.non_progressing_automatic_edges,
            BTreeSet::from([(Preflight, Preflight)])
        );
    }

    #[test]
    fn prepared_start_explicit_resume_can_restart_then_reach_checkpoint() {
        use PreparedStartStage::*;
        #[derive(Clone, Copy)]
        enum Action {
            Preflight(PreparedStartRoute),
            ResumeAfterCorrection(PreparedStartExit),
        }

        let blocked = prepared_start_transition(false, true, false);
        let admitted = prepared_start_transition(true, false, false);
        let preflight = |transition: GovernanceTransition<_, _>| GovernanceTransition {
            from: transition.from,
            action: Action::Preflight(transition.action),
            to: transition.to,
        };
        let resume = GovernanceTransition {
            from: blocked.to,
            action: Action::ResumeAfterCorrection(blocked.action.exit(false, false)),
            to: blocked.from,
        };
        let report = inspect_progress(
            Preflight,
            &[CheckpointAttempt],
            &[Blocked],
            &[preflight(blocked), resume, preflight(admitted)],
            |transition| match transition.action {
                Action::Preflight(PreparedStartRoute::Blocked | PreparedStartRoute::Checkpoint) => {
                    Some(GovernanceContinuation::Automatic)
                }
                Action::ResumeAfterCorrection(PreparedStartExit::RecheckPreflight) => {
                    Some(GovernanceContinuation::ExplicitResume)
                }
                _ => None,
            },
            |state| usize::from(state == Preflight),
        );
        assert!(report.reachability.completion_reachable);
        assert!(report.reachability.states_without_exit.is_empty());
        assert!(report.non_progressing_automatic_edges.is_empty());
    }

    #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
    enum PreparedCheckpointPath {
        Preflight,
        Checkpoint,
        PendingRecovery,
        ExplicitRecovery,
        Ready,
    }

    #[derive(Clone, Copy)]
    enum PreparedCheckpointAction {
        Enter(PreparedStartRoute),
        Publication(PreparedStartExit),
        Resubmit,
    }

    fn prepared_checkpoint_graph()
    -> [GovernanceTransition<PreparedCheckpointPath, PreparedCheckpointAction>; 4] {
        use PreparedCheckpointPath::*;
        let entry = prepared_start_transition(true, false, false);
        assert_eq!(entry.to, PreparedStartStage::CheckpointAttempt);
        let ready = entry.action.exit(true, true);
        let recover = entry.action.exit(false, false);
        assert_eq!(ready, PreparedStartExit::ImplementationReady);
        assert_eq!(recover, PreparedStartExit::RecoverCheckpoint);
        [
            GovernanceTransition {
                from: Preflight,
                action: PreparedCheckpointAction::Enter(entry.action),
                to: Checkpoint,
            },
            GovernanceTransition {
                from: Checkpoint,
                action: PreparedCheckpointAction::Publication(ready),
                to: Ready,
            },
            GovernanceTransition {
                from: Checkpoint,
                action: PreparedCheckpointAction::Publication(recover),
                to: PendingRecovery,
            },
            GovernanceTransition {
                from: PendingRecovery,
                action: PreparedCheckpointAction::Publication(recover),
                to: ExplicitRecovery,
            },
        ]
    }

    fn prepared_checkpoint_rank(state: PreparedCheckpointPath) -> usize {
        match state {
            PreparedCheckpointPath::Preflight => 3,
            PreparedCheckpointPath::Checkpoint => 2,
            PreparedCheckpointPath::PendingRecovery => 1,
            PreparedCheckpointPath::ExplicitRecovery | PreparedCheckpointPath::Ready => 0,
        }
    }

    #[test]
    fn reachable_three_step_automatic_retry_fails_despite_healthy_alternate_exit() {
        use PreparedCheckpointPath::*;
        let mut edges = prepared_checkpoint_graph().to_vec();
        edges.push(GovernanceTransition {
            from: PendingRecovery,
            action: PreparedCheckpointAction::Resubmit,
            to: Preflight,
        });
        for (retry, expected) in [
            (
                GovernanceContinuation::Automatic,
                BTreeSet::from([(PendingRecovery, Preflight)]),
            ),
            (GovernanceContinuation::ExplicitResume, BTreeSet::new()),
        ] {
            let report = inspect_progress(
                Preflight,
                &[Ready],
                &[ExplicitRecovery],
                &edges,
                |edge| {
                    Some(match edge.action {
                        PreparedCheckpointAction::Resubmit => retry,
                        PreparedCheckpointAction::Enter(PreparedStartRoute::Checkpoint)
                        | PreparedCheckpointAction::Publication(
                            PreparedStartExit::ImplementationReady
                            | PreparedStartExit::RecoverCheckpoint,
                        ) => GovernanceContinuation::Automatic,
                        _ => panic!("unrepresented prepared checkpoint action"),
                    })
                },
                prepared_checkpoint_rank,
            );
            assert!(report.reachability.completion_reachable);
            assert!(report.reachability.states_without_exit.is_empty());
            assert_eq!(
                report.non_progressing_automatic_edges, expected,
                "{retry:?}"
            );
        }
    }

    #[test]
    fn removing_recovery_handoff_leaves_a_reachable_branch_without_exit() {
        use PreparedCheckpointPath::*;
        let graph = prepared_checkpoint_graph();
        let before = inspect_progress(
            Preflight,
            &[Ready],
            &[ExplicitRecovery],
            &graph,
            |_| Some(GovernanceContinuation::Automatic),
            prepared_checkpoint_rank,
        );
        assert!(before.reachability.completion_reachable);
        assert!(before.reachability.states_without_exit.is_empty());
        assert!(before.non_progressing_automatic_edges.is_empty());
        let broken = inspect_progress(
            Preflight,
            &[Ready],
            &[ExplicitRecovery],
            &graph,
            |edge| (edge.to != ExplicitRecovery).then_some(GovernanceContinuation::Automatic),
            prepared_checkpoint_rank,
        );
        assert!(broken.reachability.completion_reachable);
        assert_eq!(
            broken.reachability.states_without_exit,
            BTreeSet::from([PendingRecovery])
        );
        assert!(broken.non_progressing_automatic_edges.is_empty());
    }

    #[test]
    fn nominal_path_cannot_pass_with_only_a_safe_handoff() {
        use State::*;
        let states = inspect(
            Archive,
            &[Done],
            &[Tracking],
            &[edge(Archive, "track", Tracking)],
        );
        assert!(!states.completion_reachable);
        assert!(states.states_without_exit.is_empty());
    }

    #[test]
    fn mutual_wait_in_a_reachable_branch_fails_despite_another_successful_branch() {
        use State::*;
        let states = inspect(
            Archive,
            &[Done],
            &[],
            &[
                edge(Archive, "normal_closeout", Done),
                edge(Archive, "close_waits_for_cleanup", Closed),
                edge(Closed, "cleanup_waits_for_close", Cleaned),
                edge(Cleaned, "close_waits_for_cleanup", Closed),
            ],
        );
        assert!(states.completion_reachable);
        assert_eq!(
            states.states_without_exit,
            BTreeSet::from([Closed, Cleaned])
        );
    }

    #[test]
    fn loop_with_a_legitimate_exit_is_allowed() {
        use State::*;
        let states = inspect(
            Archive,
            &[Done],
            &[Tracking],
            &[
                edge(Archive, "normal_closeout", Done),
                edge(Archive, "observe", Closed),
                edge(Closed, "retry_observation", Archive),
                edge(Closed, "track_pending", Tracking),
            ],
        );
        assert!(states.completion_reachable);
        assert!(states.states_without_exit.is_empty());
    }
    #[test]
    fn registering_a_workflow_without_checks_refuses_coverage() {
        let workflow = WorkflowCheckRevision {
            rules: "new_workflow",
            normal_path: None,
            formal_proof: None,
        };
        assert_eq!(
            workflow.gaps(),
            BTreeSet::from([
                WorkflowCheckGap::MissingNormalPathCheck,
                WorkflowCheckGap::MissingFormalProof,
            ])
        );
    }

    #[test]
    fn changing_rules_invalidates_both_previous_results() {
        let workflow = WorkflowCheckRevision {
            rules: "revised_rules",
            normal_path: Some("previous_rules"),
            formal_proof: Some("previous_rules"),
        };
        assert_eq!(
            workflow.gaps(),
            BTreeSet::from([
                WorkflowCheckGap::StaleNormalPathCheck,
                WorkflowCheckGap::StaleFormalProof,
            ])
        );
        assert!(
            WorkflowCheckRevision {
                rules: "revised_rules",
                normal_path: Some("revised_rules"),
                formal_proof: Some("revised_rules"),
            }
            .gaps()
            .is_empty()
        );
    }
    #[test]
    fn unchanged_action_that_now_needs_an_unavailable_fact_is_not_an_exit() {
        use State::*;
        let rules = [edge(Archive, "track_pending", Tracking)];
        let remote_outcome_available = false;

        let broken = inspect_enabled(Archive, &[Done], &[Tracking], &rules, |rule| {
            rule.action != "track_pending" || remote_outcome_available
        });
        assert_eq!(broken.states_without_exit, BTreeSet::from([Archive]));
        assert!(!broken.completion_reachable);

        let restored = inspect_enabled(Archive, &[Done], &[Tracking], &rules, |_| true);
        assert!(restored.states_without_exit.is_empty());
        assert!(!restored.completion_reachable);

        assert!(
            WorkflowCheckRevision {
                rules: "track_pending_requires_remote_outcome",
                normal_path: Some("track_pending_available_locally"),
                formal_proof: Some("track_pending_available_locally"),
            }
            .gaps()
            .contains(&WorkflowCheckGap::StaleFormalProof)
        );
    }
}
