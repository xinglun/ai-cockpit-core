macro_rules! activation_response_source_matches {
    ($source_request:expr => $request:expr, $source_response:expr => $response:expr,
     $source_actor:expr => $actor:expr, $source_time:expr => $time:expr) => {
        activation_response_source_matches!(
            $source_request == $request,
            $source_response == $response,
            $source_actor == $actor,
            $source_time == $time
        )
    };
    ($request_matches:expr, $response_matches:expr, $actor_matches:expr, $time_matches:expr) => {
        $request_matches && $response_matches && $actor_matches && $time_matches
    };
}

macro_rules! activation_recovery_publication_matches {
    ($request:expr => $current_request:expr, $raw:expr => $current_raw:expr, $source:expr => $current_source:expr,
     $request_left:ident, $request_right:ident => $same_request:expr,
     $raw_left:ident, $raw_right:ident => $same_raw:expr,
     $source_left:ident, $source_right:ident => $same_source:expr) => {
        activation_recovery_publication_matches!(
            { let $request_left = $request; let $request_right = $current_request; $same_request },
            { let $raw_left = $raw; let $raw_right = $current_raw; $same_raw },
            { let $source_left = $source; let $source_right = $current_source; $same_source }
        )
    };
    ($request:expr => $current_request:expr, $raw:expr => $current_raw:expr, $source:expr => $current_source:expr) => {
        activation_recovery_publication_matches!(
            $request => $current_request, $raw => $current_raw, $source => $current_source,
            request_left, request_right => request_left == request_right,
            raw_left, raw_right => raw_left == raw_right,
            source_left, source_right => source_left == source_right
        )
    };
    ($request_current:expr, $raw_inputs_current:expr, $source_current:expr) => {
        $request_current && $raw_inputs_current && $source_current
    };
}

pub(super) use {activation_recovery_publication_matches, activation_response_source_matches};

#[cfg(test)]
mod tests {
    use cockpit_core::Digest;
    use cockpit_protocol::{
        ActivationOwnerBinding, ActivationRecoveryDecision, ActivationRecoveryHumanResponseSource,
        ActivationRecoveryRequest, RuntimeContext,
    };
    use std::{cell::Cell, collections::BTreeMap};

    fn request() -> ActivationRecoveryRequest {
        let digest = Digest::sha256_bytes(b"fixture");
        ActivationRecoveryRequest {
            schema_version: 1,
            capability: "capability".into(),
            repository_id: "repository".into(),
            work_item_id: "WI-A".into(),
            owner: ActivationOwnerBinding {
                worktree_path: "worktree".into(),
                common_directory_id: digest.clone(),
                branch: "branch".into(),
            },
            runtime: RuntimeContext {
                runtime_version: "1".into(),
                protocol_version: 1,
                runtime_digest: digest.clone(),
            },
            head: "head".into(),
            registration_generation: 1,
            registration_digest: digest.clone(),
            contract_digest: digest.clone(),
            summary_digest: digest.clone(),
            repository_snapshot_digest: digest.clone(),
            environment_digest: digest.clone(),
            journal_sequence: 1,
            journal_digest: digest.clone(),
            boundary_journal_digest: digest.clone(),
            before_activation_contract_digest: digest.clone(),
            after_activation_contract_digest: digest.clone(),
            checkpoint_contract_digest: digest.clone(),
            start_fact_digest: digest.clone(),
            differences: Vec::new(),
            raw_evidence_digests: BTreeMap::new(),
            stage: "stage".into(),
            retained_unknowns: Vec::new(),
            required_response: "response".into(),
            question: "question".into(),
            historical_transition_authentication: "unknown".into(),
            business_authority_granted: false,
            fresh_contract_review_required: true,
            request_digest: digest,
        }
    }

    #[test]
    fn activation_response_requires_exact_source_request_response_actor_and_time() {
        let request = request();
        let decision = ActivationRecoveryDecision {
            schema_version: 1,
            decision_id: "decision".into(),
            response: "response".into(),
            request_digest: request.request_digest.clone(),
            human_actor: "human:owner".into(),
            recorder_actor: "recorder".into(),
            assurance: "assurance".into(),
            authority_source_path: "source".into(),
            authority_source_digest: Digest::sha256_bytes(b"source bytes"),
            responded_at: "2020-01-01T00:00:00Z".into(),
            reason: "fixture".into(),
        };
        let source = ActivationRecoveryHumanResponseSource {
            schema_version: 1,
            kind: "human_activation_recovery_response_source".into(),
            request_digest: request.request_digest.clone(),
            response: decision.response.clone(),
            human_actor: decision.human_actor.clone(),
            responded_at: decision.responded_at.clone(),
            provenance: "fixture".into(),
        };
        let allowed = |source: &ActivationRecoveryHumanResponseSource| {
            super::activation_response_source_matches!(
                source.request_digest => request.request_digest,
                source.response => decision.response,
                source.human_actor => decision.human_actor,
                source.responded_at => decision.responded_at
            )
        };
        assert!(allowed(&source));
        let changes: [fn(&mut ActivationRecoveryHumanResponseSource); 4] = [
            |value| value.request_digest = Digest::sha256_bytes(b"changed request"),
            |value| value.response = "changed response".into(),
            |value| value.human_actor = "human:other".into(),
            |value| value.responded_at = "2020-01-01T00:00:01Z".into(),
        ];
        for change in changes {
            let mut changed = source.clone();
            change(&mut changed);
            assert!(!allowed(&changed));
        }
    }

    #[test]
    fn activation_publication_rechecks_full_request_and_raw_bytes_without_late_reads_after_failure()
    {
        let request = request();
        let raw: BTreeMap<String, Vec<u8>> = BTreeMap::from([
            ("contract".into(), b"contract bytes".to_vec()),
            ("summary".into(), b"summary bytes".to_vec()),
        ]);
        let source = b"source bytes".to_vec();
        let allowed = |current: &ActivationRecoveryRequest,
                       observed: &BTreeMap<String, Vec<u8>>,
                       observed_source: &Vec<u8>| {
            super::activation_recovery_publication_matches!(
                &request => current, &raw => observed, &source => observed_source
            )
        };
        assert!(allowed(&request, &raw, &source));
        let mut changed_request = request.clone();
        changed_request.head = "changed head".into();
        assert!(!allowed(&changed_request, &raw, &source));
        let mut changed_raw = raw.clone();
        changed_raw.get_mut("contract").unwrap().push(0);
        assert!(!allowed(&request, &changed_raw, &source));
        changed_raw.remove("summary");
        assert!(!allowed(&request, &changed_raw, &source));
        let mut changed_source = source.clone();
        changed_source.push(0);
        assert!(!allowed(&request, &raw, &changed_source));
        let raw_reads = Cell::new(0);
        let source_reads = Cell::new(0);
        assert!(!super::activation_recovery_publication_matches!(
            &request => &changed_request,
            &raw => { raw_reads.set(raw_reads.get() + 1); &raw },
            &source => { source_reads.set(source_reads.get() + 1); &source }
        ));
        assert_eq!((raw_reads.get(), source_reads.get()), (0, 0));
        assert!(!super::activation_recovery_publication_matches!(
            &request => &request, &raw => &changed_raw,
            &source => { source_reads.set(source_reads.get() + 1); &source }
        ));
        assert_eq!(source_reads.get(), 0);
    }
}
