macro_rules! ordinary_archive_required_keys_present {
    ($keys:expr, $object:expr) => {
        ordinary_archive_required_keys_present!($keys, $object, |keys: &[&str],
                                                                 object: &serde_json::Map<
            String,
            serde_json::Value,
        >| keys
            .iter()
            .all(|key| object.contains_key(*key)))
    };
    ($keys:expr, $object:expr, $all_present:expr) => {
        ($all_present)($keys, $object)
    };
}
pub(super) use ordinary_archive_required_keys_present;

macro_rules! ordinary_archive_manifest_shape {
    ($complete_base:expr, $object_len:expr, $base_len:expr, $has_authority:expr, $origin:expr, $expected_version:expr $(,)?) => {{
        let object_len = $object_len;
        let base_len = $base_len;
        let has_authority = $has_authority;
        let origin = $origin;
        if object_len < base_len {
            false
        } else {
            let extras = object_len - base_len;
            if has_authority && extras == 0 {
                false
            } else {
                let extras = if has_authority { extras - 1 } else { extras };
                (!has_authority || origin.is_some()) && ordinary_archive_manifest_shape!(
                    $complete_base, extras, origin.is_some(),
                    matches!(origin, Some(Some(version)) if version == $expected_version)
                )
            }
        }
    }};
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

#[cfg(test)]
mod tests {
    #[test]
    fn archive_shape_rejects_impossible_known_key_cardinality() {
        assert!(!ordinary_archive_manifest_shape!(
            true,
            12usize,
            13usize,
            false,
            None::<Option<u64>>,
            1u64
        ));
        assert!(ordinary_archive_manifest_shape!(
            true,
            13usize,
            13usize,
            false,
            None::<Option<u64>>,
            1u64
        ));
        assert!(ordinary_archive_manifest_shape!(
            true,
            14usize,
            13usize,
            false,
            Some(Some(1u64)),
            1u64
        ));
        assert!(ordinary_archive_manifest_shape!(
            true,
            15usize,
            13usize,
            true,
            Some(Some(1u64)),
            1u64
        ));
    }
}
