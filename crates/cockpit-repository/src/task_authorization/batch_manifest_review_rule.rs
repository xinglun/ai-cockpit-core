macro_rules! batch_manifest_review_route {
    ($prior:expr => $candidate:expr, $manifest_equal:expr, $review_equal:expr, $value_equal:expr) => {
        batch_manifest_review_route!(
            $prior,
            stored => ($manifest_equal)(&stored.manifest, &$candidate.manifest),
            ($review_equal)(&stored.review, &$candidate.review),
            ($value_equal)(&stored.runtime_version, &$candidate.runtime_version),
            ($value_equal)(&stored.runtime_digest, &$candidate.runtime_digest)
        )
    };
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

macro_rules! exact_batch_manifest_fields {
    ($left:expr, $right:expr, $equal:expr) => {{
        let TaskAuthorizationBatchManifest {
            schema_version,
            repository_id,
            members,
            manifest_digest,
        } = $left;
        let right = $right;
        ($equal)(schema_version, &right.schema_version)
            && ($equal)(repository_id, &right.repository_id)
            && ($equal)(members, &right.members)
            && ($equal)(manifest_digest, &right.manifest_digest)
    }};
}
pub(super) use exact_batch_manifest_fields;

macro_rules! exact_batch_review_fields {
    ($left:expr, $right:expr, $equal:expr) => {{
        let TaskAuthorizationBatchReview {
            schema_version,
            repository_id,
            manifest_digest,
            decision,
            reviewer_actor,
            authority_source,
            recorded_at,
            reason,
        } = $left;
        let right = $right;
        ($equal)(schema_version, &right.schema_version)
            && ($equal)(repository_id, &right.repository_id)
            && ($equal)(manifest_digest, &right.manifest_digest)
            && ($equal)(decision, &right.decision)
            && ($equal)(reviewer_actor, &right.reviewer_actor)
            && ($equal)(authority_source, &right.authority_source)
            && ($equal)(recorded_at, &right.recorded_at)
            && ($equal)(reason, &right.reason)
    }};
}
pub(super) use exact_batch_review_fields;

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
