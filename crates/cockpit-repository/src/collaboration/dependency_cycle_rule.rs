macro_rules! dependency_graph_claim {
    ($already_seen:expr) => {
        (!$already_seen, true)
    };
}

macro_rules! dependency_component_blocks {
    ($members:expr, $anchor:expr, $outgoing:expr, $has_edge:expr) => {
        $members > 1 || ($has_edge)($outgoing, $anchor)
    };
}

macro_rules! dependency_cycle_reaches_consumer {
    ($upstream_provider:expr, $selected:expr, $contains_provider:expr) => {
        match $upstream_provider {
            Some(provider) => ($contains_provider)($selected, provider),
            None => false,
        }
    };
}

pub(crate) use {
    dependency_component_blocks, dependency_cycle_reaches_consumer, dependency_graph_claim,
};

macro_rules! dependency_discover_consumer_anchor {
    ($consumer:expr, $provider:expr) => {
        match ($consumer, $provider) {
            (None, Some(anchor)) => Some(anchor),
            _ => None,
        }
    };
}

pub(crate) use dependency_discover_consumer_anchor;

macro_rules! dependency_index_discovery {
    ($anchors:expr, $consumer:expr, $provider:expr, $read:expr) => {
        match dependency_discover_consumer_anchor!(
            ($read)($anchors, $consumer),
            ($read)($anchors, $provider)
        ) {
            Some(anchor) => Some(($consumer, anchor)),
            None => None,
        }
    };
}
pub(crate) use dependency_index_discovery;
