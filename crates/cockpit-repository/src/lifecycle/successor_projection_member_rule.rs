macro_rules! successor_projection_member_route {
    ($current:expr, $projected:expr, $observed_before:expr, $expected_before:expr,
        $current_value:ident, $projected_value:ident => $bytes_equal:expr,
        $observed_digest:ident, $expected_digest:ident => $digests_equal:expr) => {{
        let $current_value = $current;
        let $projected_value = $projected;
        let already_applied = $bytes_equal;
        (
            already_applied,
            !already_applied && {
                let $observed_digest = $observed_before;
                let $expected_digest = $expected_before;
                $digests_equal
            },
        )
    }};
    ($current:expr, $projected:expr, $observed_before:expr, $expected_before:expr) => {
        successor_projection_member_route!(
            $current, $projected, $observed_before, &$expected_before,
            current, projected => current == Some(projected),
            observed, expected => &observed == expected
        )
    };
}

pub(crate) use successor_projection_member_route;

#[cfg(test)]
mod tests {
    use super::super::{SuccessorMember, successor_member_state};
    use cockpit_core::Digest;
    use std::fs;

    #[test]
    fn successor_member_uses_exact_raw_bytes_and_observed_digest() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().canonicalize().unwrap().join("member.json");
        let projected = b"{\"key\":1}";
        let observed = b"{\"key\": 1}";
        let different = b"{\"key\":2}";
        let mut member = SuccessorMember {
            before: None,
            after: serde_json::json!({"key": 1}),
        };
        assert!(!successor_member_state(&path, &member, projected).unwrap());
        fs::write(&path, projected).unwrap();
        assert!(successor_member_state(&path, &member, projected).unwrap());
        fs::write(&path, observed).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(observed).unwrap(),
            member.after
        );
        member.before = Some(Digest::sha256_bytes(projected));
        let error = successor_member_state(&path, &member, projected).unwrap_err();
        assert!(error.to_string().contains("successor_projection_conflict"));
        assert_eq!(fs::read(&path).unwrap(), observed);
        member.before = Some(Digest::sha256_bytes(observed));
        assert!(!successor_member_state(&path, &member, projected).unwrap());
        fs::write(&path, different).unwrap();
        let error = successor_member_state(&path, &member, projected).unwrap_err();
        assert!(error.to_string().contains("successor_projection_conflict"));
        assert_eq!(fs::read(&path).unwrap(), different);
    }
}
