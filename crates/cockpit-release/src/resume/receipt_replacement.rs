pub(super) enum ReceiptReplacement {
    Completed,
    NonMonotonic,
    Replace,
}

macro_rules! receipt_replacement {
    ($completed:expr, $recorded_attempt:expr, $requested_attempt:expr) => {
        if $completed {
            ReceiptReplacement::Completed
        } else if $requested_attempt <= $recorded_attempt {
            ReceiptReplacement::NonMonotonic
        } else {
            ReceiptReplacement::Replace
        }
    };
}

pub(super) use receipt_replacement;

macro_rules! commit_validated_receipt {
    ($current:expr, $staged:expr, $validation:expr) => {{
        let validation = $validation;
        if matches!(validation, Ok(())) {
            $current = $staged;
        }
        validation
    }};
}

pub(super) use commit_validated_receipt;

macro_rules! stage_receipt_replacement {
    ($current:expr, $history:expr, $index:expr, $replacement:expr) => {{
        let index = $index;
        let replacement = $replacement;
        let decision = match index {
            Some(index) => {
                receipt_replacement!(
                    matches!($current[index].status, PhaseStatus::Succeeded),
                    $current[index].attempt,
                    replacement.attempt
                )
            }
            None => ReceiptReplacement::Replace,
        };
        if matches!(decision, ReceiptReplacement::Replace) {
            if let Some(index) = index {
                let previous = $current.remove(index);
                $history.push(previous);
            }
            $current.push(replacement);
        }
        decision
    }};
}

pub(super) use stage_receipt_replacement;

macro_rules! history_receipt_step {
    ($last:expr, $current:expr, $phase:expr, $status:expr, $attempt:expr) => {{
        let phase = $phase;
        let attempt = $attempt;
        let previous = $last[phase];
        let current = $current[phase];
        if !matches!($status, PhaseStatus::Succeeded)
            && matches!(current, Some(current) if attempt < current)
            && match previous {
                Some(previous) => previous < attempt,
                None => true,
            }
        {
            $last[phase] = Some(attempt);
            true
        } else {
            false
        }
    }};
}

pub(super) use history_receipt_step;

macro_rules! completed_receipt_replay {
    ($status:expr, $recorded:expr, $requested:expr, $identity_matches:expr, $validation:expr) => {
        if matches!($status, PhaseStatus::Succeeded)
            && matches!(
                ($recorded, $requested),
                (Some(left), Some(right)) if left.id == right.id && left.digest == right.digest
            )
            && $identity_matches
        {
            Some($validation)
        } else {
            None
        }
    };
}

pub(super) use completed_receipt_replay;
