pub(crate) enum ReleaseReceiptMismatch {
    SchemaOrKind,
    Manifest,
    Revision,
    Stage,
    Inventory,
}

macro_rules! release_receipt_mismatch {
    ($schema:expr, $manifest:expr, $revision:expr, $stage:expr, $inventory:expr) => {{
        if !($schema) {
            Some(ReleaseReceiptMismatch::SchemaOrKind)
        } else if !($manifest) {
            Some(ReleaseReceiptMismatch::Manifest)
        } else if !($revision) {
            Some(ReleaseReceiptMismatch::Revision)
        } else if !($stage) {
            Some(ReleaseReceiptMismatch::Stage)
        } else if !($inventory) {
            Some(ReleaseReceiptMismatch::Inventory)
        } else {
            None
        }
    }};
}

pub(crate) use release_receipt_mismatch;
