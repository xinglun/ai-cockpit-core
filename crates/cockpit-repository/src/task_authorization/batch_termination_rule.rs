macro_rules! batch_termination_route {
    ($prior:expr, $existing:ident => $observed_action:expr => $requested_action:expr,
     $observed_reason:expr => $requested_reason:expr) => {
        batch_termination_route!(
            $prior, $existing => $observed_action == $requested_action,
            $observed_reason == $requested_reason
        )
    };
    ($prior:expr, $existing:ident => $same_decision:expr, $same_reason:expr) => {
        match $prior {
            None => (true, None),
            Some($existing) if $same_decision && $same_reason => (false, Some($existing)),
            Some(_) => (false, None),
        }
    };
}

pub(super) use batch_termination_route;

#[cfg(test)]
mod tests {
    use cockpit_core::Digest;
    use cockpit_protocol::{TaskAuthorizationBatchEvent, TaskAuthorizationBatchEventKind};

    #[test]
    fn termination_replays_exact_action_and_reason_without_appending_conflicts() {
        let digest = Digest::sha256_bytes(b"fixture");
        let prior = TaskAuthorizationBatchEvent {
            schema_version: 1,
            repository_id: "repository".into(),
            work_item_id: "WI-A".into(),
            manifest_digest: digest.clone(),
            grant_id: digest.clone(),
            sequence: 7,
            operation_id: "operation".into(),
            kind: TaskAuthorizationBatchEventKind::Terminated,
            action: Some("withdraw".into()),
            check_id: None,
            attempt: None,
            outcome: None,
            evidence_ref: None,
            evidence_digest: None,
            reason: "reason".into(),
            recorded_at: "2020-01-01T00:00:00Z".into(),
            record_digest: digest,
        };
        let route = |prior: Option<&TaskAuthorizationBatchEvent>, action: &str, reason: &str| {
            let (append, replay) = super::batch_termination_route!(
                prior, existing => existing.action.as_deref() => Some(action),
                existing.reason.as_str() => reason
            );
            (append, replay.map(|existing| existing.sequence))
        };
        assert_eq!(route(None, "withdraw", "reason"), (true, None));
        assert_eq!(route(Some(&prior), "withdraw", "reason"), (false, Some(7)));
        assert_eq!(route(Some(&prior), "expire", "reason"), (false, None));
        assert_eq!(route(Some(&prior), "withdraw", "changed"), (false, None));
        let mut missing = prior.clone();
        missing.action = None;
        assert_eq!(route(Some(&missing), "withdraw", "reason"), (false, None));
    }
}
