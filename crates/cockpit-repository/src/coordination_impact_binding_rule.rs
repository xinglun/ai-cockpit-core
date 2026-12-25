macro_rules! may_record_bound_impact {
    ($event:expr, $registration:expr => $observed:expr, $equal:expr,
     $source:ident, $digests:ident => $empty:expr, $matches:expr) => {{
        let $source = $event;
        let registration = $registration;
        let $digests = $observed;
        ($equal)(&$source.work_item_id, &registration.work_item_id)
            && ($equal)(&$source.repository_id, &registration.repository_id)
            && $source.generation == registration.generation
            && ($empty || $matches)
    }};
    ($event:expr, $registration:expr => $observed:expr) => {
        may_record_bound_impact!(
            $event, $registration => $observed, PartialEq::eq,
            source, digests => source.evidence_digests.is_empty(), &source.evidence_digests == digests
        )
    };
}

pub(super) use may_record_bound_impact;
