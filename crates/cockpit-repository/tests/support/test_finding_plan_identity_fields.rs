macro_rules! exact_plan_fields {
    ($eq:ident, $a:ident, $b:ident) => {{
        $eq!($a.schema_version, $b.schema_version)
            && $eq!($a.repository_id, $b.repository_id)
            && $eq!($a.work_item_id, $b.work_item_id)
            && $eq!($a.contract_digest, $b.contract_digest)
            && $eq!($a.base_revision, $b.base_revision)
            && $eq!($a.candidate_head, $b.candidate_head)
            && $eq!($a.source_digest, $b.source_digest)
            && $eq!($a.diff_digest, $b.diff_digest)
            && $eq!($a.scanner_digest, $b.scanner_digest)
            && $eq!($a.findings, $b.findings)
            && $eq!($a.ineligible_paths, $b.ineligible_paths)
    }};
}
pub(crate) use exact_plan_fields;
