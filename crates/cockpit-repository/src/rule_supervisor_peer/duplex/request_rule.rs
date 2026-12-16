macro_rules! may_exchange_rule_command {
    ($peer:expr, $endpoint:expr, $operation:expr, $payload:expr) => {
        $peer && $endpoint && $operation && $payload
    };
}

pub(super) use may_exchange_rule_command;
