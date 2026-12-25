use vstd::prelude::*;

#[path = "../../src/lifecycle/finish_report_protection_rule.rs"]
mod finish_report_protection_rule;
use finish_report_protection_rule::{exact_retry_string_pair, exact_retry_consumption_identity, protect_finish_reports_after_reopen,exact_finish_string, finish_artifacts_present, exact_rebind_projection,exact_recovery_projection, protect_unjournaled_finish_reports, reconciliation_publishes_projection, verification_reconciles_projection, verification_retry_consumption_matches};

verus! {
    proof fn unbound_reports_stop_finish_without_a_journal(reports: bool) {
        assert(protect_unjournaled_finish_reports!(false, reports, false) == reports);
    }

    proof fn an_owned_publication_has_no_additional_preservation_stop(journaled: bool, reports: bool) {
        assert(!protect_unjournaled_finish_reports!(journaled, reports, true));
        assert(!protect_unjournaled_finish_reports!(true, reports, false));
    }

    proof fn renewal_requires_the_exact_predecessor(
        identity: bool, recoverable: bool, evidence: bool, json: bool, markdown: bool,
    ) {
        assert(exact_recovery_projection!(identity, recoverable, evidence, json, markdown)
            == (identity && recoverable && evidence && json && markdown));
        assert(!exact_recovery_projection!(true, true, true, true, false));
    }

    spec fn exact_string(value: Option<&str>, expected: &str) -> bool {
        value.is_some() && value.unwrap()@ == expected@
    }

    fn actual_recovery_projection_requires_exact_subject_state_and_all_artifact_bindings(
        work_item: Option<&str>, expected_work_item: &str, repo: Option<&str>, expected_repo: &str,
        state: Option<&str>, expected_state: &str, decision: Option<&str>, expected_decision: &str,
        summary: Option<&str>, outcome: Option<&str>, evidence: &str,
        json: Option<&str>, expected_json: &str, markdown: Option<&str>, expected_markdown: &str,
    ) -> (matched: bool)
        ensures matched <==> exact_string(work_item, expected_work_item)
          && exact_string(repo, expected_repo) && exact_string(state, expected_state)
          && exact_string(decision, expected_decision) && exact_string(summary, evidence)
          && exact_string(outcome, evidence) && exact_string(json, expected_json)
          && exact_string(markdown, expected_markdown),
    {
        exact_recovery_projection!(typed, work_item, expected_work_item, repo, expected_repo,
            state, expected_state, decision, expected_decision, summary, outcome, evidence,
            json, expected_json, markdown, expected_markdown)
    }

    enum DecisionState { Green, Yellow, Red }

    fn actual_artifact_reconciliation_requests_only_the_existing_or_explicit_recovery(
        retry: bool, amendment: bool, prior: Option<&[u8]>, replay: bool,
        state: Option<&str>, marker: Option<&str>, decision: DecisionState,
        report_json: Option<&[u8]>, report_markdown: Option<&[u8]>, outcome: Option<&[u8]>,
    ) -> (result: (bool, bool))
        ensures
            result.0 <==> retry || amendment || (prior.is_some() && !replay && !retry && !amendment
                && exact_string(state, "checkpointed") && marker.is_some())
                || (prior.is_none() && decision != DecisionState::Red
                    && (report_json.is_some() || report_markdown.is_some() || outcome.is_some())),
            result.1 <==> result.0 && outcome.is_some(),
    {
        let rebind = exact_rebind_projection!(prior.is_some(), replay, retry, amendment, state, marker);
        let present = finish_artifacts_present!(report_json, report_markdown) || outcome.is_some();
        let requested = verification_reconciles_projection!(typed, retry, amendment, rebind, prior.is_some(), decision, present);
        (requested, reconciliation_publishes_projection!(typed, requested, outcome))
    }

    fn either_physical_report_member_requires_preservation_without_authorized_predecessor(
        journal: Option<&[u8]>, json: Option<&[u8]>, markdown: Option<&[u8]>,
        exact_projection: bool, exact_reopen: bool,
    ) -> (stop: bool)
        ensures stop <==> journal.is_none() && (json.is_some() || markdown.is_some())
            && !exact_projection && !exact_reopen,
    {
        let present = finish_artifacts_present!(json, markdown);
        protect_finish_reports_after_reopen!(journal.is_some(), present, exact_projection, exact_reopen)
    }

    proof fn ordinary_first_pass_only_reconciles_an_existing_projection(
        retry: bool, amendment: bool, rebound: bool, first_green: bool, present: bool,
    ) {
        assert(verification_reconciles_projection!(retry, amendment, rebound, first_green, present)
            == (retry || amendment || rebound || (first_green && present)));
        assert(!verification_reconciles_projection!(false, false, false, true, false));
        assert(verification_reconciles_projection!(true, false, false, false, false));
    }

    proof fn admitting_retry_is_not_publication(reconciliation: bool, outcome_present: bool) {
        assert(reconciliation_publishes_projection!(reconciliation, outcome_present)
            == (reconciliation && outcome_present));
        assert(!reconciliation_publishes_projection!(true, false));
    }

    proof fn retry_consumption_never_uses_unbound_evidence(
        legacy: bool, projection_matches: bool, exact_evidence: bool,
    ) {
        assert(verification_retry_consumption_matches!(legacy, projection_matches, exact_evidence)
            == (exact_evidence && (!legacy || projection_matches)));
        assert(!verification_retry_consumption_matches!(true, false, true));
        assert(!verification_retry_consumption_matches!(false, true, false));
    }

    struct RetryConsumedFields<'a> {
        verification_evidence_digest: Option<&'a str>,
        contract_digest: Option<&'a str>,
        repository_snapshot_digest: Option<&'a str>,
        runtime_version: Option<&'a str>,
        runtime_digest: Option<&'a str>,
    }

    struct RetryEvidenceFields<'a> {
        work_item_id: Option<&'a str>,
        repository_id: Option<&'a str>,
        contract_digest: Option<&'a str>,
        repository_snapshot_digest: Option<&'a str>,
        runtime_version: Option<&'a str>,
        runtime_digest: Option<&'a str>,
        passed: Option<bool>,
    }

    spec fn same_present_string(left: Option<&str>, right: Option<&str>) -> bool {
        left.is_some() && right.is_some() && left.unwrap()@ == right.unwrap()@
    }

    fn actual_consumed_retry_requires_typed_exact_current_evidence(
        schema: Option<u64>, summary_projection: Option<&str>,
        consumed: &RetryConsumedFields<'_>, evidence: &RetryEvidenceFields<'_>,
        evidence_digest: &str, contract_digest: &str, work_item_id: &str, repository_id: &str,
    ) -> (accepted: bool)
        ensures accepted <==> (schema == Some(1u64) || schema == Some(2u64))
            && (schema != Some(1u64) || exact_string(summary_projection, evidence_digest))
            && exact_string(consumed.verification_evidence_digest, evidence_digest)
            && exact_string(consumed.contract_digest, contract_digest)
            && same_present_string(consumed.repository_snapshot_digest, evidence.repository_snapshot_digest)
            && same_present_string(consumed.runtime_version, evidence.runtime_version)
            && same_present_string(consumed.runtime_digest, evidence.runtime_digest)
            && exact_string(evidence.work_item_id, work_item_id)
            && exact_string(evidence.repository_id, repository_id)
            && exact_string(evidence.contract_digest, contract_digest)
            && evidence.passed == Some(true),
    {
        let exact = exact_retry_consumption_identity!(
            consumed, evidence, evidence_digest, contract_digest, work_item_id, repository_id
        );
        verification_retry_consumption_matches!(typed, schema, summary_projection, evidence_digest, exact)
    }

    #[cfg(cockpit_verus_negative_untyped_retry_identity)]
    fn equal_missing_snapshot_cannot_bind_consumed_retry() {
        let consumed = RetryConsumedFields {
            verification_evidence_digest: Some("evidence"), contract_digest: Some("contract"),
            repository_snapshot_digest: None, runtime_version: Some("runtime"),
            runtime_digest: Some("runtime_digest"),
        };
        let evidence = RetryEvidenceFields {
            work_item_id: Some("WI-RETRY"), repository_id: Some("repository"),
            contract_digest: Some("contract"), repository_snapshot_digest: None,
            runtime_version: Some("runtime"), runtime_digest: Some("runtime_digest"), passed: Some(true),
        };
        let accepted = actual_consumed_retry_requires_typed_exact_current_evidence(
            Some(2), None, &consumed, &evidence, "evidence", "contract", "WI-RETRY", "repository"
        );
        proof { assert(accepted); }
    }

    #[cfg(cockpit_verus_negative_phantom_projection)]
    proof fn retry_with_no_outcome_can_claim_publication() {
        assert(reconciliation_publishes_projection!(true, false));
    }

    #[cfg(cockpit_verus_negative)]
    proof fn an_unbound_report_can_be_replaced_without_a_journal() {
        let can_replace = !protect_unjournaled_finish_reports!(false, true, false)
            || exact_recovery_projection!(true, true, true, true, false)
            || verification_reconciles_projection!(false, false, false, true, false);
        assert(can_replace);
    }
}
