macro_rules! visible_cache_receipt_id {
    ($reused:expr, $binding_current:expr, $persisted:expr) => {
        ($reused) || (($binding_current) && ($persisted))
    };
}

pub(super) use visible_cache_receipt_id;
