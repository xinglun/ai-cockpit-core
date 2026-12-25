macro_rules! selected_for_resume {
    ($request:expr => $work_item_id:expr, $generation:expr, $paused_state:expr) => {{
        let request = $request;
        selected_for_resume!(
            request.target_work_item_id == $work_item_id,
            request.target_generation == $generation,
            request.state == $paused_state
        )
    }};
    ($target_matches:expr, $generation_matches:expr, $safely_paused:expr) => {
        $target_matches && $generation_matches && $safely_paused
    };
}

pub(super) use selected_for_resume;

#[cfg(test)]
mod tests {
    use cockpit_core::Digest;
    use cockpit_protocol::{CoordinationIntent, CoordinationRequest, CoordinationRequestState};

    #[test]
    fn resume_selects_only_current_safely_paused_request_for_exact_target() {
        let request = CoordinationRequest {
            schema_version: 1,
            request_id: "request".into(),
            repository_id: Digest::sha256_bytes(b"repository"),
            target_work_item_id: "WI-A".into(),
            target_generation: 4,
            intent: CoordinationIntent::RequestSafePause,
            state: CoordinationRequestState::SafelyPaused,
            reason: "fixture".into(),
        };
        let selected = |request: &CoordinationRequest, target: &str, generation: u64| super::selected_for_resume!(request => target, generation, CoordinationRequestState::SafelyPaused);
        assert!(selected(&request, "WI-A", 4));
        assert!(!selected(&request, "WI-B", 4));
        assert!(!selected(&request, "WI-A", 3));
        assert!(!selected(&request, "WI-A", 5));
        for state in [
            CoordinationRequestState::Requested,
            CoordinationRequestState::Acknowledged,
            CoordinationRequestState::Unavailable,
            CoordinationRequestState::Expired,
            CoordinationRequestState::Resumed,
        ] {
            let mut changed = request.clone();
            changed.state = state;
            assert!(!selected(&changed, "WI-A", 4));
        }
    }
}
