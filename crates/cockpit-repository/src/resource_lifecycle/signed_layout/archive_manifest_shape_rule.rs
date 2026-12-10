macro_rules! ordinary_archive_manifest_shape {
    ($complete_base:expr, $extras:expr, $origin_present:expr, $exact_origin:expr) => {
        $complete_base
            && match ($extras, $origin_present) {
                (0, false) => true,
                (1, true) => $exact_origin,
                _ => false,
            }
    };
}

macro_rules! ordinary_archive_contract_policy {
    ($exact_supported_shape:expr, $unprotected_contract:expr) => {
        $exact_supported_shape && $unprotected_contract
    };
}

pub(super) use {ordinary_archive_contract_policy, ordinary_archive_manifest_shape};
