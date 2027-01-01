use vstd::prelude::*;

#[path = "../../src/local_repository_gates/hosted/first_stop_rule.rs"]
mod rule;
use rule::diagnostic_first_stop;

verus! {
    enum CaptureStop {
        Interrupted,
        Owner,
        Local,
        Both,
        Drain,
    }

    spec fn expired(at: Option<u64>, now: u64) -> bool {
        match at {
            Some(at) => at <= now,
            None => false,
        }
    }

    fn diagnostic_first_stop_preserves_priority(
        now: u64, signal: bool, owner: Option<u64>, local: Option<u64>, completed: bool,
    ) -> (result: Option<CaptureStop>)
        ensures
            matches!(result, Some(CaptureStop::Interrupted)) <==> signal,
            matches!(result, Some(CaptureStop::Drain)) <==> (!signal && completed
                && (expired(owner, now) || expired(local, now))),
            matches!(result, None) <==> (!signal && !expired(owner, now) && !expired(local, now)),
            matches!(result, Some(CaptureStop::Both)) <==> (!signal && !completed
                && expired(owner, now) && owner == local),
            matches!(result, Some(CaptureStop::Owner)) <==> (!signal && !completed
                && expired(owner, now) && (!expired(local, now) || owner.unwrap() < local.unwrap())),
            matches!(result, Some(CaptureStop::Local)) <==> (!signal && !completed
                && expired(local, now) && (!expired(owner, now) || local.unwrap() < owner.unwrap())),
    {
        diagnostic_first_stop!(now, signal, owner, local, completed)
    }

    #[cfg(cockpit_verus_negative)]
    fn diagnostic_first_stop_cannot_lose_signal_priority() {
        let result = diagnostic_first_stop!(2u64, true, Some(1u64), Some(1u64), true);
        assert(matches!(result, Some(CaptureStop::Drain)));
    }
}
