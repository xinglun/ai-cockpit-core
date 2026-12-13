macro_rules! observe_evidence_record {
    ($in_namespace:expr, $canonical_components:expr) => {
        $in_namespace && $canonical_components
    };
}

pub(crate) use observe_evidence_record;
