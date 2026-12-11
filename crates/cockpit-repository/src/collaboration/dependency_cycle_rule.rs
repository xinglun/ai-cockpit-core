macro_rules! dependency_graph_claim {
    ($already_seen:expr) => {
        (!$already_seen, true)
    };
}

macro_rules! dependency_component_blocks {
    ($members:expr, $self_edge:expr) => {
        $members > 1 || $self_edge
    };
}

macro_rules! dependency_cycle_reaches_consumer {
    ($is_consumed_edge:expr, $provider_reaches_cycle:expr) => {
        $is_consumed_edge && $provider_reaches_cycle
    };
}

pub(crate) use {
    dependency_component_blocks, dependency_cycle_reaches_consumer, dependency_graph_claim,
};
