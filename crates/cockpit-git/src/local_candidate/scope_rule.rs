macro_rules! candidate_source_path_allowed {
    ($rule_only:expr, $managed:expr, $exact_rule_path:expr) => {
        if $rule_only {
            $exact_rule_path
        } else {
            !$managed
        }
    };
}
pub(super) use candidate_source_path_allowed;

macro_rules! managed_ai_path {
    ($path:expr) => {{
        let path = $path;
        path.len() >= 3
            && path[0] == b'.'
            && path[1] == b'a'
            && path[2] == b'i'
            && (path.len() == 3 || path[3] == b'/')
    }};
}
pub(crate) use managed_ai_path;

macro_rules! configured_rule_path_bytes {
    () => {
        &[
            b'.', b'a', b'i', b'/', b'g', b'o', b'v', b'e', b'r', b'n', b'a', b'n', b'c', b'e',
            b'/', b'r', b'u', b'l', b'e', b's', b'.', b't', b'o', b'm', b'l',
        ]
    };
}
pub(super) use configured_rule_path_bytes;

macro_rules! exact_configured_rule_path {
    ($path:expr) => {{
        let path = $path;
        let expected = configured_rule_path_bytes!();
        path.len() == expected.len()
            && path[0] == expected[0]
            && path[1] == expected[1]
            && path[2] == expected[2]
            && path[3] == expected[3]
            && path[4] == expected[4]
            && path[5] == expected[5]
            && path[6] == expected[6]
            && path[7] == expected[7]
            && path[8] == expected[8]
            && path[9] == expected[9]
            && path[10] == expected[10]
            && path[11] == expected[11]
            && path[12] == expected[12]
            && path[13] == expected[13]
            && path[14] == expected[14]
            && path[15] == expected[15]
            && path[16] == expected[16]
            && path[17] == expected[17]
            && path[18] == expected[18]
            && path[19] == expected[19]
            && path[20] == expected[20]
            && path[21] == expected[21]
            && path[22] == expected[22]
            && path[23] == expected[23]
            && path[24] == expected[24]
    }};
}
pub(super) use exact_configured_rule_path;

macro_rules! candidate_source_path_allowed_typed {
    ($boundary:expr, $path:expr) => {
        match $boundary {
            CandidateBoundary::OrdinaryMaterial => {
                candidate_source_path_allowed!(false, managed_ai_path!($path), false)
            }
            CandidateBoundary::ConfiguredProjectRule => {
                candidate_source_path_allowed!(true, false, exact_configured_rule_path!($path))
            }
        }
    };
}
pub(super) use candidate_source_path_allowed_typed;

#[cfg(test)]
mod tests {
    use super::super::CandidateBoundary;

    #[test]
    fn actual_candidate_boundary_classifies_exact_managed_and_configured_paths() {
        for (path, managed, configured) in [
            (".ai", true, false),
            (".ai/", true, false),
            (".ai/config", true, false),
            (".ai-other", false, false),
            ("src/.ai/config", false, false),
            (".ai/governance/rules.toml", true, true),
            (".ai/governance/rules.toml/", true, false),
            (".ai/governance/RULES.toml", true, false),
            ("", false, false),
        ] {
            assert_eq!(super::super::is_ai_path(path.as_bytes()), managed);
            assert_eq!(CandidateBoundary::OrdinaryMaterial.accepts(path), !managed);
            assert_eq!(
                CandidateBoundary::ConfiguredProjectRule.accepts(path),
                configured
            );
        }
    }
}
