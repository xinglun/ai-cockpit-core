macro_rules! ordinary_cleanup_archive_matches {
    ($contract_matches:expr, $manifest_matches:expr) => {
        $contract_matches && $manifest_matches
    };
}

macro_rules! ordinary_cleanup_apply_binding_matches {
    ($requested:expr, $current:expr) => {
        $requested == $current
    };
}

macro_rules! ordinary_cleanup_custody_matches {
    ($durable_copy:expr, $same_source:expr, $same_revision:expr) => {
        $durable_copy && $same_source && $same_revision
    };
}

pub(super) use {
    ordinary_cleanup_apply_binding_matches, ordinary_cleanup_archive_matches,
    ordinary_cleanup_custody_matches,
};

macro_rules! ordinary_cleanup_may_record_observed_absence {
    ($writer_ready:expr, $authorized:expr, $landed:expr, $branch_absent:expr, $worktree_absent:expr) => {
        $writer_ready && $authorized && $landed && $branch_absent && $worktree_absent
    };
}

pub(super) use ordinary_cleanup_may_record_observed_absence;

macro_rules! ordinary_cleanup_receipt_is_unpublished_draft {
    ($valid_stem:expr, $valid_pid:expr, $valid_write_id:expr) => {
        $valid_stem && $valid_pid && $valid_write_id
    };
}

pub(super) use ordinary_cleanup_receipt_is_unpublished_draft;

macro_rules! ordinary_cleanup_effect_admitted {
    ($preconditions:expr, $current_authority:expr) => {
        $preconditions && $current_authority
    };
}

pub(super) use ordinary_cleanup_effect_admitted;

macro_rules! ordinary_cleanup_may_parallel_observe {
    ($read_only:expr, $shared_deadline:expr, $unexpired:expr, $several:expr) => {
        $read_only && $shared_deadline && $unexpired && $several
    };
}
pub(crate) use ordinary_cleanup_may_parallel_observe;
