macro_rules! settlement_binding {
    ($same_grant:expr, $exact_custody:expr) => {
        $same_grant && $exact_custody
    };
}
pub(crate) use settlement_binding;

macro_rules! apply_confirmed_settlement {
    ($binding_valid:expr, $explicit_apply:expr) => {
        $binding_valid && $explicit_apply
    };
}
pub(crate) use apply_confirmed_settlement;
