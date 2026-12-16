use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlatformSelection {
    pub windows_boundaries: bool,
    pub windows_repository_library: bool,
    pub mac_workspace: bool,
    pub linux_sbom_smoke: bool,
    pub v1_behavioral_oracle: bool,
    pub full: bool,
}

const WINDOWS_BOUNDARIES: u8 = 1;
const WINDOWS_REPOSITORY_LIBRARY: u8 = 2;
const MAC_WORKSPACE: u8 = 4;
const LINUX_SBOM_SMOKE: u8 = 8;
const V1_BEHAVIORAL_ORACLE: u8 = 16;

impl PlatformSelection {
    fn from_mask(event: &str, mask: u8, full: bool) -> Self {
        let pull_request = event == "pull_request";
        Self {
            windows_boundaries: mask & WINDOWS_BOUNDARIES != 0,
            windows_repository_library: mask & WINDOWS_REPOSITORY_LIBRARY != 0,
            mac_workspace: pull_request && mask & MAC_WORKSPACE != 0,
            linux_sbom_smoke: pull_request && mask & LINUX_SBOM_SMOKE != 0,
            v1_behavioral_oracle: mask & V1_BEHAVIORAL_ORACLE != 0,
            full,
        }
    }
}

fn reviewed_platform_inputs(path: &str) -> Option<u8> {
    match path {
        "README.md" | "README.ja.md" | "README.zh-CN.md" => Some(0),
        "crates/cockpit-repository/src/test_windows_junction.rs" => {
            Some(WINDOWS_REPOSITORY_LIBRARY)
        }
        "crates/cockpit-verification/src/composition/macos_observation_path_tests.rs"
        | "crates/cockpit-cli/tests/native_local_gate_dispatch.rs"
        | "crates/cockpit-cli/tests/native_local_gate_dispatch/historical_and_route_parity.rs"
        | "crates/cockpit-cli/tests/support/native_local_gate_process.rs" => Some(MAC_WORKSPACE),
        "crates/cockpit-release/tests/archive.rs" => Some(WINDOWS_BOUNDARIES | MAC_WORKSPACE),
        "crates/cockpit-release/src/sbom.rs" => {
            Some(WINDOWS_BOUNDARIES | MAC_WORKSPACE | LINUX_SBOM_SMOKE)
        }
        "crates/cockpit-core/tests/conformance.rs" => Some(MAC_WORKSPACE | V1_BEHAVIORAL_ORACLE),
        _ => None,
    }
}

pub fn select_platform_suites(
    event: &str,
    verified_ordinary_changes: Option<&[(&str, &str)]>,
) -> PlatformSelection {
    let full = || PlatformSelection::from_mask(event, u8::MAX, true);
    if !matches!(event, "pull_request" | "push") {
        return full();
    }
    let Some(changes) = verified_ordinary_changes else {
        return full();
    };
    let mut paths = BTreeSet::new();
    let mut mask = 0;
    for (kind, path) in changes {
        if *kind != "modified" || !paths.insert(*path) {
            return full();
        }
        let Some(reviewed) = reviewed_platform_inputs(path) else {
            return full();
        };
        mask |= reviewed;
    }
    PlatformSelection::from_mask(event, mask, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected(event: &str, path: &str) -> PlatformSelection {
        select_platform_suites(event, Some(&[("modified", path)]))
    }

    #[test]
    fn proven_platform_fanout_selects_only_reviewed_suites() {
        let neutral = selected("pull_request", "README.md");
        assert_eq!(
            neutral,
            PlatformSelection::from_mask("pull_request", 0, false)
        );
        let windows = "crates/cockpit-repository/src/test_windows_junction.rs";
        let mac = "crates/cockpit-verification/src/composition/macos_observation_path_tests.rs";
        assert_eq!(
            selected("pull_request", windows),
            PlatformSelection {
                windows_repository_library: true,
                ..neutral
            }
        );
        assert_eq!(
            selected("pull_request", mac),
            PlatformSelection {
                mac_workspace: true,
                ..neutral
            }
        );
        assert_eq!(
            select_platform_suites(
                "pull_request",
                Some(&[("modified", windows), ("modified", mac),])
            ),
            PlatformSelection {
                windows_repository_library: true,
                mac_workspace: true,
                ..neutral
            }
        );
        assert_eq!(
            selected("pull_request", "crates/cockpit-release/src/sbom.rs"),
            PlatformSelection {
                windows_boundaries: true,
                mac_workspace: true,
                linux_sbom_smoke: true,
                ..neutral
            }
        );
        assert_eq!(
            selected("pull_request", "crates/cockpit-core/tests/conformance.rs"),
            PlatformSelection {
                mac_workspace: true,
                v1_behavioral_oracle: true,
                ..neutral
            }
        );
        assert_eq!(selected("push", mac), neutral);
    }

    #[test]
    fn unix_development_tests_select_mac_only_from_native_platform_matrix() {
        for path in [
            "crates/cockpit-cli/tests/native_local_gate_dispatch.rs",
            "crates/cockpit-cli/tests/native_local_gate_dispatch/historical_and_route_parity.rs",
            "crates/cockpit-cli/tests/support/native_local_gate_process.rs",
        ] {
            assert_eq!(
                selected("pull_request", path),
                PlatformSelection::from_mask("pull_request", MAC_WORKSPACE, false)
            );
        }
        assert!(
            selected(
                "pull_request",
                "crates/cockpit-cli/src/development_impact.rs"
            )
            .full
        );
    }

    #[test]
    fn confirmed_empty_development_diff_selects_no_platform_suite() {
        for event in ["pull_request", "push"] {
            assert_eq!(
                select_platform_suites(event, Some(&[])),
                PlatformSelection::from_mask(event, 0, false)
            );
        }
    }

    #[test]
    fn unsafe_or_insufficient_evidence_falls_back_to_full_eligible_fanout() {
        let full = select_platform_suites("pull_request", None);
        assert_eq!(
            full,
            PlatformSelection {
                windows_boundaries: true,
                windows_repository_library: true,
                mac_workspace: true,
                linux_sbom_smoke: true,
                v1_behavioral_oracle: true,
                full: true,
            }
        );
        for untrusted in [
            vec![("modified", "README.md"), ("modified", "unreviewed.rs")],
            vec![("modified", "README.md"), ("modified", "README.md")],
            vec![("added", "README.md")],
            vec![("deleted", "README.md")],
            vec![("renamed", "README.md")],
            vec![("modified", "./README.md")],
            vec![("modified", "readme.md")],
            vec![("modified", ".github/workflows/ci.yml")],
            vec![("modified", "Cargo.lock")],
            vec![(
                "modified",
                "tests/ci/gate-plan-artifact/src/platform_impact.rs",
            )],
        ] {
            assert_eq!(
                select_platform_suites("pull_request", Some(&untrusted)),
                full
            );
        }
        assert_eq!(
            select_platform_suites("workflow_dispatch", Some(&[("modified", "README.md")])),
            PlatformSelection::from_mask("workflow_dispatch", u8::MAX, true)
        );
        assert_eq!(
            select_platform_suites("push", None),
            PlatformSelection {
                mac_workspace: false,
                linux_sbom_smoke: false,
                ..full
            }
        );
    }
}
