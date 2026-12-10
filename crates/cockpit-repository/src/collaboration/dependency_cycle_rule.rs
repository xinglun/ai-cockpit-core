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

pub(super) use {dependency_component_blocks, dependency_graph_claim};
