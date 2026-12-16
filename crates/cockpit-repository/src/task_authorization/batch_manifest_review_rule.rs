macro_rules! batch_manifest_review_route {
    ($prior:expr, $stored:ident => $same_manifest:expr, $same_review:expr, $same_version:expr, $same_runtime:expr) => {
        match $prior {
            None => (true, None),
            Some($stored) if $same_manifest && $same_review && $same_version && $same_runtime => {
                (false, Some($stored))
            }
            Some(_) => (false, None),
        }
    };
}

pub(super) use batch_manifest_review_route;

macro_rules! registered_publication_root {
    ($observed:expr, $primary:expr) => {
        match $observed {
            None => Some($primary),
            Some(root) => root,
        }
    };
}

pub(super) use registered_publication_root;

macro_rules! capacity_roster_subject {
    ($repository:expr, $origin:expr) => {
        ($repository, $origin)
    };
}

macro_rules! exact_capacity_roster_observation {
    ($current:expr, $bound:expr) => {{
        let current = $current;
        let bound = $bound;
        capacity_roster_subject!(&current.repository, &current.origin)
            == capacity_roster_subject!(&bound.repository, &bound.origin)
            && current.endpoint == bound.endpoint
            && current.reference == bound.reference
            && current.initial_tip == bound.initial_tip
            && current.rule_bytes == bound.rule_bytes
    }};
}

pub(super) use {capacity_roster_subject, exact_capacity_roster_observation};
