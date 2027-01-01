macro_rules! linux_diagnostic_budget {
    ($owner:expr, $setup:expr, $prepare:expr, $build:expr, $cleanup:expr, $floor:expr) => {{
        let owner = $owner as u32;
        let cleanup = $cleanup as u32;
        let step = owner + cleanup;
        let required =
            owner + 4 * ($setup as u32) + ($prepare as u32) + ($build as u32) + 3 * cleanup;
        let floor = $floor as u32;
        (step, if required >= floor { required } else { floor })
    }};
}

pub(super) use linux_diagnostic_budget;
