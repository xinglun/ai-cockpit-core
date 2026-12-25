macro_rules! frozen_request_exact {
    ($eq:ident, $expected:expr, $observed:expr) => {
        $eq!(($expected).work_item_id, ($observed).work_item_id)
            && $eq!(($expected).node_id, ($observed).node_id)
            && $eq!(($expected).program, ($observed).program)
            && $eq!(($expected).args, ($observed).args)
            && $eq!(($expected).scope, ($observed).scope)
            && $eq!(($expected).stage, ($observed).stage)
            && $eq!(($expected).runner, ($observed).runner)
            && $eq!(($expected).runtime_digest, ($observed).runtime_digest)
            && $eq!(($expected).base_commit, ($observed).base_commit)
            && $eq!(($expected).workers, ($observed).workers)
            && $eq!(($expected).timeout_seconds, ($observed).timeout_seconds)
            && $eq!(($expected).policy, ($observed).policy)
    };
}

macro_rules! frozen_node_matches {
    ($eq:ident, $expected:expr, $observed:expr, $observed_wi:expr, $bound_wi:expr) => {
        match $expected {
            Some(expected) => {
                $eq!($observed_wi, Some($bound_wi))
                    && frozen_request_exact!($eq, expected, $observed)
            }
            None => false,
        }
    };
}

macro_rules! frozen_runtime_exact {
    ($eq:ident, $expected:expr, $observed:expr) => {
        $eq!(($expected).runtime_version, ($observed).runtime_version)
            && $eq!(($expected).protocol_version, ($observed).protocol_version)
            && $eq!(($expected).runtime_digest, ($observed).runtime_digest)
    };
}

macro_rules! frozen_caller_exact {
    ($eq:ident, $expected:expr, $observed:expr) => {
        match ($expected, $observed) {
            (Some(expected), Some(observed)) => {
                $eq!(expected.schema_version, observed.schema_version)
                    && $eq!(expected.actor, observed.actor)
                    && $eq!(expected.authority_source, observed.authority_source)
                    && $eq!(expected.assurance, observed.assurance)
            }
            (None, None) => true,
            _ => false,
        }
    };
}

macro_rules! frozen_context_exact {
    ($eq:ident, $purpose:expr, $execute:expr, $expected_runtime:expr, $observed_runtime:expr,
        $expected_caller:expr, $observed_caller:expr) => {
        $eq!($purpose, $execute)
            && frozen_runtime_exact!($eq, $expected_runtime, $observed_runtime)
            && frozen_caller_exact!($eq, $expected_caller, $observed_caller)
    };
}

macro_rules! frozen_contract_exact {
    ($eq:ident, $expected:expr, $observed:expr, $expected_raw:expr, $observed_raw:expr) => {
        $eq!($expected, $observed) && $eq!($expected_raw, $observed_raw)
    };
}

// With no declared inventory there is nothing to match, so any non-empty
// explicit request set is admitted. A declared inventory must be matched whole.
macro_rules! declared_inventory_admitted {
    ($declared:expr, $requested:expr, $unique:expr, $all_match:expr) => {
        ($declared == 0 && $requested > 0)
            || ($declared > 0 && $unique == $declared && $requested == $declared && $all_match)
    };
}

pub(crate) use {
    declared_inventory_admitted, frozen_caller_exact, frozen_context_exact, frozen_contract_exact,
    frozen_node_matches, frozen_request_exact, frozen_runtime_exact,
};
