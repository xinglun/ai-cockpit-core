pub(crate) fn strictly_ordered_gate_ids<'a>(ids: impl Iterator<Item = &'a str>) -> bool {
    ids.is_sorted_by(|previous, current| previous < current)
}
