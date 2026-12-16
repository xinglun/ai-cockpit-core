macro_rules! may_publish_probe_outcome {
    ($bound:expr, $valid_subject:expr, $has_evidence:expr, $conflicts:expr) => {
        $bound && $valid_subject && $has_evidence && !$conflicts
    };
}
pub(crate) use may_publish_probe_outcome;
