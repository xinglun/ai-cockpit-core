macro_rules! protect_unjournaled_finish_reports {
    ($journaled:expr, $reports:expr, $exact_projection:expr) => {
        !$journaled && $reports && !$exact_projection
    };
}

pub(crate) use protect_unjournaled_finish_reports;

macro_rules! exact_finish_string {
    ($actual:expr, $expected:expr) => {
        match $actual {
            Some(actual) => actual == $expected,
            None => false,
        }
    };
}
pub(crate) use exact_finish_string;

macro_rules! exact_recovery_projection {
    (typed,
        $work_item:expr, $expected_work_item:expr, $repository:expr, $expected_repository:expr,
        $state:expr, $expected_state:expr, $decision:expr, $expected_decision:expr,
        $summary_evidence:expr, $outcome_evidence:expr, $expected_evidence:expr,
        $json:expr, $expected_json:expr, $markdown:expr, $expected_markdown:expr $(,)?
    ) => {
        exact_recovery_projection!(
            exact_finish_string!($work_item, $expected_work_item)
                && exact_finish_string!($repository, $expected_repository),
            exact_finish_string!($state, $expected_state)
                && exact_finish_string!($decision, $expected_decision),
            exact_finish_string!($summary_evidence, $expected_evidence)
                && exact_finish_string!($outcome_evidence, $expected_evidence),
            exact_finish_string!($json, $expected_json),
            exact_finish_string!($markdown, $expected_markdown)
        )
    };
    ($identity:expr, $recoverable:expr, $evidence:expr, $json:expr, $markdown:expr) => {
        $identity && $recoverable && $evidence && $json && $markdown
    };
}

pub(crate) use exact_recovery_projection;

macro_rules! finish_artifacts_present {
    ($json:expr, $markdown:expr) => {
        $json.is_some() || $markdown.is_some()
    };
}
pub(crate) use finish_artifacts_present;

macro_rules! exact_rebind_projection {
    ($prior:expr, $replay:expr, $retry:expr, $amendment:expr, $state:expr, $marker:expr) => {
        $prior
            && !$replay
            && !$retry
            && !$amendment
            && exact_finish_string!($state, "checkpointed")
            && $marker.is_some()
    };
}
pub(crate) use exact_rebind_projection;

macro_rules! verification_reconciles_projection {
    (typed, $retry:expr, $amended:expr, $rebind:expr, $prior:expr, $decision:expr, $has_projection:expr) => {
        verification_reconciles_projection!(
            $retry,
            $amended,
            $rebind,
            !$prior && !matches!($decision, DecisionState::Red),
            $has_projection
        )
    };
    ($retry:expr, $amended:expr, $rebind:expr, $first_green:expr, $has_projection:expr) => {
        $retry || $amended || $rebind || ($first_green && $has_projection)
    };
}

pub(crate) use verification_reconciles_projection;

macro_rules! protect_finish_reports_after_reopen {
    ($journaled:expr, $reports:expr, $exact_projection:expr, $exact_reopen:expr) => {
        finish_report_protection_rule::protect_unjournaled_finish_reports!(
            $journaled,
            $reports,
            $exact_projection || $exact_reopen
        )
    };
}

pub(crate) use protect_finish_reports_after_reopen;

macro_rules! reconciliation_publishes_projection {
    (typed, $reconciliation_requested:expr, $outcome:expr) => {
        reconciliation_publishes_projection!($reconciliation_requested, $outcome.is_some())
    };
    ($reconciliation_requested:expr, $outcome_present:expr) => {
        $reconciliation_requested && $outcome_present
    };
}

pub(crate) use reconciliation_publishes_projection;

macro_rules! exact_retry_string_pair {
    ($left:expr, $right:expr) => {
        match $right {
            Some(right) => exact_finish_string!($left, right),
            None => false,
        }
    };
}
pub(crate) use exact_retry_string_pair;

macro_rules! exact_retry_consumption_identity {
    ($consumed:expr, $evidence:expr, $evidence_digest:expr, $contract_digest:expr, $work_item:expr, $repository:expr) => {{
        let consumed = $consumed;
        let evidence = $evidence;
        exact_finish_string!(consumed.verification_evidence_digest, $evidence_digest)
            && exact_finish_string!(consumed.contract_digest, $contract_digest)
            && exact_retry_string_pair!(
                consumed.repository_snapshot_digest,
                evidence.repository_snapshot_digest
            )
            && exact_retry_string_pair!(consumed.runtime_version, evidence.runtime_version)
            && exact_retry_string_pair!(consumed.runtime_digest, evidence.runtime_digest)
            && exact_finish_string!(evidence.work_item_id, $work_item)
            && exact_finish_string!(evidence.repository_id, $repository)
            && exact_finish_string!(evidence.contract_digest, $contract_digest)
            && matches!(evidence.passed, Some(true))
    }};
}
pub(crate) use exact_retry_consumption_identity;

macro_rules! verification_retry_consumption_matches {
    (typed, $schema:expr, $projection:expr, $expected_evidence:expr, $exact:expr) => {
        matches!($schema, Some(1 | 2))
            && verification_retry_consumption_matches!(
                matches!($schema, Some(1)),
                exact_finish_string!($projection, $expected_evidence),
                $exact
            )
    };
    ($legacy_consumption:expr, $projection_matches:expr, $exact_consumption:expr) => {
        $exact_consumption && (!$legacy_consumption || $projection_matches)
    };
}

pub(crate) use verification_retry_consumption_matches;
