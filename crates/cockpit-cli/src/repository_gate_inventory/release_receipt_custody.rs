pub(crate) enum ReleaseReceiptMismatch {
    SchemaOrKind,
    Manifest,
    Revision,
    Stage,
    Inventory,
}

macro_rules! release_receipt_mismatch {
    (
        compare: $eq:ident,
        schema: $schema:expr => $expected_schema:expr,
        kind: $kind:expr => $expected_kind:expr,
        manifest: $manifest:expr => $expected_manifest:expr,
        revision: $revision:expr => $expected_revision:expr,
        stage: $stage:expr => $expected_stage:expr,
        required: $required:expr => $expected_required:expr,
        order: $order:expr => $expected_order:expr $(,)?
    ) => {{
        if !$eq!($schema, $expected_schema) || !$eq!($kind, $expected_kind) {
            Some(ReleaseReceiptMismatch::SchemaOrKind)
        } else if !$eq!($manifest, $expected_manifest) {
            Some(ReleaseReceiptMismatch::Manifest)
        } else if !$eq!($revision, $expected_revision) {
            Some(ReleaseReceiptMismatch::Revision)
        } else if !$eq!($stage, $expected_stage) {
            Some(ReleaseReceiptMismatch::Stage)
        } else if !$eq!($required, $expected_required) || !$eq!($order, $expected_order) {
            Some(ReleaseReceiptMismatch::Inventory)
        } else {
            None
        }
    }};
}

macro_rules! validate_release_receipt {
    ($mismatch:expr, $digest_validation:expr) => {{
        match $mismatch {
            Some(failure) => (Some(failure), None),
            None => (None, Some($digest_validation)),
        }
    }};
}

pub(crate) use release_receipt_mismatch;
pub(crate) use validate_release_receipt;
