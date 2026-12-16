macro_rules! ordinary_submission_scope {
    ($no_caller:expr, $authorized:expr, $same_wi:expr, $no_delegation:expr) => {
        $no_caller && $authorized && $same_wi && $no_delegation
    };
}

pub(crate) use ordinary_submission_scope;
