macro_rules! managed_rule_confirmed_readback {
    ($tip:expr, $bytes:expr, $endpoint:expr, $repository:expr, $reference:expr $(,)?) => {
        $tip && $bytes && $endpoint && $repository && $reference
    };
}

pub(crate) use managed_rule_confirmed_readback;

macro_rules! retain_confirmed_rule_readback {
    ($sent:expr, $retain:expr) => {
        match $sent {
            LocalOrdinaryGitSend::Confirmed if $retain => LocalOrdinaryGitSend::Confirmed,
            LocalOrdinaryGitSend::Confirmed => LocalOrdinaryGitSend::Unconfirmed,
            result => result,
        }
    };
}

pub(crate) use retain_confirmed_rule_readback;
