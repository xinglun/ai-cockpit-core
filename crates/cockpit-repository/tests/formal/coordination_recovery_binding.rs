use vstd::prelude::*;

#[path = "../../src/coordination_recovery_binding_rule.rs"]
mod rule;

use rule::exact_impact_recovery_binding;

verus! {
    struct RecoveryEventObservation<'a> {
        event_id: &'a str,
        work_item_id: &'a str,
        repository_id: &'a str,
        generation: u64,
    }

    struct RecoveryRegistrationObservation<'a> {
        work_item_id: &'a str,
        repository_id: &'a str,
        generation: u64,
    }

    fn exact_event_and_current_consumer_required_for_recovery<'a>(
        event: &RecoveryEventObservation<'a>,
        provider: &RecoveryRegistrationObservation<'a>,
        consumer: &RecoveryRegistrationObservation<'a>,
        event_id: &'a str, consumer_id: &'a str, consumer_generation: u64,
    ) -> (allowed: bool)
        ensures
            allowed <==> (
                event.event_id@ == event_id@
                    && provider.work_item_id@ == event.work_item_id@
                    && consumer.work_item_id@ == consumer_id@
                    && provider.repository_id@ == event.repository_id@
                    && consumer.repository_id@ == event.repository_id@
                    && provider.generation >= event.generation
                    && consumer.generation == consumer_generation
            ),
    {
        exact_impact_recovery_binding!(
            event, provider, consumer => event_id, consumer_id, consumer_generation
        )
    }

    fn typed_recovery_requires_exact_subjects_and_asymmetric_generations<'a>(
        event: &RecoveryEventObservation<'a>,
        provider: &RecoveryRegistrationObservation<'a>,
        consumer: &RecoveryRegistrationObservation<'a>,
        event_id: &'a str, consumer_id: &'a str, consumer_generation: u64,
    ) -> (allowed: bool)
        ensures
            allowed == (event.event_id@ == event_id@
                && provider.work_item_id@ == event.work_item_id@
                && consumer.work_item_id@ == consumer_id@
                && provider.repository_id@ == event.repository_id@
                && consumer.repository_id@ == event.repository_id@
                && provider.generation >= event.generation
                && consumer.generation == consumer_generation),
    {
        exact_event_and_current_consumer_required_for_recovery(
            event, provider, consumer, event_id, consumer_id, consumer_generation
        )
    }

    #[cfg(cockpit_verus_negative_recovery_consumer_identity)]
    fn same_prefix_foreign_consumer_cannot_write_recovery() {
        let event = RecoveryEventObservation {
            event_id: "event-A", work_item_id: "WI-P", repository_id: "repo-A", generation: 2,
        };
        let provider = RecoveryRegistrationObservation {
            work_item_id: "WI-P", repository_id: "repo-A", generation: 3,
        };
        let consumer = RecoveryRegistrationObservation {
            work_item_id: "WI-C-A", repository_id: "repo-A", generation: 4,
        };
        let requested = "WI-C-B";
        let allowed = exact_event_and_current_consumer_required_for_recovery(
            &event, &provider, &consumer, event.event_id, requested, 4,
        );
        proof {
            reveal_strlit("WI-C-A");
            reveal_strlit("WI-C-B");
            assert(consumer.work_item_id@ != requested@);
            assert(allowed);
        }
    }

    #[cfg(cockpit_verus_negative_recovery_repository_identity)]
    fn same_prefix_foreign_repository_cannot_write_recovery() {
        let event = RecoveryEventObservation {
            event_id: "event-A", work_item_id: "WI-P", repository_id: "repo-A", generation: 2,
        };
        let provider = RecoveryRegistrationObservation {
            work_item_id: "WI-P", repository_id: "repo-A", generation: 3,
        };
        let consumer = RecoveryRegistrationObservation {
            work_item_id: "WI-C-A", repository_id: "repo-B", generation: 4,
        };
        let allowed = exact_event_and_current_consumer_required_for_recovery(
            &event, &provider, &consumer, event.event_id, consumer.work_item_id, 4,
        );
        proof {
            reveal_strlit("repo-A");
            reveal_strlit("repo-B");
            assert(event.repository_id@ != consumer.repository_id@);
            assert(allowed);
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn mismatched_event_cannot_write_recovery() {
        let event = RecoveryEventObservation {
            event_id: "event-A", work_item_id: "WI-P", repository_id: "repo-A", generation: 2,
        };
        let provider = RecoveryRegistrationObservation {
            work_item_id: "WI-P", repository_id: "repo-A", generation: 3,
        };
        let consumer = RecoveryRegistrationObservation {
            work_item_id: "WI-C-A", repository_id: "repo-A", generation: 4,
        };
        let requested_event = "event-B";
        let allowed = exact_event_and_current_consumer_required_for_recovery(
            &event, &provider, &consumer, requested_event, consumer.work_item_id, 4,
        );
        proof {
            reveal_strlit("event-A");
            reveal_strlit("event-B");
            assert(event.event_id@ != requested_event@);
            assert(allowed);
        }
    }
}

fn main() {}
