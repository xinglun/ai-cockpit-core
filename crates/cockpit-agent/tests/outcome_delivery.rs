use cockpit_agent::{
    AgentError, HostDeliveryCapabilities, OutcomeDeliveryApplicationHost,
    OutcomeDeliveryApplicationRequest, OutcomeDeliveryProgress, OutcomeMessageHost,
    OutcomeMessageReceipt, assistant_message_events, deliver_outcome, deliver_prepared_outcome,
    deliver_prepared_outcome_with_host, ensure_same_outcome_delivery,
};
use cockpit_core::Digest;
use cockpit_protocol::{OutcomeDelivery, OutcomeDeliverySegment};
use std::fs;

fn delivery() -> OutcomeDelivery {
    delivery_named("WI-DELIVERY")
}

fn delivery_named(work_item_id: &str) -> OutcomeDelivery {
    let first = format!("Outcome: 🟢 {work_item_id}\nWhat was completed\n");
    let second = "Evidence\n";
    let body = format!("{first}{second}");
    let archive = Digest::sha256_bytes(format!("archive:{work_item_id}").as_bytes());
    let id = Digest::sha256_bytes(format!("delivery:{work_item_id}").as_bytes());
    let segment = OutcomeDeliverySegment {
        schema_version: 1,
        delivery_id: id.clone(),
        work_item_id: work_item_id.into(),
        archive_identity: archive.clone(),
        language: "en".into(),
        part: 1,
        total_parts: 2,
        body_digest: Digest::sha256_bytes(first.as_bytes()),
        body: first,
    };
    let second_segment = OutcomeDeliverySegment {
        schema_version: 1,
        delivery_id: id.clone(),
        work_item_id: work_item_id.into(),
        archive_identity: archive.clone(),
        language: "en".into(),
        part: 2,
        total_parts: 2,
        body_digest: Digest::sha256_bytes(second.as_bytes()),
        body: second.into(),
    };
    OutcomeDelivery {
        schema_version: 1,
        delivery_id: id,
        work_item_id: work_item_id.into(),
        archive_identity: archive,
        language: "en".into(),
        view: "full".into(),
        body_digest: Digest::sha256_bytes(body.as_bytes()),
        body_summary: format!("Outcome: 🟢 {work_item_id}"),
        body,
        segments: vec![segment, second_segment],
        delivery_state: "prepared".into(),
        host_confirmation: "unknown".into(),
        next_action: "forward".into(),
        outcome: None,
        legacy_outcome: None,
        error: None,
    }
}

struct Host {
    capabilities: HostDeliveryCapabilities,
    messages: Vec<String>,
    fail_after: Option<usize>,
    accepted: Option<bool>,
    displayed: Option<bool>,
}

impl OutcomeMessageHost for Host {
    fn capabilities(&self) -> HostDeliveryCapabilities {
        self.capabilities
    }

    fn send_message(
        &mut self,
        message: &OutcomeDeliverySegment,
    ) -> Result<OutcomeMessageReceipt, AgentError> {
        if self
            .fail_after
            .is_some_and(|limit| self.messages.len() >= limit)
        {
            return Err(AgentError::State {
                path: "host".into(),
                message: "simulated interruption".into(),
            });
        }
        self.messages.push(message.body.clone());
        Ok(OutcomeMessageReceipt::for_segment(
            message,
            self.accepted,
            self.displayed,
        ))
    }
}

impl OutcomeDeliveryApplicationHost for Host {
    fn delivery_mode(&self) -> &'static str {
        "test_host"
    }

    fn is_return_only(&self) -> bool {
        false
    }

    fn returned_segment_count(&self) -> Option<usize> {
        None
    }
}

#[test]
fn host_acceptance_is_not_display_confirmation_and_messages_are_real_events() {
    let mut host = Host {
        capabilities: HostDeliveryCapabilities {
            acceptance_confirmation: true,
            display_confirmation: false,
            idempotency: true,
        },
        messages: Vec::new(),
        fail_after: None,
        accepted: Some(true),
        displayed: None,
    };
    let report = deliver_outcome(&delivery(), &mut host, None).expect("delivery");
    assert!(report.complete);
    assert_eq!(report.delivery_state, "host_accepted");
    assert_eq!(report.host_confirmation, "accepted");
    assert_eq!(host.messages.len(), 2);
    assert!(host.messages[0].contains("What was completed"));
}

#[test]
fn interrupted_delivery_resumes_same_body_without_new_lifecycle_execution() {
    let payload = delivery();
    let mut host = Host {
        capabilities: HostDeliveryCapabilities::default(),
        messages: Vec::new(),
        fail_after: Some(1),
        accepted: None,
        displayed: None,
    };
    let error = deliver_outcome(&payload, &mut host, None).expect_err("interruption");
    let progress = match error {
        AgentError::DeliveryFailed {
            sent_parts,
            progress,
            ..
        } => {
            assert_eq!(sent_parts, 1);
            *progress
        }
        other => panic!("unexpected error: {other:?}"),
    };
    host.fail_after = None;
    let report = deliver_outcome(&payload, &mut host, Some(&progress)).expect("retry");
    assert!(report.complete);
    assert_eq!(report.delivery_state, "unknown");
    assert!(report.duplicate_risk);
    assert_eq!(host.messages.len(), 3);
}

#[test]
fn display_capability_does_not_promote_missing_per_message_confirmation() {
    let mut host = Host {
        capabilities: HostDeliveryCapabilities {
            acceptance_confirmation: true,
            display_confirmation: true,
            idempotency: true,
        },
        messages: Vec::new(),
        fail_after: None,
        accepted: Some(true),
        displayed: None,
    };
    let report = deliver_outcome(&delivery(), &mut host, None).expect("delivery");
    assert_eq!(report.delivery_state, "host_accepted");
    assert_eq!(report.host_confirmation, "accepted");
}

#[test]
fn non_contiguous_progress_cannot_skip_to_the_end_without_receipts() {
    let payload = delivery();
    let mut progress = OutcomeDeliveryProgress::new(&payload);
    progress.confirmed.push(OutcomeMessageReceipt::for_segment(
        &payload.segments[1],
        Some(true),
        Some(true),
    ));
    let mut host = Host {
        capabilities: HostDeliveryCapabilities::default(),
        messages: Vec::new(),
        fail_after: None,
        accepted: Some(true),
        displayed: Some(true),
    };
    let error = deliver_outcome(&payload, &mut host, Some(&progress)).expect_err("stale progress");
    assert!(
        error
            .to_string()
            .contains("contiguous accepted receipt chain")
    );
    assert!(host.messages.is_empty());
}

#[test]
fn consecutive_work_items_keep_delivery_identity_separate() {
    let first = delivery_named("WI-FIRST");
    let second = delivery_named("WI-SECOND");
    assert_ne!(first.delivery_id, second.delivery_id);
    assert_ne!(first.work_item_id, second.work_item_id);
    let mut host = Host {
        capabilities: HostDeliveryCapabilities::default(),
        messages: Vec::new(),
        fail_after: None,
        accepted: Some(true),
        displayed: Some(true),
    };
    let first_report = deliver_outcome(&first, &mut host, None).expect("first delivery");
    let second_report = deliver_outcome(&second, &mut host, None).expect("second delivery");
    assert_eq!(first_report.work_item_id, "WI-FIRST");
    assert_eq!(second_report.work_item_id, "WI-SECOND");
    assert_eq!(host.messages.len(), 4);
}

#[test]
fn stale_delivery_identity_is_rejected_before_host_message() {
    let expected = delivery();
    let mut candidate = delivery();
    candidate.archive_identity = Digest::sha256_bytes(b"new-archive");
    let error = ensure_same_outcome_delivery(&expected, &candidate).expect_err("stale");
    assert!(error.to_string().contains("stale or mismatched"));
}

#[test]
fn empty_progress_cannot_claim_completion_without_attempting_the_first_segment() {
    let payload = delivery();
    let mut host = Host {
        capabilities: HostDeliveryCapabilities::default(),
        messages: Vec::new(),
        fail_after: Some(0),
        accepted: Some(true),
        displayed: Some(true),
    };
    let error = deliver_outcome(
        &payload,
        &mut host,
        Some(&OutcomeDeliveryProgress::new(&payload)),
    )
    .expect_err("an empty progress chain must still attempt part one");
    match error {
        AgentError::DeliveryFailed {
            sent_parts,
            progress,
            ..
        } => {
            assert_eq!(sent_parts, 0);
            assert!(progress.confirmed.is_empty());
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert!(host.messages.is_empty());
}

#[test]
fn return_only_adapter_reports_segments_without_host_confirmation() {
    let payload = delivery();
    let mut host = cockpit_agent::ReturnOnlyOutcomeHost::default();
    let report = deliver_outcome(&payload, &mut host, None).expect("return-only handoff");
    assert!(report.complete);
    assert_eq!(report.delivery_state, "unknown");
    assert_eq!(report.host_confirmation, "unknown");
    assert_eq!(host.returned_segment_count(), payload.segments.len());
}

#[test]
fn assistant_message_events_preserve_each_segment_without_reconstruction() {
    let payload = delivery();
    let events = assistant_message_events(&payload);
    assert_eq!(events.len(), payload.segments.len());
    for (event, segment) in events.iter().zip(&payload.segments) {
        assert_eq!(event.schema_version, 1);
        assert_eq!(event.event, "assistant_message");
        assert_eq!(&event.segment, segment);
    }
}

#[test]
fn application_service_preserves_return_only_handoff_and_unknown_host_facts() {
    let directory = tempfile::tempdir().expect("repository");
    let payload = delivery_named("WI-APPLICATION-SERVICE");
    let body = payload.body.clone();
    let result = deliver_prepared_outcome(OutcomeDeliveryApplicationRequest {
        repository: directory.path(),
        work_item_id: "WI-APPLICATION-SERVICE",
        delivery: payload,
        supplied_progress: None,
    })
    .expect("shared application delivery");

    assert_eq!(result.host_delivery_mode, "full_handoff_only");
    assert_eq!(result.host_display_confirmation, "unknown");
    assert_eq!(result.returned_segment_events, Some(2));
    assert_eq!(result.delivery.delivery_state, "returned_to_consumer");
    assert_eq!(result.handoff, body);
    let report = result.report.as_ref().expect("typed delivery report");
    assert_eq!(report.delivery_state, "unknown");
    assert_eq!(
        result.delivery_report_json().expect("report projection")["hostConfirmation"],
        "unknown"
    );
}

#[test]
fn application_service_persists_interruption_and_retries_from_accepted_progress() {
    let directory = tempfile::tempdir().expect("repository");
    let payload = delivery_named("WI-APPLICATION-RETRY");
    let progress_path = directory
        .path()
        .join(".ai/outcome-delivery/WI-APPLICATION-RETRY.progress.json");
    let mut host = Host {
        capabilities: HostDeliveryCapabilities::default(),
        messages: Vec::new(),
        fail_after: Some(1),
        accepted: Some(true),
        displayed: Some(true),
    };
    let interrupted = deliver_prepared_outcome_with_host(
        OutcomeDeliveryApplicationRequest {
            repository: directory.path(),
            work_item_id: "WI-APPLICATION-RETRY",
            delivery: payload.clone(),
            supplied_progress: None,
        },
        &mut host,
    )
    .expect("application service returns typed interruption");
    assert!(matches!(
        interrupted.report,
        Err(cockpit_agent::OutcomeDeliveryApplicationFailure::Interrupted { .. })
    ));
    assert!(progress_path.is_file());

    host.fail_after = None;
    let retried = deliver_prepared_outcome_with_host(
        OutcomeDeliveryApplicationRequest {
            repository: directory.path(),
            work_item_id: "WI-APPLICATION-RETRY",
            delivery: payload,
            supplied_progress: None,
        },
        &mut host,
    )
    .expect("retry from persisted progress");
    assert!(retried.report.is_ok());
    assert_eq!(host.messages.len(), 2);
    assert!(!progress_path.exists());
}

#[test]
fn application_service_prefers_explicit_progress_over_stale_persisted_bytes() {
    let directory = tempfile::tempdir().expect("repository");
    let payload = delivery_named("WI-APPLICATION-EXPLICIT");
    let progress_path = directory
        .path()
        .join(".ai/outcome-delivery/WI-APPLICATION-EXPLICIT.progress.json");
    fs::create_dir_all(progress_path.parent().expect("progress parent")).expect("progress dir");
    fs::write(&progress_path, b"not-json").expect("stale progress");
    let mut host = Host {
        capabilities: HostDeliveryCapabilities {
            acceptance_confirmation: true,
            display_confirmation: true,
            idempotency: true,
        },
        messages: Vec::new(),
        fail_after: None,
        accepted: Some(true),
        displayed: Some(true),
    };
    let result = deliver_prepared_outcome_with_host(
        OutcomeDeliveryApplicationRequest {
            repository: directory.path(),
            work_item_id: "WI-APPLICATION-EXPLICIT",
            supplied_progress: Some(OutcomeDeliveryProgress::new(&payload)),
            delivery: payload,
        },
        &mut host,
    )
    .expect("explicit progress takes precedence");
    assert!(result.report.is_ok());
    assert!(!progress_path.exists());
}

#[test]
fn unreadable_delivery_progress_keeps_the_prepared_handoff_without_sending() {
    let directory = tempfile::tempdir().expect("repository");
    let id = "WI-PROGRESS-UNREADABLE";
    let payload = delivery_named(id);
    let progress = directory
        .path()
        .join(".ai/outcome-delivery/WI-PROGRESS-UNREADABLE.progress.json");
    fs::create_dir_all(progress.parent().expect("progress directory")).expect("create directory");
    fs::write(&progress, b"not-json").expect("write invalid progress");
    let mut host = Host {
        capabilities: HostDeliveryCapabilities::default(),
        messages: Vec::new(),
        fail_after: None,
        accepted: Some(true),
        displayed: Some(true),
    };

    let result = deliver_prepared_outcome_with_host(
        OutcomeDeliveryApplicationRequest {
            repository: directory.path(),
            work_item_id: id,
            delivery: payload.clone(),
            supplied_progress: None,
        },
        &mut host,
    )
    .expect("return prepared text even when progress cannot be read");
    assert_eq!(result.delivery.delivery_id, payload.delivery_id);
    assert_eq!(result.delivery.body, payload.body);
    assert!(result.handoff.starts_with(&payload.body));
    assert_eq!(result.delivery.delivery_state, "delivery_failed");
    assert_eq!(result.host_display_confirmation, "unknown");
    assert_eq!(
        result.delivery_report_json().expect("failure report")["deliveryState"],
        "delivery_failed"
    );
    assert!(host.messages.is_empty());
    assert_eq!(fs::read(progress).expect("unchanged progress"), b"not-json");
}

#[test]
fn progress_write_failure_returns_the_handoff_and_known_progress() {
    let directory = tempfile::tempdir().expect("repository");
    let id = "WI-PROGRESS-UNWRITABLE";
    let payload = delivery_named(id);
    let progress = directory
        .path()
        .join(".ai/outcome-delivery/WI-PROGRESS-UNWRITABLE.progress.json");
    fs::create_dir_all(&progress).expect("make progress file unwritable");
    let mut host = Host {
        capabilities: HostDeliveryCapabilities::default(),
        messages: Vec::new(),
        fail_after: Some(1),
        accepted: Some(true),
        displayed: Some(true),
    };

    let result = deliver_prepared_outcome_with_host(
        OutcomeDeliveryApplicationRequest {
            repository: directory.path(),
            work_item_id: id,
            delivery: payload.clone(),
            supplied_progress: Some(OutcomeDeliveryProgress::new(&payload)),
        },
        &mut host,
    )
    .expect("return handoff and progress on write error");
    assert_eq!(result.delivery.body, payload.body);
    assert_eq!(result.host_display_confirmation, "unknown");
    let report = result
        .delivery_report_json()
        .expect("progress failure report");
    assert_eq!(report["sentParts"], 1);
    assert!(report["progress"].is_object());
    assert_eq!(report["deliveryState"], "delivery_failed");
    assert!(
        report["error"]
            .as_str()
            .expect("diagnostic")
            .contains("persist")
    );
    assert!(progress.is_dir());
}
