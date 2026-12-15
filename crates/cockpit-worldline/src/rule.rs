macro_rules! exact_worldline_binding {
    ($wi:expr, $approval:expr, $contract:expr, $rule:expr, $agent:expr, $operation:expr,
     $branch:expr, $base:expr, $target:expr, $document:expr, $amount:expr) => {
        $wi && $approval
            && $contract
            && $rule
            && $agent
            && $operation
            && $branch
            && $base
            && $target
            && $document
            && $amount
    };
}

macro_rules! worldline_effect_admitted {
    ($binding:expr, $budget:expr, $live:expr, $unexpired:expr) => {
        $binding && $budget && $live && $unexpired
    };
}

pub(crate) use {exact_worldline_binding, worldline_effect_admitted};
