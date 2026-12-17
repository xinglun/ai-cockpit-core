#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerificationPlatform {
    Linux,
    Windows,
    Macos,
}

impl VerificationPlatform {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "linux" => Some(Self::Linux),
            "windows" => Some(Self::Windows),
            "macos" => Some(Self::Macos),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::Macos => "macos",
        }
    }
}

#[derive(Clone, Copy)]
pub struct VerificationCase {
    pub id: &'static str,
    pub platform: VerificationPlatform,
    pub package: &'static str,
    pub target: VerificationTarget,
    pub exact: &'static str,
}

#[derive(Clone, Copy)]
pub enum VerificationTarget {
    Library,
    Binary(&'static str),
    Integration(&'static str),
}

impl VerificationCase {
    pub fn cargo_arguments(self) -> Vec<String> {
        let mut args = ["test", "--locked", "--offline", "-j1", "-p", self.package]
            .map(str::to_owned)
            .to_vec();
        match self.target {
            VerificationTarget::Library => args.push("--lib".into()),
            VerificationTarget::Binary(name) => args.extend(["--bin".into(), name.into()]),
            VerificationTarget::Integration(name) => args.extend(["--test".into(), name.into()]),
        }
        args.extend(["--", "--exact", "--test-threads=1", self.exact].map(str::to_owned));
        args
    }

    pub fn suite_label(self) -> String {
        match self.target {
            VerificationTarget::Library => "unittests src/lib.rs".into(),
            VerificationTarget::Binary(name) => format!("unittests src/bin/{name}.rs"),
            VerificationTarget::Integration(name) => format!("tests/{name}.rs"),
        }
    }
}
use VerificationPlatform::{Linux, Macos, Windows};
use VerificationTarget::{Binary, Integration, Library};

pub const VERIFICATION_CASES: &[VerificationCase] = &[
    VerificationCase {
        id: "linux-cross-wi",
        platform: Linux,
        package: "cockpit-cli",
        target: Integration("cross_wi_candidate_preflight"),
        exact: "cross_wi_candidate_preflight_runs_registered_conformance_with_current_runtime",
    },
    VerificationCase {
        id: "windows-native-capacity",
        platform: Windows,
        package: "cockpit-repository",
        target: Library,
        exact: "governance::runtime::qualified_local::capacity_native_tests::fresh_authorized_children_share_a_real_capacity_send_after_real_bootstrap",
    },
    VerificationCase {
        id: "windows-mixed-summary-cut",
        platform: Windows,
        package: "cockpit-repository",
        target: Library,
        exact: "governance_controls::mixed_governance_publication::tests::mixed_governance_cut_requires_the_expected_marker_contents",
    },
    VerificationCase {
        id: "windows-mixed-checkpoint",
        platform: Windows,
        package: "cockpit-repository",
        target: Library,
        exact: "governance_controls::mixed_governance_publication::tests::mixed_governance_exact_request_resumes_at_each_real_process_cut",
    },
    VerificationCase {
        id: "macos-cache-native",
        platform: Macos,
        package: "cockpit-cli",
        target: Integration("local_cache_closeout"),
        exact: "cache_closeout::darwin::tests::mismatched_architecture_and_changed_native_image_are_held",
    },
    VerificationCase {
        id: "macos-child-rss",
        platform: Macos,
        package: "cockpit-verification",
        target: Binary("cockpit-runtime-benchmark"),
        exact: "direct_child_memory::tests::serial_peak_memory_binds_to_the_single_actual_child",
    },
    VerificationCase {
        id: "release-windows-zip",
        platform: Windows,
        package: "cockpit-release",
        target: Integration("archive"),
        exact: "windows_zip_has_stable_exact_members",
    },
    VerificationCase {
        id: "release-macos-formula",
        platform: Macos,
        package: "cockpit-release",
        target: Integration("formula"),
        exact: "schema_two_formula_binds_each_macos_architecture_to_its_own_archive_and_digest",
    },
    VerificationCase {
        id: "release-linux-source-archive",
        platform: Linux,
        package: "cockpit-release",
        target: Integration("source_archive_policy"),
        exact: "source_archive_policy_keeps_required_source_and_excludes_root_generated_content",
    },
    VerificationCase {
        id: "release-linux-predecessor",
        platform: Linux,
        package: "cockpit-release",
        target: Integration("published_predecessor"),
        exact: "formal_routes_reject_stale_explicit_predecessors_and_keep_first_release_distinct",
    },
];
pub const VERIFY_CASE_GUARD: &str = "github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main' && github.actor == github.repository_owner && github.triggering_actor == github.repository_owner && contains(fromJSON('[\"linux\",\"windows\",\"macos\"]'), inputs.platform)";
pub const VERIFY_CASE_RUNNER: &str = "${{ inputs.platform == 'linux' && 'ubuntu-24.04' || inputs.platform == 'windows' && 'windows-2025' || inputs.platform == 'macos' && 'macos-15' || 'invalid-verification-platform' }}";
