macro_rules! full_budget_admission {
    ($ordered:expr, $requested:expr, $available:expr, $budget:expr) => {{
        let reserve = $requested <= $available;
        (reserve, !reserve && $ordered && $requested == $budget)
    }};
}

pub(super) use full_budget_admission;
