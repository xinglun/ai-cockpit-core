macro_rules! may_report_gate_omission {
    ($current_impact:expr, $incremental:expr, $gate_selected:expr) => {
        $current_impact && $incremental && !$gate_selected
    };
}

pub(super) use may_report_gate_omission;

macro_rules! may_accept_prelaunch_refusal {
    ($exact_terminal:expr, $no_workload:expr, $cleanup_known_absent:expr) => {
        $exact_terminal && $no_workload && $cleanup_known_absent
    };
}

pub(super) use may_accept_prelaunch_refusal;
