macro_rules! may_begin_first_candidate_publication {
    ($exact_checkpoint:expr, $exact_current_plan:expr) => {
        $exact_checkpoint && $exact_current_plan
    };
}

macro_rules! may_persist_first_candidate_receipt {
    ($exact_checkpoint:expr, $exact_current_plan:expr, $requires_native_custody:expr, $native_custody_matches:expr) => {
        ($exact_checkpoint && $exact_current_plan)
            && (!$requires_native_custody || $native_custody_matches)
    };
}

pub(super) use {may_begin_first_candidate_publication, may_persist_first_candidate_receipt};
