macro_rules! may_acknowledge_current_request {
    ($request:expr, $registration:expr => $request_id:expr, $requested_state:expr) => {{
        let request = $request;
        let registration = $registration;
        may_acknowledge_current_request!(
            request.request_id == $request_id,
            registration.work_item_id == request.target_work_item_id,
            registration.repository_id == request.repository_id,
            registration.generation == request.target_generation,
            request.state == $requested_state
        )
    }};
    ($request_matches:expr, $target_matches:expr, $repository_matches:expr, $current_generation:expr, $still_requested:expr) => {
        $request_matches
            && $target_matches
            && $repository_matches
            && $current_generation
            && $still_requested
    };
}

pub(super) use may_acknowledge_current_request;

#[cfg(test)]
mod tests {
    use cockpit_core::Digest;
    use cockpit_protocol::{
        CollaborationDeclaration, CoordinationIntent, CoordinationRequest,
        CoordinationRequestState, RuntimeCapabilityBinding, WorktreeRegistration,
    };

    #[test]
    fn acknowledge_requires_exact_pending_request_and_current_registered_owner() {
        let repository = Digest::sha256_bytes(b"repository");
        let registration = WorktreeRegistration {
            schema_version: 1,
            repository_id: repository.clone(),
            work_item_id: "WI-C".into(),
            contract_digest: Digest::sha256_bytes(b"contract"),
            worktree_path: "worktree".into(),
            branch: "branch".into(),
            head: "head".into(),
            generation: 4,
            declaration: CollaborationDeclaration::default(),
            runtime: RuntimeCapabilityBinding {
                schema_version: 1,
                runtime_version: "1".into(),
                runtime_digest: Digest::sha256_bytes(b"runtime"),
                capability: "capability".into(),
            },
            environment: None,
        };
        let request = CoordinationRequest {
            schema_version: 1,
            request_id: "request".into(),
            repository_id: repository,
            target_work_item_id: "WI-C".into(),
            target_generation: 4,
            intent: CoordinationIntent::RequestSafePause,
            state: CoordinationRequestState::Requested,
            reason: "fixture".into(),
        };
        let allowed = |request: &CoordinationRequest,
                       registration: &WorktreeRegistration,
                       request_id: &str| {
            super::may_acknowledge_current_request!(request, registration => request_id, CoordinationRequestState::Requested)
        };
        assert!(allowed(&request, &registration, "request"));
        assert!(!allowed(&request, &registration, "other"));
        let mut changed = registration.clone();
        changed.work_item_id = "WI-X".into();
        assert!(!allowed(&request, &changed, "request"));
        changed = registration.clone();
        changed.repository_id = Digest::sha256_bytes(b"other repository");
        assert!(!allowed(&request, &changed, "request"));
        changed = registration.clone();
        changed.generation = 3;
        assert!(!allowed(&request, &changed, "request"));
        changed.generation = 5;
        assert!(!allowed(&request, &changed, "request"));
        for state in [
            CoordinationRequestState::Acknowledged,
            CoordinationRequestState::SafelyPaused,
            CoordinationRequestState::Unavailable,
            CoordinationRequestState::Expired,
            CoordinationRequestState::Resumed,
        ] {
            let mut changed_request = request.clone();
            changed_request.state = state;
            assert!(!allowed(&changed_request, &registration, "request"));
        }
    }
}
