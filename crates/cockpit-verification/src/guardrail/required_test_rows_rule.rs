macro_rules! judge_row {
    ($change:expr) => {
        if $change.present && $change.platforms_kept && $change.inputs_kept {
            RowVerdict::Kept
        } else if $change.named_in_accepted_correction {
            RowVerdict::Corrected
        } else {
            RowVerdict::Violation
        }
    };
}
pub(super) use judge_row;
