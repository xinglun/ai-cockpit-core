macro_rules! hold_historical_material_finalization {
    ($archived:expr, $closed:expr, $unsupported:expr) => {
        $archived && !$closed && $unsupported
    };
}

pub(super) use hold_historical_material_finalization;
