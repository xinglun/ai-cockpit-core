macro_rules! ordinary_submission_scope {
    ($caller:expr, $authorized:expr, $work_item:expr, $requested_work_item:expr, $policy:expr $(,)?) => {{
        ordinary_submission_scope!(
            $caller.is_none(),
            $authorized,
            $work_item == $requested_work_item,
            matches!($policy, Ok(None))
        )
    }};
    ($no_caller:expr, $authorized:expr, $same_wi:expr, $no_delegation:expr) => {
        $no_caller && $authorized && $same_wi && $no_delegation
    };
}

pub(crate) use ordinary_submission_scope;
