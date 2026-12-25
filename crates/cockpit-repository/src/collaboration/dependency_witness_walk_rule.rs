macro_rules! dependency_reverse_parent_slot {
    ($parent:expr) => {
        Some($parent)
    };
}
macro_rules! dependency_reverse_parent_at {
    ($parents:expr, $index:expr) => {
        $parents[$index]
    };
}
pub(crate) use dependency_reverse_parent_at;
pub(crate) use dependency_reverse_parent_slot;

macro_rules! dependency_witness_walk {
    (
        $wrapper:ident, $witness:ident, $current:ident, $anchor:ident,
        $ids:ident, $parents:ident, $measure:expr, [$($invariant:tt)*],
        [$($before_push:tt)*], [$($before_close:tt)*]
    ) => {
        $wrapper! {{
            while $current != $anchor $($invariant)* {
                $measure;
                $($before_push)*
                push_witness_node(&mut $witness, $ids, $current);
                $current = witness_parent($parents, $current);
            }
            $($before_close)*
            push_witness_node(&mut $witness, $ids, $anchor);
        }}
    };
}
pub(crate) use dependency_witness_walk;
