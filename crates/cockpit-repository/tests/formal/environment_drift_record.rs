use vstd::prelude::*;

#[path = "../../src/environment_drift_record_rule.rs"]
mod rule;

use rule::{
    environment_drift_history_matches, environment_drift_latest_history,
    environment_drift_record_route,
};

macro_rules! exact_spec_eq {
    ($left:expr, $right:expr) => { spec_eq($left, $right) };
}

verus! {
    ghost struct Event {
        work_item_id: Seq<u8>,
        event_id: Seq<u8>,
    }

    ghost struct Binding {
        repository_id: Seq<u8>,
        provider_generation: u64,
        sequence: u64,
        current_environment_digest: Seq<u8>,
    }

    ghost struct Registration {
        work_item_id: Seq<u8>,
        repository_id: Seq<u8>,
        generation: u64,
    }

    spec fn predecessor_digest(
        history: Option<(Event, Binding)>, baseline_digest: Seq<u8>,
    ) -> Seq<u8> {
        match history {
            Some((_, binding)) => binding.current_environment_digest,
            None => baseline_digest,
        }
    }

    proof fn record_route(
        previous: Option<(Event, Binding)>,
        baseline_digest: Seq<u8>,
        observed_digest: Seq<u8>,
    ) -> (route: (bool, bool))
        ensures
            route.0 == (predecessor_digest(previous, baseline_digest) != observed_digest),
            route.1 <==> predecessor_digest(previous, baseline_digest) == observed_digest
                && previous.is_some(),
            !(route.0 && route.1),
    {
        let digest = predecessor_digest(previous, baseline_digest);
        environment_drift_record_route!(exact_spec_eq, digest => observed_digest, previous)
    }

    proof fn typed_history_and_digest_route(
        event: Event,
        binding: Binding,
        registration: Registration,
        previous_digest: Seq<u8>,
        observed_digest: Seq<u8>,
        previous: Option<(Event, Binding)>,
    ) {
        let matches = environment_drift_history_matches!(exact_spec_eq, event, binding => registration);
        assert(matches == (event.work_item_id == registration.work_item_id
            && binding.repository_id == registration.repository_id
            && binding.provider_generation == registration.generation));
        let route = environment_drift_record_route!(exact_spec_eq, previous_digest => observed_digest, previous);
        assert(route.0 == (previous_digest != observed_digest));
        assert(route.1 == (previous_digest == observed_digest && previous.is_some()));
    }

    spec fn is_latest_max<T>(history: Seq<(u64, T)>, i: int) -> bool {
        0 <= i < history.len() && forall|j: int| 0 <= j < history.len() ==>
            (#[trigger] history[j]).0 <= history[i].0
            && (history[j].0 == history[i].0 ==> j <= i)
    }

    proof fn latest_history_fold_base<T>(candidate: (u64, T)) {
        let selected = environment_drift_latest_history!(
            None::<(u64, T)>, candidate, prior, next => next.0 >= prior.0
        );
        assert(selected == Some(candidate));
        let history = Seq::<(u64, T)>::empty().push(candidate);
        assert(history[0] == candidate);
        assert(is_latest_max(history, 0));
    }

    proof fn latest_history_fold_step<T>(history: Seq<(u64, T)>, i: int, candidate: (u64, T))
        requires is_latest_max(history, i),
    {
        let prior_value = history[i];
        let selected = environment_drift_latest_history!(
            Some(prior_value), candidate, prior, next => next.0 >= prior.0
        );
        let extended = history.push(candidate);
        let index = if candidate.0 >= history[i].0 { history.len() as int } else { i };
        assert(extended[history.len() as int] == candidate);
        assert(extended[i] == history[i]);
        assert(selected == Some(extended[index]));
        assert forall|j: int| 0 <= j < extended.len() implies
            (#[trigger] extended[j]).0 <= extended[index].0
            && (extended[j].0 == extended[index].0 ==> j <= index) by {
            if j < history.len() {
                assert(extended[j] == history[j]);
                assert(history[j].0 <= history[i].0);
            } else {
                assert(j == history.len());
            }
        }
        assert(is_latest_max(extended, index));
    }

    spec fn latest_history(history: Seq<(Event, Binding)>) -> Option<(Event, Binding)>
        decreases history.len(),
    {
        if history.len() == 0 {
            None
        } else {
            environment_drift_latest_history!(latest_history(history.drop_last()), history.last())
        }
    }

    spec fn latest_event_at(history: Seq<(Event, Binding)>, i: int) -> bool {
        0 <= i < history.len() && forall|j: int| 0 <= j < history.len() ==>
            (#[trigger] history[j]).1.sequence <= history[i].1.sequence
            && (history[j].1.sequence == history[i].1.sequence ==> j <= i)
    }

    proof fn complete_history_fold_selects_the_last_highest_sequence(
        history: Seq<(Event, Binding)>,
    ) -> (index: int)
        ensures
            history.len() == 0 <==> latest_history(history).is_none(),
            history.len() > 0 ==> latest_event_at(history, index)
                && latest_history(history) == Some(history[index]),
        decreases history.len(),
    {
        if history.len() == 0 {
            -1
        } else {
            let earlier = history.drop_last();
            let previous = complete_history_fold_selects_the_last_highest_sequence(earlier);
            let last = history.len() - 1;
            assert(history[last] == history.last());
            assert forall|j: int| 0 <= j < last implies #[trigger] history[j] == earlier[j] by {}
            if earlier.len() > 0 && history[last].1.sequence < earlier[previous].1.sequence {
                assert(latest_event_at(history, previous));
                previous
            } else {
                assert(latest_event_at(history, last));
                last
            }
        }
    }

    #[cfg(cockpit_verus_negative_environment_complete_history)]
    proof fn a_later_lower_sequence_can_be_selected() {
        let event = Event { work_item_id: seq![2u8], event_id: seq![3u8] };
        let binding = |sequence: u64| Binding { repository_id: seq![4u8], provider_generation: 1,
            sequence, current_environment_digest: seq![5u8] };
        let history = seq![(event, binding(1)), (event, binding(3)), (event, binding(2))];
        let index = complete_history_fold_selects_the_last_highest_sequence(history);
        assert(history[1].1.sequence == 3 && history[2].1.sequence == 2);
        assert(index == 1);
        assert(latest_history(history) == Some(history[1]));
        assert(latest_history(history) == Some(history[2]));
    }

    #[cfg(cockpit_verus_negative_environment_latest_tie)]
    proof fn equal_sequence_must_select_last_history_event() {
        let selected = environment_drift_latest_history!(
            Some((3u64, 1u64)), (3u64, 2u64), prior, next => next.0 >= prior.0
        );
        assert(selected == Some((3u64, 1u64)));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn unchanged_environment_must_not_append_another_event() {
        let digest = seq![1u8];
        let previous = Some((
            Event { work_item_id: seq![2u8], event_id: seq![3u8] },
            Binding { repository_id: seq![4u8], provider_generation: 1, sequence: 1,
                current_environment_digest: digest },
        ));
        let route = record_route(previous, seq![5u8], digest);
        assert(route.0);
    }
}

fn main() {}
