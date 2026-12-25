macro_rules! full_budget_admission {
    ($ordered:expr, $requested:expr, $available:expr, $budget:expr) => {{
        let reserve = $requested <= $available;
        (reserve, !reserve && $ordered && $requested == $budget)
    }};
}

pub(super) use full_budget_admission;

macro_rules! resource_units_remaining {
    ($total:expr, $used:expr) => {{
        let total = $total;
        let used = $used;
        if used <= total { total - used } else { 0 }
    }};
}

pub(super) use resource_units_remaining;

macro_rules! resource_units_reserved {
    ($reserved:expr, $weight:expr) => {{
        let reserved = $reserved;
        let weight = $weight;
        if weight <= usize::MAX - reserved {
            reserved + weight
        } else {
            usize::MAX
        }
    }};
}

pub(super) use resource_units_reserved;

macro_rules! acquire_resource_holder {
    ($reserved:expr, $command:expr) => {{
        let command = $command;
        (
            resource_units_reserved!($reserved, command.resource_weight),
            command,
        )
    }};
}

pub(super) use acquire_resource_holder;

macro_rules! release_resource_holder {
    ($reserved:expr, $command:expr) => {{
        let command = $command;
        (
            resource_units_remaining!($reserved, command.resource_weight),
            command,
        )
    }};
}

pub(super) use release_resource_holder;

macro_rules! ready_candidate_admission {
    ($ordered:expr, $weight:expr, $available:expr, $budget:expr) => {
        match $weight {
            Some(weight) => full_budget_admission!($ordered, weight, $available, $budget),
            None => (false, false),
        }
    };
}

pub(super) use ready_candidate_admission;
