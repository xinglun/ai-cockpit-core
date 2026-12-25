use super::*;

pub fn archive_work_item(
    root: &Path,
    work_item_id: &str,
) -> Result<LifecycleReceipt, ObserverError> {
    archive_work_item_internal(root, work_item_id, None, None, None).map(|archive| archive.receipt)
}

pub fn archive_work_item_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<LifecycleReceipt, ObserverError> {
    archive_publication_with_caller(root, work_item_id, runtime, None)
        .map(|archive| archive.receipt)
}

pub fn archive_work_item_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<LifecycleReceipt, ObserverError> {
    archive_publication_with_caller(root, work_item_id, runtime, caller)
        .map(|archive| archive.receipt)
}

pub fn archive_historical_work_item_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<LifecycleReceipt, ObserverError> {
    archive_historical_publication_with_runtime(root, work_item_id, runtime)
        .map(|archive| archive.receipt)
}

pub struct ArchivePublication {
    pub(crate) receipt: LifecycleReceipt,
    pub(crate) archive_identity: Digest,
}

impl ArchivePublication {
    pub fn receipt(&self) -> &LifecycleReceipt {
        &self.receipt
    }

    pub fn prepare_outcome_delivery(
        &self,
        root: &Path,
        language: &str,
    ) -> Result<cockpit_protocol::OutcomeDelivery, ObserverError> {
        outcome_render::prepare_archive_outcome_delivery_bound(
            root,
            &self.receipt.work_item_id,
            language,
            Some(&self.archive_identity),
        )
    }
}

pub fn archive_publication_with_caller(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<ArchivePublication, ObserverError> {
    archive_work_item_internal(root, work_item_id, Some(runtime), None, caller)
}

pub fn archive_historical_publication_with_runtime(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<ArchivePublication, ObserverError> {
    archive_work_item_internal(root, work_item_id, None, Some(runtime), None)
}
