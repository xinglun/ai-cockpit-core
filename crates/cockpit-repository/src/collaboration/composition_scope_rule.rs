macro_rules! may_reconcile_composition_scope {
    ($owner_lock_recovered:expr, $may_have_released:expr, $exact_stop_proof:expr) => {
        $owner_lock_recovered && (!$may_have_released || $exact_stop_proof)
    };
}

pub(crate) use may_reconcile_composition_scope;

macro_rules! scopes_require_isolation {
    ($common_participant:expr, $conflicting_resource:expr) => {
        $common_participant || $conflicting_resource
    };
}

pub(crate) use scopes_require_isolation;

macro_rules! scope_custody_needs_review {
    ($parent_absent:expr, $armed_scope:expr, $exact_stop:expr) => {
        $parent_absent && $armed_scope && !$exact_stop
    };
}

pub(crate) use scope_custody_needs_review;
