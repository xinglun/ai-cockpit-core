macro_rules! selected_lineage_record_route {
    ($canonical_exists:expr, $canonical_exact:expr) => {{
        let exists = $canonical_exists;
        let exact = $canonical_exact;
        (!exists, exists && exact)
    }};
}

pub(crate) use selected_lineage_record_route;
