use cockpit_agent::{
    AgentError, HostDeliveryCapabilities, OutcomeDeliveryApplicationHost,
    OutcomeDeliveryApplicationRequest, OutcomeDeliveryProgress, OutcomeDispatchOrigin,
    OutcomeMessageHost, OutcomeMessageReceipt, assistant_message_events, deliver_outcome,
    deliver_prepared_outcome, deliver_prepared_outcome_with_host_origin,
    ensure_same_outcome_delivery,
};
use cockpit_core::Digest;
use cockpit_protocol::{OutcomeDelivery, OutcomeDeliverySegment};
use std::fs;

fn deliver_prepared_outcome_with_host(
    request: OutcomeDeliveryApplicationRequest<'_>,
    host: &mut impl OutcomeDeliveryApplicationHost,
) -> Result<cockpit_agent::OutcomeDeliveryApplicationResult, AgentError> {
    deliver_prepared_outcome_with_host_origin(
        request,
        host,
        OutcomeDispatchOrigin::BoundManagedArchive,
    )
}

fn local_delivery_repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().expect("repository");
    let result = std::process::Command::new("git")
        .arg("-C")
        .arg(directory.path())
        .args(["init", "--quiet"])
        .output()
        .expect("local Git fixture");
    assert!(result.status.success(), "{:?}", result.stderr);
    directory
}

fn dispatch_paths(
    root: &std::path::Path,
    payload: &OutcomeDelivery,
) -> (std::path::PathBuf, std::path::PathBuf) {
    let key = Digest::sha256_bytes(payload.delivery_id.as_str().as_bytes());
    let key = key.as_str().strip_prefix("sha256:").unwrap();
    let directory = root.join(".git/cockpit-outcome-dispatch-v1");
    (
        directory.join(format!("{key}.dispatch.json")),
        directory.join(format!("{key}.dispatch.lock")),
    )
}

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
fn rejected_noncontiguous_receipt_never_mutates_the_returned_confirmed_prefix() {
    struct MixedReceiptHost;
    impl OutcomeMessageHost for MixedReceiptHost {
        fn capabilities(&self) -> HostDeliveryCapabilities {
            HostDeliveryCapabilities::default()
        }

        fn send_message(
            &mut self,
            segment: &OutcomeDeliverySegment,
        ) -> Result<OutcomeMessageReceipt, AgentError> {
            Ok(OutcomeMessageReceipt::for_segment(
                segment,
                (segment.part == 2).then_some(true),
                None,
            ))
        }
    }
    let payload = delivery();
    let error = deliver_outcome(&payload, &mut MixedReceiptHost, None)
        .expect_err("noncontiguous accepted receipt");
    match error {
        AgentError::DeliveryFailed {
            sent_parts,
            progress,
            message,
        } => {
            assert_eq!(sent_parts, 2);
            assert!(message.contains("contiguous accepted receipt chain"));
            assert!(
                progress.confirmed.is_empty(),
                "rejected receipt leaked into confirmed prefix"
            );
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn rejected_later_receipt_preserves_an_already_confirmed_exact_prefix() {
    struct MixedReceiptHost;
    impl OutcomeMessageHost for MixedReceiptHost {
        fn capabilities(&self) -> HostDeliveryCapabilities {
            HostDeliveryCapabilities::default()
        }
        fn send_message(
            &mut self,
            segment: &OutcomeDeliverySegment,
        ) -> Result<OutcomeMessageReceipt, AgentError> {
            Ok(OutcomeMessageReceipt::for_segment(
                segment,
                (segment.part != 2).then_some(true),
                None,
            ))
        }
    }
    let mut payload = delivery();
    let mut third = payload.segments[1].clone();
    third.part = 3;
    third.body = "Third segment".into();
    third.body_digest = Digest::sha256_bytes(third.body.as_bytes());
    payload.body.push_str(&third.body);
    payload.body_digest = Digest::sha256_bytes(payload.body.as_bytes());
    payload.segments.push(third);
    for segment in &mut payload.segments {
        segment.total_parts = 3;
    }
    let error = deliver_outcome(&payload, &mut MixedReceiptHost, None)
        .expect_err("noncontiguous accepted receipt");
    match error {
        AgentError::DeliveryFailed {
            sent_parts,
            progress,
            message,
        } => {
            assert_eq!(sent_parts, 3);
            assert!(message.contains("contiguous accepted receipt chain"));
            assert_eq!(
                progress.confirmed,
                vec![OutcomeMessageReceipt::for_segment(
                    &payload.segments[0],
                    Some(true),
                    None
                )]
            );
        }
        other => panic!("unexpected error: {other:?}"),
    }
}

#[test]
fn a_corrupted_pending_digest_refuses_all_further_host_dispatch() {
    let repository = local_delivery_repository();
    let payload = delivery();
    let mut host = Host {
        capabilities: HostDeliveryCapabilities::default(),
        messages: Vec::new(),
        fail_after: None,
        accepted: None,
        displayed: None,
    };
    let request = || OutcomeDeliveryApplicationRequest {
        repository: repository.path(),
        work_item_id: &payload.work_item_id,
        delivery: payload.clone(),
        supplied_progress: None,
    };
    let first = deliver_prepared_outcome_with_host(request(), &mut host).expect("pending handoff");
    assert_eq!(host.messages.len(), 1);
    assert_eq!(first.delivery.host_confirmation, "unknown");
    let (path, _) = dispatch_paths(repository.path(), &payload);
    let mut journal: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    journal["pending"]["digest"] =
        serde_json::json!(Digest::sha256_bytes(b"foreign pending digest").as_str());
    fs::write(&path, serde_json::to_vec(&journal).unwrap()).unwrap();
    let corrupt = fs::read(&path).unwrap();
    host.messages.clear();
    let rejected = deliver_prepared_outcome_with_host(request(), &mut host).expect("local handoff");
    assert!(rejected.report.is_err());
    assert!(host.messages.is_empty());
    assert_eq!(fs::read(path).unwrap(), corrupt);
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
fn return_only_application_ignores_a_foreign_receipt_prefix_and_returns_full_body() {
    let directory = tempfile::tempdir().expect("repository");
    let payload = delivery_named("WI-RETURN-LOCAL");
    let expected_count = payload.segments.len();
    let expected_body = payload.body.clone();
    let foreign = OutcomeDeliveryProgress::new(&delivery_named("WI-FOREIGN"));
    let mut host = cockpit_agent::ConfiguredOutcomeMessageHost::ReturnOnly(
        cockpit_agent::ReturnOnlyOutcomeHost::default(),
    );
    let result = deliver_prepared_outcome_with_host(
        OutcomeDeliveryApplicationRequest {
            repository: directory.path(),
            work_item_id: "WI-RETURN-LOCAL",
            delivery: payload,
            supplied_progress: Some(foreign),
        },
        &mut host,
    )
    .expect("return-only handoff must not consume supplied external progress");
    assert_eq!(result.returned_segment_events, Some(expected_count));
    assert_eq!(result.handoff, expected_body);
    assert_eq!(result.host_display_confirmation, "unknown");
    assert_eq!(result.delivery.delivery_state, "returned_to_consumer");
    assert!(!directory.path().join(".ai").exists());
}

#[test]
fn custom_return_only_role_cannot_consume_a_confirmed_foreign_prefix() {
    struct CustomReturnOnly(cockpit_agent::ReturnOnlyOutcomeHost);
    impl OutcomeMessageHost for CustomReturnOnly {
        fn capabilities(&self) -> HostDeliveryCapabilities {
            self.0.capabilities()
        }

        fn send_message(
            &mut self,
            message: &OutcomeDeliverySegment,
        ) -> Result<OutcomeMessageReceipt, AgentError> {
            self.0.send_message(message)
        }
    }
    impl OutcomeDeliveryApplicationHost for CustomReturnOnly {
        fn delivery_mode(&self) -> &'static str {
            "custom_returned_handoff"
        }

        fn is_return_only(&self) -> bool {
            true
        }

        fn returned_segment_count(&self) -> Option<usize> {
            Some(self.0.returned_segment_count())
        }
    }

    let directory = tempfile::tempdir().unwrap();
    let payload = delivery_named("WI-CUSTOM-RETURN");
    let foreign = delivery_named("WI-FOREIGN");
    let mut progress = OutcomeDeliveryProgress::new(&foreign);
    progress.confirmed.push(OutcomeMessageReceipt::for_segment(
        &foreign.segments[0],
        Some(true),
        Some(true),
    ));
    let mut host = CustomReturnOnly(cockpit_agent::ReturnOnlyOutcomeHost::default());
    let expected = OutcomeDeliveryProgress::new(&payload);
    let expected_body = payload.body.clone();
    let count = payload.segments.len();
    let result = deliver_prepared_outcome_with_host(
        OutcomeDeliveryApplicationRequest {
            repository: directory.path(),
            work_item_id: "WI-CUSTOM-RETURN",
            delivery: payload,
            supplied_progress: Some(progress),
        },
        &mut host,
    )
    .unwrap();
    assert_eq!(result.host_delivery_mode, "custom_returned_handoff");
    assert_eq!(result.host_display_confirmation, "unknown");
    assert_eq!(result.returned_segment_events, Some(count));
    assert_eq!(result.handoff, expected_body);
    assert_eq!(result.report.unwrap().progress, expected);
    assert!(!directory.path().join(".ai").exists());
}

#[test]
fn application_service_keeps_exact_confirmed_prefix_without_resending_unknown_next() {
    let directory = local_delivery_repository();
    let payload = delivery_named("WI-APPLICATION-RETRY");
    let (progress_path, _) = dispatch_paths(directory.path(), &payload);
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
    assert_eq!(interrupted.delivery.delivery_state, "delivery_pending");
    assert_eq!(interrupted.report.unwrap().progress.confirmed.len(), 1);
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
    assert_eq!(retried.delivery.delivery_state, "delivery_pending");
    assert_eq!(host.messages.len(), 1);
    assert!(progress_path.exists());
}

#[test]
fn externally_supplied_progress_cannot_override_unreadable_legacy_evidence() {
    let directory = local_delivery_repository();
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
    .expect("full local handoff remains available");
    assert!(result.report.is_err());
    assert!(host.messages.is_empty());
    assert_eq!(fs::read(progress_path).unwrap(), b"not-json");
}

#[test]
fn unreadable_delivery_progress_keeps_the_prepared_handoff_without_sending() {
    let directory = local_delivery_repository();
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
fn unavailable_pending_journal_returns_handoff_before_any_host_effect() {
    let directory = local_delivery_repository();
    let id = "WI-PROGRESS-UNWRITABLE";
    let payload = delivery_named(id);
    let (progress, _) = dispatch_paths(directory.path(), &payload);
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
    assert_eq!(report["deliveryState"], "delivery_failed");
    assert!(report["error"].as_str().unwrap().contains("regular file"));
    assert!(host.messages.is_empty());
    assert!(progress.is_dir());
}

#[test]
fn accepted_effect_with_lost_receipt_is_not_resent_and_does_not_block_another_wi() {
    struct LostReceiptHost {
        effects: Vec<(String, u32)>,
        lose_next_receipt: bool,
    }

    impl OutcomeMessageHost for LostReceiptHost {
        fn capabilities(&self) -> HostDeliveryCapabilities {
            HostDeliveryCapabilities::default()
        }
        fn send_message(
            &mut self,
            segment: &OutcomeDeliverySegment,
        ) -> Result<OutcomeMessageReceipt, AgentError> {
            self.effects
                .push((segment.work_item_id.clone(), segment.part));
            if std::mem::take(&mut self.lose_next_receipt) {
                return Err(AgentError::State {
                    path: "host".into(),
                    message: "accepted externally, then lost the receipt".into(),
                });
            }
            Ok(OutcomeMessageReceipt::for_segment(
                segment,
                Some(true),
                Some(true),
            ))
        }
    }

    impl OutcomeDeliveryApplicationHost for LostReceiptHost {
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

    let directory = local_delivery_repository();
    let mut host = LostReceiptHost {
        effects: Vec::new(),
        lose_next_receipt: true,
    };
    let invoke = |host: &mut LostReceiptHost, id| {
        deliver_prepared_outcome_with_host(
            OutcomeDeliveryApplicationRequest {
                repository: directory.path(),
                work_item_id: id,
                delivery: delivery_named(id),
                supplied_progress: None,
            },
            host,
        )
        .unwrap()
    };

    let first = invoke(&mut host, "WI-UNKNOWN-HOST-EFFECT");
    assert_eq!(first.host_display_confirmation, "unknown");
    assert!(first.handoff.contains("WI-UNKNOWN-HOST-EFFECT"));
    let before = host.effects.clone();
    let replay = invoke(&mut host, "WI-UNKNOWN-HOST-EFFECT");
    assert_eq!(
        host.effects, before,
        "unknown external effect must not be resent"
    );
    assert_eq!(replay.host_display_confirmation, "unknown");
    assert!(replay.handoff.contains("WI-UNKNOWN-HOST-EFFECT"));
    let completed = invoke(&mut host, "WI-UNRELATED-OUTCOME");
    assert_eq!(completed.host_display_confirmation, "display_confirmed");
    assert_eq!(
        host.effects,
        [
            ("WI-UNKNOWN-HOST-EFFECT".into(), 1),
            ("WI-UNRELATED-OUTCOME".into(), 1),
            ("WI-UNRELATED-OUTCOME".into(), 2),
        ]
    );
}

struct ReconcileHost {
    applied: Vec<OutcomeMessageReceipt>,
    lose: bool,
    observe: bool,
}

impl OutcomeMessageHost for ReconcileHost {
    fn capabilities(&self) -> HostDeliveryCapabilities {
        HostDeliveryCapabilities::default()
    }

    fn send_message(
        &mut self,
        segment: &OutcomeDeliverySegment,
    ) -> Result<OutcomeMessageReceipt, AgentError> {
        let receipt = OutcomeMessageReceipt::for_segment(segment, Some(true), Some(false));
        self.applied.push(receipt.clone());
        if std::mem::take(&mut self.lose) {
            return Err(AgentError::State {
                path: "synthetic".into(),
                message: "the receipt was not returned".into(),
            });
        }
        Ok(receipt)
    }

    fn reconcile_message(
        &self,
        segment: &OutcomeDeliverySegment,
    ) -> Result<Option<OutcomeMessageReceipt>, AgentError> {
        Ok(self
            .observe
            .then(|| {
                self.applied
                    .iter()
                    .find(|receipt| receipt.part == segment.part)
                    .cloned()
            })
            .flatten())
    }
}

impl OutcomeDeliveryApplicationHost for ReconcileHost {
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
fn exact_transport_readback_advances_only_to_unsent_part_and_terminal_never_resends() {
    let repository = local_delivery_repository();
    let id = "WI-RECONCILED";
    let delivery = delivery_named(id);
    let mut host = ReconcileHost {
        applied: Vec::new(),
        lose: true,
        observe: false,
    };
    let invoke = |host: &mut ReconcileHost| {
        deliver_prepared_outcome_with_host(
            OutcomeDeliveryApplicationRequest {
                repository: repository.path(),
                work_item_id: id,
                delivery: delivery.clone(),
                supplied_progress: None,
            },
            host,
        )
        .unwrap()
    };
    assert_eq!(
        invoke(&mut host).delivery.delivery_state,
        "delivery_pending"
    );
    assert_eq!(host.applied.len(), 1);
    host.observe = true;
    host.applied[0].segment_digest = Digest::sha256_bytes(b"wrong exact segment");
    assert_eq!(
        invoke(&mut host).delivery.delivery_state,
        "delivery_pending"
    );
    assert_eq!(host.applied.len(), 1);
    host.applied[0].segment_digest = delivery.segments[0].body_digest.clone();
    assert_eq!(invoke(&mut host).delivery.delivery_state, "host_accepted");
    assert_eq!(
        host.applied
            .iter()
            .map(|receipt| receipt.part)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    host.observe = false;
    assert_eq!(invoke(&mut host).delivery.delivery_state, "host_accepted");
    assert_eq!(host.applied.len(), 2);
}

#[test]
fn legacy_partial_progress_is_unknown_not_failed_and_cannot_resend() {
    let repository = local_delivery_repository();
    let id = "WI-LEGACY-PARTIAL";
    let delivery = delivery_named(id);
    let mut legacy = OutcomeDeliveryProgress::new(&delivery);
    legacy.confirmed.push(OutcomeMessageReceipt::for_segment(
        &delivery.segments[0],
        Some(true),
        None,
    ));
    let legacy_path = repository
        .path()
        .join(format!(".ai/outcome-delivery/{id}.progress.json"));
    fs::create_dir_all(legacy_path.parent().unwrap()).unwrap();
    let legacy_bytes = serde_json::to_vec(&legacy).unwrap();
    fs::write(&legacy_path, &legacy_bytes).unwrap();
    let mut forged_newer = legacy;
    forged_newer
        .confirmed
        .push(OutcomeMessageReceipt::for_segment(
            &delivery.segments[1],
            Some(true),
            Some(true),
        ));
    let mut host = ReconcileHost {
        applied: Vec::new(),
        lose: false,
        observe: false,
    };
    let result = deliver_prepared_outcome_with_host(
        OutcomeDeliveryApplicationRequest {
            repository: repository.path(),
            work_item_id: id,
            delivery,
            supplied_progress: Some(forged_newer),
        },
        &mut host,
    )
    .unwrap();
    assert_eq!(result.delivery.delivery_state, "delivery_pending");
    assert_eq!(result.report.unwrap().progress.confirmed.len(), 1);
    assert!(host.applied.is_empty());
    assert_eq!(fs::read(legacy_path).unwrap(), legacy_bytes);
}

#[test]
fn process_cut_after_external_effect_keeps_exact_pending_marker_for_next_invocation() {
    struct ProcessExitHost(std::path::PathBuf);

    impl OutcomeMessageHost for ProcessExitHost {
        fn capabilities(&self) -> HostDeliveryCapabilities {
            HostDeliveryCapabilities::default()
        }
        fn send_message(
            &mut self,
            segment: &OutcomeDeliverySegment,
        ) -> Result<OutcomeMessageReceipt, AgentError> {
            fs::write(&self.0, segment.body_digest.as_str()).unwrap();
            std::process::exit(74);
        }
    }

    impl OutcomeDeliveryApplicationHost for ProcessExitHost {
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

    const ROOT: &str = "COCKPIT_TEST_OUTCOME_MANAGED_CUT_ROOT";
    let id = "WI-CUT-DURABLE";
    let delivery = delivery_named(id);
    if let Some(root) = std::env::var_os(ROOT) {
        let root = std::path::Path::new(&root);
        let mut host = ProcessExitHost(root.join("synthetic-effect"));
        let _ = deliver_prepared_outcome_with_host(
            OutcomeDeliveryApplicationRequest {
                repository: root,
                work_item_id: id,
                delivery,
                supplied_progress: None,
            },
            &mut host,
        );
        panic!("fixture did not reach host transport");
    }

    let repository = local_delivery_repository();
    let exit = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "process_cut_after_external_effect_keeps_exact_pending_marker_for_next_invocation",
        ])
        .env(ROOT, repository.path())
        .status()
        .unwrap();
    assert_eq!(exit.code(), Some(74));
    assert_eq!(
        fs::read_to_string(repository.path().join("synthetic-effect")).unwrap(),
        delivery.segments[0].body_digest.as_str()
    );
    let (state, _) = dispatch_paths(repository.path(), &delivery);
    let journal = fs::read(&state).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&journal).unwrap()["pending"]["part"],
        1
    );
    let mut host = ReconcileHost {
        applied: Vec::new(),
        lose: false,
        observe: false,
    };
    let retry = deliver_prepared_outcome_with_host(
        OutcomeDeliveryApplicationRequest {
            repository: repository.path(),
            work_item_id: id,
            delivery,
            supplied_progress: None,
        },
        &mut host,
    )
    .unwrap();
    assert_eq!(retry.delivery.delivery_state, "delivery_pending");
    assert!(host.applied.is_empty());
    assert_eq!(fs::read(state).unwrap(), journal);
}

#[test]
fn linked_worktrees_share_exact_delivery_lock_without_blocking_another_wi() {
    let repository = local_delivery_repository();
    let other_home = tempfile::tempdir().unwrap();
    let linked = other_home.path().join("linked");
    let git = |arguments: &[&std::ffi::OsStr]| {
        let result = std::process::Command::new("git")
            .arg("-C")
            .arg(repository.path())
            .args(arguments)
            .output()
            .unwrap();
        assert!(result.status.success(), "{:?}", result.stderr);
    };
    git(&[
        "-c".as_ref(),
        "user.name=Fixture".as_ref(),
        "-c".as_ref(),
        "user.email=fixture@example.invalid".as_ref(),
        "commit".as_ref(),
        "--quiet".as_ref(),
        "--no-gpg-sign".as_ref(),
        "--allow-empty".as_ref(),
        "-m".as_ref(),
        "base".as_ref(),
    ]);
    git(&[
        "worktree".as_ref(),
        "add".as_ref(),
        "--detach".as_ref(),
        linked.as_os_str(),
    ]);
    let id = "WI-LINKED-OUTCOME";
    let delivery = delivery_named(id);
    let (_, lock_path) = dispatch_paths(repository.path(), &delivery);
    fs::create_dir_all(lock_path.parent().unwrap()).unwrap();
    let lock = fs::OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .open(lock_path)
        .unwrap();
    lock.try_lock().unwrap();
    let mut host = ReconcileHost {
        applied: Vec::new(),
        lose: false,
        observe: false,
    };
    let invoke = |host: &mut ReconcileHost, root, id, delivery| {
        deliver_prepared_outcome_with_host(
            OutcomeDeliveryApplicationRequest {
                repository: root,
                work_item_id: id,
                delivery,
                supplied_progress: None,
            },
            host,
        )
        .unwrap()
    };
    let blocked = invoke(&mut host, &linked, id, delivery.clone());
    assert!(blocked.handoff.contains(&delivery.body));
    assert!(
        blocked
            .delivery
            .error
            .as_deref()
            .is_some_and(|detail| detail.contains("already being checked")),
        "unexpected delivery result: {blocked:?}"
    );
    assert!(host.applied.is_empty());
    let other_id = "WI-LINKED-DISJOINT";
    assert_eq!(
        invoke(&mut host, &linked, other_id, delivery_named(other_id))
            .delivery
            .delivery_state,
        "host_accepted"
    );
    assert_eq!(host.applied.len(), 2);
    drop(lock);
    assert_eq!(
        invoke(&mut host, &linked, id, delivery.clone())
            .delivery
            .delivery_state,
        "host_accepted"
    );
    assert_eq!(host.applied.len(), 4);
    assert_eq!(
        invoke(&mut host, repository.path(), id, delivery)
            .delivery
            .delivery_state,
        "host_accepted"
    );
    assert_eq!(host.applied.len(), 4);
}
