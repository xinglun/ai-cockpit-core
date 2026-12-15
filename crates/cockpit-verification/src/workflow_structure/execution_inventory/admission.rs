macro_rules! workflow_step_is_assigned {
    ($registered:expr, $matches:expr) => {
        $registered && $matches
    };
}

pub(crate) use workflow_step_is_assigned;
