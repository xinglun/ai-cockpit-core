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

macro_rules! may_prepare_deferred_scope_successor {
    ($parent_absent:expr, $armed:expr, $exact_predecessor:expr) => {
        $parent_absent && $armed && $exact_predecessor
    };
}

pub(crate) use may_prepare_deferred_scope_successor;

macro_rules! may_retire_deferred_scope_predecessor {
    ($retained_predecessor:expr, $successor_terminal:expr) => {
        $retained_predecessor && $successor_terminal
    };
}

pub(crate) use may_retire_deferred_scope_predecessor;

macro_rules! can_project_deferred_scope_conflict {
    ($exact_current_claim:expr, $armed:expr, $stable_claim:expr) => {
        $exact_current_claim && $armed && $stable_claim
    };
}

pub(crate) use can_project_deferred_scope_conflict;
