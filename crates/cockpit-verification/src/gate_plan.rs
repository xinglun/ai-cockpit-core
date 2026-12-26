use cockpit_core::Digest;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use thiserror::Error;

mod manifest_order;
use manifest_order::strictly_ordered_gate_ids;
mod receipt_digest_rule;
use receipt_digest_rule::{gate_plan_exact_eq, validate_gate_plan_receipt_digest};

pub const GATE_PLAN_SCHEMA_VERSION: u32 = 1;
pub use crate::gate_wire_schema::{
    IMPACT_GATE_MANIFEST_SCHEMA_VERSION, IMPACT_GATE_PLAN_SCHEMA_VERSION,
};
pub const GATE_PLAN_FAILURE_EXIT_CODE: i32 = 2;
pub const PROFILES: [&str; 3] = ["light", "standard", "strict"];
pub const STAGES: [&str; 5] = ["task", "pre_ci", "pull_request", "merge", "release"];
pub const GATE_EVIDENCE_CAPTURE_LIMIT: u64 = 64 * 1024 * 1024;

pub fn read_bounded_gate_evidence(reader: impl std::io::Read) -> std::io::Result<Vec<u8>> {
    use std::io::Read;

    let mut bytes = Vec::new();
    reader
        .take(GATE_EVIDENCE_CAPTURE_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > GATE_EVIDENCE_CAPTURE_LIMIT {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "hosted evidence exceeds capture budget",
        ));
    }
    Ok(bytes)
}

#[cfg(unix)]
pub fn read_hosted_evidence(
    root: &std::path::Path,
    relative: &std::path::Path,
) -> std::io::Result<Vec<u8>> {
    use std::ffi::CString;
    use std::io::{Error, ErrorKind};
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Component;
    let invalid = || Error::new(ErrorKind::InvalidInput, "unsafe hosted evidence path");
    let components = relative
        .components()
        .map(|part| match part {
            Component::Normal(name) => Ok(name),
            _ => Err(invalid()),
        })
        .collect::<std::io::Result<Vec<_>>>()?;
    if components.is_empty() {
        return Err(invalid());
    }
    let root_name = CString::new(root.as_os_str().as_bytes()).map_err(|_| invalid())?;
    let descriptor = unsafe {
        libc::open(
            root_name.as_ptr(),
            libc::O_RDONLY | libc::O_CLOEXEC | libc::O_DIRECTORY | libc::O_NOFOLLOW,
        )
    };
    if descriptor < 0 {
        return Err(Error::last_os_error());
    }
    let mut parent = unsafe { std::fs::File::from_raw_fd(descriptor) };
    for (index, component) in components.iter().enumerate() {
        let name = CString::new(component.as_bytes()).map_err(|_| invalid())?;
        let final_component = index + 1 == components.len();
        let flags = libc::O_RDONLY
            | libc::O_CLOEXEC
            | libc::O_NOFOLLOW
            | libc::O_NONBLOCK
            | if final_component {
                0
            } else {
                libc::O_DIRECTORY
            };
        let child = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
        if child < 0 {
            return Err(Error::last_os_error());
        }
        let file = unsafe { std::fs::File::from_raw_fd(child) };
        let metadata = file.metadata()?;
        if final_component {
            if !metadata.is_file() {
                return Err(invalid());
            }
            return read_bounded_gate_evidence(file);
        }
        if !metadata.is_dir() {
            return Err(invalid());
        }
        parent = file;
    }
    Err(invalid())
}

#[cfg(windows)]
pub fn read_hosted_evidence(
    root: &std::path::Path,
    relative: &std::path::Path,
) -> std::io::Result<Vec<u8>> {
    use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
    use cap_std::fs::{Dir, OpenOptions};
    use std::io::{Error, ErrorKind};
    use std::os::windows::fs::MetadataExt;
    use std::path::{Component, Path};
    const REPARSE_POINT: u32 = 0x400;
    let invalid = || Error::new(ErrorKind::InvalidInput, "unsafe hosted evidence path");
    let mut components = relative.components().peekable();
    if components.peek().is_none() || components.clone().any(|part| {
        !matches!(part, Component::Normal(name) if name.to_str().is_some_and(|name| !name.contains(':')))
    }) {
        return Err(invalid());
    }
    let mut directory = match (root.parent(), root.file_name()) {
        (Some(parent), Some(name)) => Dir::open_ambient_dir(
            if parent.as_os_str().is_empty() {
                Path::new(".")
            } else {
                parent
            },
            cap_std::ambient_authority(),
        )?
        .open_dir_nofollow(name)?,
        _ => Dir::open_ambient_dir(root, cap_std::ambient_authority())?,
    };
    let checked_directory = |directory: &Dir| -> std::io::Result<()> {
        let metadata = directory.try_clone()?.into_std_file().metadata()?;
        if !metadata.is_dir() || metadata.file_attributes() & REPARSE_POINT != 0 {
            return Err(invalid());
        }
        Ok(())
    };
    checked_directory(&directory)?;
    while let Some(Component::Normal(name)) = components.next() {
        if components.peek().is_some() {
            directory = directory.open_dir_nofollow(name)?;
            checked_directory(&directory)?;
        } else {
            let mut options = OpenOptions::new();
            options.read(true).follow(FollowSymlinks::No);
            let file = directory.open_with(name, &options)?.into_std();
            let metadata = file.metadata()?;
            if !metadata.is_file() || metadata.file_attributes() & REPARSE_POINT != 0 {
                return Err(invalid());
            }
            return read_bounded_gate_evidence(file);
        }
    }
    Err(invalid())
}

#[cfg(not(any(unix, windows)))]
pub fn read_hosted_evidence(
    _root: &std::path::Path,
    _relative: &std::path::Path,
) -> std::io::Result<Vec<u8>> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "hosted evidence validation requires Unix no-follow descriptors",
    ))
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GateManifest {
    pub gates: Vec<GateDefinition>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pre_push_regressions: Vec<PrePushRegression>,
    #[serde(default, skip_serializing_if = "ProfilePatterns::is_empty")]
    pub path_profiles: ProfilePatterns,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profile_order: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub release_owned_patterns: Vec<String>,
    pub schema_version: u32,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub stage_floors: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub unknown_profile: String,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PrePushRegression {
    pub id: String,
    pub package: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_platform: Option<NativeEvidencePlatform>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_target: Option<NativeEvidenceTarget>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub test_target: String,
    #[serde(default, skip_serializing_if = "PrePushTargetKind::is_integration")]
    pub target_kind: PrePushTargetKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exact_tests: Vec<String>,
    pub reason: String,
    pub impact_inputs: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PrePushTargetKind {
    #[default]
    IntegrationTest,
    Binary,
    NativeGovernanceEventMetadata,
    Library,
}

impl PrePushTargetKind {
    const fn is_integration(&self) -> bool {
        matches!(self, Self::IntegrationTest)
    }

    const fn flag(self) -> &'static str {
        match self {
            Self::IntegrationTest | Self::NativeGovernanceEventMetadata => "--test",
            Self::Binary => "--bin",
            Self::Library => "--lib",
        }
    }
}

impl PrePushRegression {
    pub fn can_execute_on(&self, host: NativeExecutionHost) -> bool {
        self.native_platform
            .is_none_or(|platform| platform.as_os() == host.os())
            && self
                .native_target
                .is_none_or(|target| host.target() == Some(target))
    }

    pub fn required_native_label(&self) -> Option<&'static str> {
        self.native_target
            .map(NativeEvidenceTarget::as_triple)
            .or_else(|| self.native_platform.map(NativeEvidencePlatform::as_os))
    }

    pub fn matches_impact_input(&self, path: &str) -> bool {
        self.impact_inputs
            .iter()
            .any(|input| wildcard_match(input, path))
    }

    pub fn named_test_target(&self) -> Option<&str> {
        (self.target_kind != PrePushTargetKind::Library).then_some(self.test_target.as_str())
    }

    pub fn arguments(&self) -> Vec<String> {
        if self.target_kind == PrePushTargetKind::NativeGovernanceEventMetadata {
            return [
                "test",
                "--locked",
                "--offline",
                "--quiet",
                "-p",
                "cockpit-cli",
                "--test",
                "governance_integrity_fixture_tool",
                "--",
                "--native-event-metadata-regression",
            ]
            .into_iter()
            .map(str::to_owned)
            .collect();
        }
        let mut arguments = [
            "test",
            "--locked",
            "-p",
            &self.package,
            self.target_kind.flag(),
        ]
        .into_iter()
        .map(str::to_owned)
        .collect::<Vec<_>>();
        if let Some(target) = self.named_test_target() {
            arguments.push(target.into());
        }
        if let Some(path) = &self.manifest_path {
            arguments.extend(["--manifest-path".into(), path.clone()]);
        }
        if !self.exact_tests.is_empty() {
            arguments.extend(["--".into(), "--exact".into()]);
            arguments.extend(self.exact_tests.iter().cloned());
        }
        arguments
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProfilePatterns {
    pub light: Vec<String>,
    pub standard: Vec<String>,
    pub strict: Vec<String>,
}

impl ProfilePatterns {
    fn is_empty(&self) -> bool {
        self.light.is_empty() && self.standard.is_empty() && self.strict.is_empty()
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GateDefinition {
    pub category: String,
    pub command: Vec<String>,
    #[serde(default)]
    pub covers: Option<Vec<String>>,
    #[serde(default)]
    pub depends_on: Vec<String>,
    pub id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub minimum_profile: String,
    #[serde(default)]
    pub impact_inputs: Option<Vec<String>>,
    #[serde(default)]
    pub impact_always: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub native_evidence: Vec<NativeEvidenceRequirement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_preflight: Option<CandidatePreflightKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub responsibility: Option<crate::guardrail::Responsibility>,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CandidatePreflightKind {
    Command,
    Behavior,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeEvidencePlatform {
    Linux,
    Macos,
    Windows,
}

impl NativeEvidencePlatform {
    pub const fn as_os(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Macos => "macos",
            Self::Windows => "windows",
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub enum NativeEvidenceTarget {
    #[serde(rename = "x86_64-unknown-linux-gnu")]
    LinuxX86_64Gnu,
}

impl NativeEvidenceTarget {
    pub const fn as_triple(self) -> &'static str {
        match self {
            Self::LinuxX86_64Gnu => "x86_64-unknown-linux-gnu",
        }
    }

    pub const fn platform(self) -> NativeEvidencePlatform {
        match self {
            Self::LinuxX86_64Gnu => NativeEvidencePlatform::Linux,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeExecutionHost {
    os: &'static str,
    target: Option<NativeEvidenceTarget>,
}

impl NativeExecutionHost {
    pub fn current() -> Self {
        Self::from_target_facts(
            std::env::consts::OS,
            std::env::consts::ARCH,
            cfg!(target_env = "gnu"),
        )
    }

    pub fn from_target_facts(os: &'static str, arch: &str, gnu: bool) -> Self {
        Self {
            os,
            target: (os == "linux" && arch == "x86_64" && gnu)
                .then_some(NativeEvidenceTarget::LinuxX86_64Gnu),
        }
    }

    pub const fn os(self) -> &'static str {
        self.os
    }

    pub const fn target(self) -> Option<NativeEvidenceTarget> {
        self.target
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeEvidenceRequirement {
    pub platform: NativeEvidencePlatform,
    pub reason: String,
}

pub const REPOSITORY_PRECHECK_COMMAND: [&str; 9] = [
    "cargo",
    "run",
    "--locked",
    "--offline",
    "--quiet",
    "--manifest-path",
    "tests/ci/repository-prechecks/Cargo.toml",
    "--",
    "registered-repository-prechecks",
];

pub const WORKSPACE_CLIPPY_ID: &str = "workspace_clippy";
const WORKSPACE_CLIPPY_COMMAND: [&str; 9] = [
    "cargo",
    "clippy",
    "--locked",
    "--workspace",
    "--all-targets",
    "--all-features",
    "--",
    "-D",
    "warnings",
];

pub const SOURCE_GOVERNANCE_GATE_ID: &str = "docs_governance_integrity";
pub const SOURCE_GOVERNANCE_RUNTIME_COMMAND: &str = "__governance-integrity-source-only";
pub const SOURCE_GOVERNANCE_REPORT: &str = "target/governance-integrity-report.json";
pub const SOURCE_GOVERNANCE_GATE_COMMAND: [&str; 6] = [
    "ai-cockpit",
    SOURCE_GOVERNANCE_RUNTIME_COMMAND,
    "--repo",
    ".",
    "--report",
    SOURCE_GOVERNANCE_REPORT,
];

pub const WORKSPACE_FORMAT_ID: &str = "workspace_format";
pub const WORKSPACE_FORMAT_COMMAND: [&str; 5] = ["cargo", "fmt", "--all", "--", "--check"];

pub const MANIFEST_REGRESSION_ID: &str = "ci_manifest_regression";
pub const REGISTERED_REPOSITORY_GATE_MANIFEST: &[u8] =
    include_bytes!("../../../tests/ci/repository_gate_manifest.json");

pub fn is_registered_manifest_regression_command(command: &[String]) -> bool {
    static COMMAND: std::sync::OnceLock<Option<Vec<String>>> = std::sync::OnceLock::new();
    is_registered_command(&COMMAND, MANIFEST_REGRESSION_ID, command)
}

pub fn is_registered_workspace_format_command(command: &[String]) -> bool {
    static COMMAND: std::sync::OnceLock<Option<Vec<String>>> = std::sync::OnceLock::new();
    is_registered_command(&COMMAND, WORKSPACE_FORMAT_ID, command)
}

fn is_registered_command(
    cache: &std::sync::OnceLock<Option<Vec<String>>>,
    id: &str,
    command: &[String],
) -> bool {
    cache
        .get_or_init(|| {
            load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST)
                .ok()?
                .gates
                .into_iter()
                .find(|gate| gate.id == id)
                .map(|gate| gate.command)
        })
        .as_deref()
        .is_some_and(|registered| !registered.is_empty() && registered == command)
}

pub const REPOSITORY_PRECHECKS_REGRESSION_ID: &str = "ci_repository_prechecks_regression";
pub const REPOSITORY_PRECHECKS_REGRESSION_COMMAND: [&str; 12] = [
    "cargo",
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-cli",
    "--bin",
    "ai-cockpit",
    "--test",
    "repository_prechecks_regression",
    "--",
    "--test-threads=1",
];

pub const WORKFLOW_CONVERGENCE_ID: &str = "ci_workflow_convergence";
pub const WORKFLOW_CONVERGENCE_COMMAND: [&str; 13] = [
    "cargo",
    "run",
    "--locked",
    "--quiet",
    "-p",
    "cockpit-cli",
    "--bin",
    "ai-cockpit",
    "--",
    "__workflow-source-facts",
    "--repo",
    ".",
    "full-shared-convergence",
];

pub const RUNTIME_SHADOW_GATE_ID: &str = "ci_runtime_shadow_regression";
pub const INTERFACE_REFERENCE_GENERATION_GATE_ID: &str = "docs_interface_reference_generation";
pub const RUNTIME_SHADOW_POLICY_BIN: &str = "cockpit-runtime-shadow-policy";
pub const RUNTIME_SHADOW_GATE_COMMAND: [&str; 11] = [
    "cargo",
    "run",
    "--locked",
    "--offline",
    "--quiet",
    "-p",
    "cockpit-verification",
    "--bin",
    RUNTIME_SHADOW_POLICY_BIN,
    "--",
    ".",
];

pub const CANDIDATE_PREFLIGHT_REGRESSION_ID: &str = "release_candidate_preflight";
pub const CANDIDATE_PREFLIGHT_REGRESSION_COMMAND: [&str; 11] = [
    "cargo",
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-cli",
    "--test",
    "gate_plan",
    "--",
    "candidate_",
    "--test-threads=1",
];

pub const PENDING_PARITY_REGRESSION_ID: &str = "docs_pending_parity_registry_regression";
pub const PENDING_PARITY_REGRESSION_COMMAND: [&str; 11] = [
    "cargo",
    "test",
    "--locked",
    "--offline",
    "--quiet",
    "-p",
    "cockpit-cli",
    "--test",
    "governance_integrity_fixture_tool",
    "--",
    "--pending-parity-regression",
];

pub const QUALITY_ROUTE_REGRESSION_ID: &str = "ci_quality_route_regression";
pub const QUALITY_ROUTE_REGRESSION_PHASE: &str = "quality-route-regression";
pub const QUALITY_ROUTE_REGRESSION_COMMAND: [&str; 14] = [
    "cargo",
    "run",
    "--locked",
    "--offline",
    "--quiet",
    "-p",
    "cockpit-cli",
    "--bin",
    "ai-cockpit",
    "--",
    "__workflow-source-facts",
    "--repo",
    ".",
    QUALITY_ROUTE_REGRESSION_PHASE,
];

pub const WORK_ITEM_RESOLUTION_REGRESSION_ID: &str = "ci_work_item_resolution_regression";
pub const WORK_ITEM_RESOLUTION_REGRESSION_COMMAND: [&str; 10] = [
    "cargo",
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-cli",
    "--test",
    "resolve_work_item_regression",
    "--",
    "--test-threads=1",
];

pub const DOCUMENTATION_ACCEPTANCE_ID: &str = "docs_acceptance";
pub const DOCUMENTATION_ACCEPTANCE_COMMAND: [&str; 13] = [
    "cargo",
    "run",
    "--locked",
    "--offline",
    "--quiet",
    "-p",
    "cockpit-cli",
    "--bin",
    "ai-cockpit",
    "--",
    "__documentation-acceptance",
    "--promotion-receipt",
    "target/repository-gate-receipts/docs_closed_work_item_promotion.json",
];

pub const PROMOTION_REGRESSION_ID: &str = "docs_closed_work_item_promotion_regression";
const PROMOTION_REGRESSION_COMMAND: [&str; 13] = [
    "cargo",
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-repository",
    "--test",
    "promotion_document_cli",
    "--test",
    "promotion_evidence_input",
    "--",
    "--test-threads=1",
    "--nocapture",
];

pub const DOCUMENTATION_STATUS_REGRESSION_ID: &str = "docs_work_item_status_consistency";
const DOCUMENTATION_STATUS_REGRESSION_COMMAND: [&str; 14] = [
    "cargo",
    "test",
    "--locked",
    "--offline",
    "-p",
    "cockpit-cli",
    "-p",
    "cockpit-repository",
    "--test",
    "work_item_status_acceptance",
    "--test",
    "work_item_status_cli",
    "--",
    "--test-threads=1",
];

impl GateDefinition {
    pub fn matches_impact_input(&self, path: &str) -> bool {
        self.impact_inputs
            .as_ref()
            .is_some_and(|inputs| inputs.iter().any(|input| wildcard_match(input, path)))
    }

    pub fn candidate_deferral(&self) -> Option<&'static str> {
        let command = &self.command;
        if self.id == DOCUMENTATION_ACCEPTANCE_ID
            && command
                .iter()
                .map(String::as_str)
                .eq(DOCUMENTATION_ACCEPTANCE_COMMAND)
        {
            return Some("consumes the receipt that only the gate runner's promotion gate writes");
        }
        let fits_candidate = match self.id.as_str() {
            "ci_repository_prechecks" => command
                .iter()
                .map(String::as_str)
                .eq(REPOSITORY_PRECHECK_COMMAND),
            WORKSPACE_CLIPPY_ID => command
                .iter()
                .map(String::as_str)
                .eq(WORKSPACE_CLIPPY_COMMAND),
            MANIFEST_REGRESSION_ID => is_registered_manifest_regression_command(command),
            WORKSPACE_FORMAT_ID => is_registered_workspace_format_command(command),
            DOCUMENTATION_STATUS_REGRESSION_ID => command
                .iter()
                .map(String::as_str)
                .eq(DOCUMENTATION_STATUS_REGRESSION_COMMAND),
            PROMOTION_REGRESSION_ID => command
                .iter()
                .map(String::as_str)
                .eq(PROMOTION_REGRESSION_COMMAND),
            REPOSITORY_PRECHECKS_REGRESSION_ID => command
                .iter()
                .map(String::as_str)
                .eq(REPOSITORY_PRECHECKS_REGRESSION_COMMAND),
            CANDIDATE_PREFLIGHT_REGRESSION_ID => command
                .iter()
                .map(String::as_str)
                .eq(CANDIDATE_PREFLIGHT_REGRESSION_COMMAND),
            WORKFLOW_CONVERGENCE_ID => command
                .iter()
                .map(String::as_str)
                .eq(WORKFLOW_CONVERGENCE_COMMAND),
            "ci_historical_gate_applicability" => {
                command
                    == &[
                        "cargo",
                        "test",
                        "--locked",
                        "--offline",
                        "-p",
                        "cockpit-cli",
                        "--bin",
                        "ai-cockpit",
                        "--test",
                        "native_local_gate_dispatch",
                        "--",
                        "historical_gate_applicability",
                        "historical_applicability_shared_",
                        "--test-threads=1",
                    ]
            }
            PENDING_PARITY_REGRESSION_ID => command
                .iter()
                .map(String::as_str)
                .eq(PENDING_PARITY_REGRESSION_COMMAND),
            QUALITY_ROUTE_REGRESSION_ID => command
                .iter()
                .map(String::as_str)
                .eq(QUALITY_ROUTE_REGRESSION_COMMAND),
            WORK_ITEM_RESOLUTION_REGRESSION_ID => command
                .iter()
                .map(String::as_str)
                .eq(WORK_ITEM_RESOLUTION_REGRESSION_COMMAND),
            "release_action_runtime" => true,
            "release_annotated_tag" => {
                command
                    == &[
                        "cargo",
                        "test",
                        "--locked",
                        "-p",
                        "cockpit-release",
                        "--test",
                        "annotated_tag_identity",
                    ]
            }
            "ci_release_plan_resolution_regression" => {
                command
                    == &[
                        "cargo",
                        "test",
                        "--locked",
                        "-p",
                        "cockpit-cli",
                        "--test",
                        "release_plan",
                        "release_plan_resolution_",
                    ]
            }
            "docs_parity_regression" => {
                command
                    == &[
                        "cargo",
                        "run",
                        "--locked",
                        "--offline",
                        "--quiet",
                        "-p",
                        "cockpit-cli",
                        "--bin",
                        "ai-cockpit",
                        "--",
                        "__parity-status-regression",
                    ]
            }
            RUNTIME_SHADOW_GATE_ID => command == &RUNTIME_SHADOW_GATE_COMMAND,
            _ => false,
        };
        if fits_candidate {
            return None;
        }
        if [
            "performance_",
            "release_adopter",
            "conformance_",
            "evaluation_",
            "ci_workspace_coverage",
            "ci_no_warnings",
            "ci_process_observer",
            "ci_hosted_runtime",
            "workspace_clippy",
            "workspace_package_tests",
            INTERFACE_REFERENCE_GENERATION_GATE_ID,
        ]
        .iter()
        .any(|prefix| self.id.starts_with(prefix))
        {
            return Some("needs a built Runtime or a long-running build");
        }
        if command.first().is_some_and(|program| program == "cargo")
            && !command.get(1).is_some_and(|subcommand| subcommand == "fmt")
        {
            return Some("runs Cargo build or test");
        }
        if command.iter().any(|part| part.contains("target/release")) {
            return Some("needs a built Runtime");
        }
        if command.iter().any(|part| part == "--promotion-receipt") {
            return Some("consumes the receipt that only the gate runner's promotion gate writes");
        }
        None
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GatePlanInput {
    pub base_revision: String,
    pub head_revision: String,
    pub stage: String,
    pub risk: String,
    pub requested_profile: Option<String>,
    pub changed_paths: Vec<String>,
    pub manifest_digest: String,
    pub contract_path: Option<String>,
    pub contract_digest: Option<String>,
    pub contract_risk: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PathDecision {
    pub path: String,
    pub profile: String,
    pub reason: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GatePlan {
    pub schema_version: u32,
    pub kind: String,
    pub base_revision: String,
    pub head_revision: String,
    pub stage: String,
    pub risk: String,
    pub requested_risk: String,
    pub requested_profile: Option<String>,
    pub manifest_digest: String,
    pub changed_paths: Vec<String>,
    pub contract_path: Option<String>,
    pub contract_digest: Option<String>,
    #[serde(default)]
    pub automatic_profile: String,
    #[serde(default)]
    pub path_decisions: Vec<PathDecision>,
    pub reasons: Vec<String>,
    pub required_gate_ids: Vec<String>,
    pub execution_order: Vec<String>,
    #[serde(default)]
    pub selected_profile: String,
    pub receipt_digest: String,
}

impl Serialize for GatePlan {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let legacy = self.schema_version == GATE_PLAN_SCHEMA_VERSION;
        let mut wire = serializer.serialize_struct("GatePlan", if legacy { 19 } else { 15 })?;
        wire.serialize_field("schemaVersion", &self.schema_version)?;
        wire.serialize_field("kind", &self.kind)?;
        wire.serialize_field("baseRevision", &self.base_revision)?;
        wire.serialize_field("headRevision", &self.head_revision)?;
        wire.serialize_field("stage", &self.stage)?;
        wire.serialize_field("risk", &self.risk)?;
        wire.serialize_field("requestedRisk", &self.requested_risk)?;
        if legacy {
            wire.serialize_field("requestedProfile", &self.requested_profile)?;
        }
        wire.serialize_field("manifestDigest", &self.manifest_digest)?;
        wire.serialize_field("changedPaths", &self.changed_paths)?;
        wire.serialize_field("contractPath", &self.contract_path)?;
        wire.serialize_field("contractDigest", &self.contract_digest)?;
        if legacy {
            wire.serialize_field("automaticProfile", &self.automatic_profile)?;
            wire.serialize_field("pathDecisions", &self.path_decisions)?;
        }
        wire.serialize_field("reasons", &self.reasons)?;
        wire.serialize_field("requiredGateIds", &self.required_gate_ids)?;
        wire.serialize_field("executionOrder", &self.execution_order)?;
        if legacy {
            wire.serialize_field("selectedProfile", &self.selected_profile)?;
        }
        wire.serialize_field("receiptDigest", &self.receipt_digest)?;
        wire.end()
    }
}

impl GatePlan {
    pub fn validate_legacy_python_receipt_digest(&self) -> Result<(), GatePlanError> {
        if self.schema_version != GATE_PLAN_SCHEMA_VERSION
            || self.kind != "repository_quality_route"
            || self.receipt_digest != legacy_python_digest(&receipt_payload(self)?)
        {
            return Err(GatePlanError::PlanMismatch);
        }
        Ok(())
    }

    pub fn validate_receipt_digest(&self) -> Result<(), GatePlanError> {
        validate_gate_plan_receipt_digest!(
            compare: gate_plan_exact_eq,
            schema: self.schema_version => IMPACT_GATE_PLAN_SCHEMA_VERSION,
            requested_profile: self.requested_profile,
            automatic_profile_len: self.automatic_profile.len(),
            path_decisions_len: self.path_decisions.len(),
            selected_profile_len: self.selected_profile.len(),
            zero: 0usize,
            supplied: self.receipt_digest,
            recomputed: canonical_digest_without_receipt(self),
            mismatch: GatePlanError::PlanMismatch,
        )
    }
}

#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GatePlanFailure {
    pub state: String,
    pub failure_code: String,
    pub remediation: String,
}

pub fn failure_metadata(detail: &str) -> GatePlanFailure {
    let normalized = detail.to_ascii_lowercase();
    let (failure_code, remediation) = if normalized.contains("lifecycle_transition_stale")
        || (normalized.contains("lifecycle transition") && normalized.contains("stale"))
    {
        (
            "lifecycle_transition_stale",
            "use the Runtime recovery path, refresh evidence, and push only the repaired state",
        )
    } else if normalized.contains("lifecycle_transition_invalid")
        || (normalized.contains("lifecycle transition") && normalized.contains("invalid"))
    {
        (
            "lifecycle_transition_invalid",
            "restore the declared lifecycle order and checkpoint/preflight bindings before pushing",
        )
    } else if normalized.contains("required_evidence_missing") {
        (
            "required_evidence_missing",
            "collect the Contract-required evidence and rerun the declared verification",
        )
    } else if normalized.contains("reference") && normalized.contains("inventory") {
        (
            "reference_inventory_mismatch",
            "refresh the pinned reference inventory and rerun the conformance check",
        )
    } else {
        (
            "quality_route_failed",
            "inspect the bound route receipt and rerun the declared repository gate locally",
        )
    };
    GatePlanFailure {
        state: "failed".into(),
        failure_code: failure_code.into(),
        remediation: remediation.into(),
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum GatePlanError {
    #[error("gate manifest JSON is invalid: {0}")]
    ManifestJson(String),
    #[error("gate manifest schema is invalid: {0}")]
    Manifest(String),
    #[error("unsupported verification stage: {0}")]
    Stage(String),
    #[error("unsupported profile: {0}")]
    Profile(String),
    #[error("unsafe changed path: {0}")]
    UnsafePath(String),
    #[error("gate plan contract risk is missing")]
    ContractRiskMissing,
    #[error("gate plan lifecycle transition is invalid: {0}")]
    LifecycleInvalid(String),
    #[error("gate plan lifecycle transition is stale: {0}")]
    LifecycleStale(String),
    #[error("gate plan JSON is invalid: {0}")]
    PlanJson(String),
    #[error("gate plan receipt does not match current repository facts")]
    PlanMismatch,
}

pub fn validate_manifest_wire_fields(source: &serde_json::Value) -> Result<(), GatePlanError> {
    if source["schemaVersion"].as_u64() != Some(u64::from(IMPACT_GATE_MANIFEST_SCHEMA_VERSION)) {
        return Ok(());
    }
    for field in [
        "profileOrder",
        "pathProfiles",
        "releaseOwnedPatterns",
        "stageFloors",
        "unknownProfile",
    ] {
        if source.get(field).is_some() {
            return Err(GatePlanError::Manifest(format!(
                "current gate manifest must not contain retired field {field}"
            )));
        }
    }
    if let Some(gates) = source["gates"].as_array() {
        for (index, gate) in gates.iter().enumerate() {
            if gate.get("minimumProfile").is_some() {
                return Err(GatePlanError::Manifest(format!(
                    "gates[{index}] must not contain retired field minimumProfile"
                )));
            }
        }
    }
    Ok(())
}

pub fn load_manifest(bytes: &[u8]) -> Result<GateManifest, GatePlanError> {
    let manifest: GateManifest = serde_json::from_slice(bytes)
        .map_err(|error| GatePlanError::ManifestJson(error.to_string()))?;
    if manifest.schema_version == IMPACT_GATE_MANIFEST_SCHEMA_VERSION {
        let source = serde_json::from_slice(bytes)
            .map_err(|error| GatePlanError::ManifestJson(error.to_string()))?;
        validate_manifest_wire_fields(&source)?;
    }
    validate_manifest(&manifest)?;
    Ok(manifest)
}

pub fn validate_manifest(manifest: &GateManifest) -> Result<(), GatePlanError> {
    let historical = manifest.schema_version == 2;
    if !historical && manifest.schema_version != IMPACT_GATE_MANIFEST_SCHEMA_VERSION {
        return Err(GatePlanError::Manifest(
            "unsupported gate manifest schemaVersion".into(),
        ));
    }
    if historical && manifest.profile_order != PROFILES {
        return Err(GatePlanError::Manifest(
            "profileOrder must be [light, standard, strict]".into(),
        ));
    }
    if historical && !PROFILES.contains(&manifest.unknown_profile.as_str()) {
        return Err(GatePlanError::Manifest("unknownProfile is invalid".into()));
    }
    if !historical
        && (!manifest.profile_order.is_empty()
            || !manifest.path_profiles.is_empty()
            || !manifest.release_owned_patterns.is_empty()
            || !manifest.stage_floors.is_empty()
            || !manifest.unknown_profile.is_empty())
    {
        return Err(GatePlanError::Manifest(
            "current gate manifest must not declare verification tiers".into(),
        ));
    }
    if manifest.gates.is_empty() {
        return Err(GatePlanError::Manifest("gates must not be empty".into()));
    }
    let identifier = |text: &str| {
        text.as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let mut pre_push_ids = BTreeSet::new();
    for regression in &manifest.pre_push_regressions {
        if !identifier(&regression.id)
            || !pre_push_ids.insert(&regression.id)
            || !identifier(&regression.package)
            || match regression.target_kind {
                PrePushTargetKind::Library => {
                    !regression.test_target.is_empty() || regression.exact_tests.is_empty()
                }
                _ => !identifier(&regression.test_target),
            }
            || (regression.target_kind == PrePushTargetKind::NativeGovernanceEventMetadata
                && !(regression.package == "cockpit-cli"
                    && regression.test_target == "governance_integrity_fixture_tool"
                    && regression.native_platform == Some(NativeEvidencePlatform::Linux)
                    && regression.manifest_path.is_none()
                    && regression.exact_tests.is_empty()
                    && manifest.gates.iter().any(|gate| {
                        gate.id == "ci_governance_integrity_native_event_metadata_regression"
                            && gate
                                .command
                                .first()
                                .is_some_and(|program| program == "cargo")
                            && gate.command[1..] == regression.arguments()
                    })))
            || regression.native_target.is_some_and(|target| {
                regression
                    .native_platform
                    .is_some_and(|platform| platform != target.platform())
            })
            || regression.manifest_path.as_ref().is_some_and(|path| {
                !path.ends_with("/Cargo.toml")
                    || path.split('/').any(|part| {
                        part.is_empty()
                            || part == "."
                            || part == ".."
                            || !part.bytes().all(|byte| {
                                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                            })
                    })
            })
            || regression.reason.trim().is_empty()
            || regression.impact_inputs.is_empty()
            || regression
                .exact_tests
                .iter()
                .any(|name| !name.split("::").all(identifier))
            || !regression
                .exact_tests
                .windows(2)
                .all(|names| names[0] < names[1])
            || normalize_paths(&regression.impact_inputs).is_err()
        {
            return Err(GatePlanError::Manifest(
                "invalid pre-push regression registration".into(),
            ));
        }
    }
    let mut ids = BTreeSet::new();
    for gate in &manifest.gates {
        if let Some(kind) = gate.candidate_preflight {
            let command_kind = gate.command.get(1).map(String::as_str);
            let format_check = gate.command == WORKSPACE_FORMAT_COMMAND;
            let native_governance = gate.id == SOURCE_GOVERNANCE_GATE_ID
                && gate.command == SOURCE_GOVERNANCE_GATE_COMMAND;
            let admissible = match kind {
                CandidatePreflightKind::Command => {
                    native_governance
                        || format_check
                        || matches!(command_kind, Some("check" | "clippy" | "run"))
                }
                CandidatePreflightKind::Behavior => {
                    command_kind == Some("test")
                        && !gate
                            .command
                            .iter()
                            .any(|argument| matches!(argument.as_str(), "--no-run" | "--list"))
                }
            };
            if !admissible
                || (!format_check
                    && !native_governance
                    && !gate.command.iter().any(|argument| argument == "--locked"))
                || gate.impact_inputs.as_ref().is_none_or(Vec::is_empty)
                || (!native_governance
                    && gate
                        .command
                        .first()
                        .is_none_or(|program| program != "cargo"))
                || pre_push_ids.contains(&gate.id)
            {
                return Err(GatePlanError::Manifest(format!(
                    "invalid candidate preflight registration for {}",
                    gate.id
                )));
            }
        }
        if !gate
            .native_evidence
            .windows(2)
            .all(|pair| pair[0].platform < pair[1].platform)
            || gate.native_evidence.iter().any(|requirement| {
                requirement.reason.trim().is_empty()
                    || requirement.reason.len() > 240
                    || requirement.reason.chars().any(char::is_control)
            })
        {
            return Err(GatePlanError::Manifest(format!(
                "invalid native evidence declaration for {}",
                gate.id
            )));
        }
        if gate.id.trim().is_empty() || !ids.insert(gate.id.clone()) {
            return Err(GatePlanError::Manifest(
                "gate IDs must be sorted and unique".into(),
            ));
        }
        if gate.command.is_empty() || gate.command.iter().any(|value| value.trim().is_empty()) {
            return Err(GatePlanError::Manifest(format!(
                "gate {} command must be a non-empty list",
                gate.id
            )));
        }
        if (historical && !PROFILES.contains(&gate.minimum_profile.as_str()))
            || (!historical && !gate.minimum_profile.is_empty())
        {
            return Err(GatePlanError::Manifest(format!(
                "gate {} minimumProfile is invalid",
                gate.id
            )));
        }
        if let Some(covers) = &gate.covers {
            if covers.is_empty() {
                return Err(GatePlanError::Manifest(format!(
                    "gate {} covers must be a non-empty list",
                    gate.id
                )));
            }
            if covers.iter().any(|value| value.trim().is_empty()) {
                return Err(GatePlanError::Manifest(format!(
                    "gate {} covers contains an empty value",
                    gate.id
                )));
            }
        }
        let mut dependencies = BTreeSet::new();
        for dependency in &gate.depends_on {
            if dependency.trim().is_empty() || !dependencies.insert(dependency) {
                return Err(GatePlanError::Manifest(format!(
                    "gate {} dependsOn must contain unique non-empty IDs",
                    gate.id
                )));
            }
        }
    }
    if !strictly_ordered_gate_ids(manifest.gates.iter().map(|gate| gate.id.as_str())) {
        return Err(GatePlanError::Manifest(
            "gate IDs must be sorted and unique".into(),
        ));
    }
    let mut commands = BTreeSet::new();
    if manifest
        .gates
        .iter()
        .any(|gate| !commands.insert(gate.command.as_slice()))
    {
        return Err(GatePlanError::Manifest(
            "gate commands must be unique".into(),
        ));
    }
    let gate_positions: BTreeMap<&str, usize> = manifest
        .gates
        .iter()
        .enumerate()
        .map(|(index, gate)| (gate.id.as_str(), index))
        .collect();
    for gate in &manifest.gates {
        for dependency in &gate.depends_on {
            let Some(_dependency_index) = gate_positions.get(dependency.as_str()) else {
                return Err(GatePlanError::Manifest(format!(
                    "gate {} dependsOn unknown gate {}",
                    gate.id, dependency
                )));
            };
        }
    }
    let mut indegree = vec![0usize; manifest.gates.len()];
    let mut dependents = vec![Vec::<usize>::new(); manifest.gates.len()];
    for (index, gate) in manifest.gates.iter().enumerate() {
        for dependency in &gate.depends_on {
            let dependency_index = *gate_positions
                .get(dependency.as_str())
                .expect("dependency existence validated above");
            indegree[index] += 1;
            dependents[dependency_index].push(index);
        }
    }
    let mut ready: BTreeSet<usize> = indegree
        .iter()
        .enumerate()
        .filter_map(|(index, count)| (*count == 0).then_some(index))
        .collect();
    let mut visited = 0usize;
    while let Some(index) = ready.pop_first() {
        visited += 1;
        for dependent in &dependents[index] {
            indegree[*dependent] -= 1;
            if indegree[*dependent] == 0 {
                ready.insert(*dependent);
            }
        }
    }
    if visited != manifest.gates.len() {
        return Err(GatePlanError::Manifest(
            "gate dependencies must be acyclic".into(),
        ));
    }
    if !historical {
        return Ok(());
    }
    for profile in [
        &manifest.path_profiles.light,
        &manifest.path_profiles.standard,
        &manifest.path_profiles.strict,
    ] {
        if profile.is_empty() || profile.iter().any(|value| value.trim().is_empty()) {
            return Err(GatePlanError::Manifest(
                "pathProfiles must contain non-empty pattern lists".into(),
            ));
        }
    }
    if manifest.release_owned_patterns.is_empty()
        || manifest
            .release_owned_patterns
            .iter()
            .any(|value| value.trim().is_empty())
    {
        return Err(GatePlanError::Manifest(
            "releaseOwnedPatterns must contain non-empty patterns".into(),
        ));
    }
    if manifest.stage_floors.len() != STAGES.len()
        || STAGES.iter().any(|stage| {
            manifest
                .stage_floors
                .get(*stage)
                .is_none_or(|profile| !PROFILES.contains(&profile.as_str()))
        })
    {
        return Err(GatePlanError::Manifest(
            "stageFloors must define every verification stage".into(),
        ));
    }
    Ok(())
}

pub fn plan_gate_route(
    manifest: &GateManifest,
    input: &GatePlanInput,
) -> Result<GatePlan, GatePlanError> {
    validate_manifest(manifest)?;
    if !STAGES.contains(&input.stage.as_str()) {
        return Err(GatePlanError::Stage(input.stage.clone()));
    }
    let changed_paths = normalize_paths(&input.changed_paths)?;
    let effective_risk = effective_route_risk(input, |risk| is_high_risk(risk.trim()));
    if manifest.schema_version == IMPACT_GATE_MANIFEST_SCHEMA_VERSION {
        if input.requested_profile.is_some() {
            return Err(GatePlanError::Profile(
                "verification tiers are no longer supported".into(),
            ));
        }
        let (required_gate_ids, execution_order) = full_gate_inventory(manifest)?;
        let mut plan = GatePlan {
            schema_version: IMPACT_GATE_PLAN_SCHEMA_VERSION,
            kind: "repository_quality_route".into(),
            base_revision: input.base_revision.clone(),
            head_revision: input.head_revision.clone(),
            stage: input.stage.clone(),
            risk: effective_risk.0.to_owned(),
            requested_risk: input.risk.clone(),
            requested_profile: None,
            manifest_digest: input.manifest_digest.clone(),
            changed_paths,
            contract_path: input.contract_path.clone(),
            contract_digest: input.contract_digest.clone(),
            automatic_profile: String::new(),
            path_decisions: Vec::new(),
            reasons: vec![if input.stage == "release" {
                "formal release requires fresh full verification".into()
            } else {
                "registered inventory for verification at the execution boundary".into()
            }],
            required_gate_ids,
            execution_order,
            selected_profile: String::new(),
            receipt_digest: String::new(),
        };
        plan.receipt_digest = canonical_digest_without_receipt(&plan)?;
        return Ok(plan);
    }
    let mut path_decisions = Vec::with_capacity(changed_paths.len());
    for path in &changed_paths {
        let (profile, reason) = classify_path(manifest, path, wildcard_match);
        path_decisions.push(PathDecision {
            path: path.clone(),
            profile,
            reason,
        });
    }
    let mut plan = assemble_gate_route(
        manifest,
        input,
        changed_paths,
        effective_risk,
        path_decisions,
    )?;
    if input.stage == "release" {
        (plan.required_gate_ids, plan.execution_order) = full_gate_inventory(manifest)?;
    }
    plan.receipt_digest = canonical_digest_without_receipt(&plan)?;
    Ok(plan)
}

pub fn plan_legacy_gate_route(
    manifest: &GateManifest,
    input: &GatePlanInput,
) -> Result<Option<GatePlan>, GatePlanError> {
    validate_manifest(manifest)?;
    if manifest.schema_version != 2 || !STAGES.contains(&input.stage.as_str()) {
        return Ok(None);
    }
    match (
        input.contract_path.as_deref(),
        input.contract_digest.as_deref(),
        input.contract_risk.as_deref(),
    ) {
        (None, None, None) => {}
        (Some(_), Some(_), Some(risk)) if !trim_legacy_risk(risk).is_empty() => {}
        _ => return Ok(None),
    }
    let effective_risk = effective_route_risk(input, |risk| is_high_risk(trim_legacy_risk(risk)));
    let Some(patterns) = [
        &manifest.path_profiles.light,
        &manifest.path_profiles.standard,
        &manifest.path_profiles.strict,
        &manifest.release_owned_patterns,
    ]
    .into_iter()
    .flatten()
    .map(|pattern| compile_legacy_glob(pattern).map(|compiled| (pattern.as_str(), compiled)))
    .collect::<Option<BTreeMap<_, _>>>() else {
        return Ok(None);
    };
    let matches_pattern =
        |pattern: &str, path: &str| legacy_wildcard_match(&patterns[pattern], path);
    let changed_paths = normalize_paths(&input.changed_paths)?;
    let documentation_matches_light = |path: &str| {
        manifest
            .path_profiles
            .light
            .iter()
            .any(|pattern| matches_pattern(pattern, path))
    };
    let mut saw_documentation = false;
    let mut non_generated_count = 0;
    let mut all_non_generated_match_light = true;
    for path in changed_paths
        .iter()
        .filter(|path| !legacy_generated_lifecycle_path(path))
    {
        let light = documentation_matches_light(path);
        let documentation = light || path.starts_with("docs/") || path.starts_with("\"docs/");
        if input.contract_path.is_some()
            && !documentation
            && input.contract_path.as_deref() != Some(path.as_str())
        {
            return Ok(None);
        }
        non_generated_count += 1;
        saw_documentation |= documentation;
        all_non_generated_match_light &= light;
    }
    if input.contract_path.is_some() && !saw_documentation {
        return Ok(None);
    }
    let documentation_only = non_generated_count > 0 && all_non_generated_match_light;
    let path_decisions = changed_paths
        .iter()
        .map(|path| {
            let (profile, reason) = if documentation_only && legacy_generated_lifecycle_path(path) {
                (
                    "light".into(),
                    format!("generated lifecycle record follows documentation-only route: {path}"),
                )
            } else {
                classify_path(manifest, path, matches_pattern)
            };
            PathDecision {
                path: path.clone(),
                profile,
                reason,
            }
        })
        .collect();
    let mut plan = assemble_gate_route(
        manifest,
        input,
        changed_paths,
        effective_risk,
        path_decisions,
    )?;
    plan.receipt_digest = legacy_python_digest(&receipt_payload(&plan)?);
    Ok(Some(plan))
}

fn trim_legacy_risk(risk: &str) -> &str {
    risk.trim_matches(|character: char| {
        character.is_whitespace() || matches!(character, '\u{001c}'..='\u{001f}')
    })
}

fn is_high_risk(risk: &str) -> bool {
    ["high", "critical", "destructive"]
        .iter()
        .any(|label| risk.eq_ignore_ascii_case(label))
}

fn effective_route_risk(input: &GatePlanInput, is_high: impl Fn(&str) -> bool) -> (&str, bool) {
    if is_high(&input.risk) {
        return (&input.risk, true);
    }
    let risk = input.contract_risk.as_deref().unwrap_or(&input.risk);
    (risk, is_high(risk))
}

fn legacy_generated_lifecycle_path(path: &str) -> bool {
    path.starts_with(".ai/work-items/active/")
        || path == ".ai/decisions/observer-snapshot.json"
        || path
            .strip_prefix(".ai/evidence/")
            .is_some_and(|name| !name.contains('/'))
}

fn assemble_gate_route(
    manifest: &GateManifest,
    input: &GatePlanInput,
    changed_paths: Vec<String>,
    (effective_risk, high_risk): (&str, bool),
    path_decisions: Vec<PathDecision>,
) -> Result<GatePlan, GatePlanError> {
    let mut automatic = path_decisions
        .iter()
        .map(|decision| decision.profile.as_str())
        .max_by_key(|profile| profile_rank(profile))
        .unwrap_or(manifest.unknown_profile.as_str())
        .to_owned();
    let mut reasons = path_decisions
        .iter()
        .filter(|decision| decision.profile == automatic)
        .map(|decision| decision.reason.clone())
        .collect::<Vec<_>>();
    let stage_floor = manifest
        .stage_floors
        .get(&input.stage)
        .expect("validated stage floor");
    if profile_rank(stage_floor) > profile_rank(&automatic) {
        automatic = stage_floor.clone();
        reasons.push(format!(
            "stage {} requires at least {}",
            input.stage, stage_floor
        ));
    }
    if high_risk && automatic != "strict" {
        automatic = "strict".into();
        reasons.push(format!("risk {} requires strict", effective_risk));
    }
    let mut selected = match &input.requested_profile {
        None => automatic.clone(),
        Some(profile) => {
            validate_profile(profile)?;
            if profile_rank(profile) < profile_rank(&automatic) {
                return Err(GatePlanError::Profile(format!(
                    "explicit profile {} cannot lower automatic profile {}",
                    profile, automatic
                )));
            }
            if profile_rank(profile) > profile_rank(&automatic) {
                reasons.push(format!("explicit escalation to {}", profile));
            }
            profile.clone()
        }
    };
    selected = profile_dependency_closure(manifest, selected, |profile| {
        reasons.push(format!("dependency closure requires at least {profile}"));
    });
    reasons.sort();
    reasons.dedup();
    if reasons.is_empty() {
        reasons.push(format!("empty diff defaults to {}", automatic));
    }
    let required_gate_ids = gates_for_profile(manifest, &selected);
    let execution_order = canonical_execution_order(manifest, &required_gate_ids);
    Ok(GatePlan {
        schema_version: GATE_PLAN_SCHEMA_VERSION,
        kind: "repository_quality_route".into(),
        base_revision: input.base_revision.clone(),
        head_revision: input.head_revision.clone(),
        stage: input.stage.clone(),
        risk: effective_risk.to_owned(),
        requested_risk: input.risk.clone(),
        requested_profile: input.requested_profile.clone(),
        manifest_digest: input.manifest_digest.clone(),
        changed_paths,
        contract_path: input.contract_path.clone(),
        contract_digest: input.contract_digest.clone(),
        automatic_profile: automatic,
        path_decisions,
        reasons,
        required_gate_ids,
        execution_order,
        selected_profile: selected,
        receipt_digest: String::new(),
    })
}

fn profile_dependency_closure(
    manifest: &GateManifest,
    mut selected: String,
    mut increased: impl FnMut(&str),
) -> String {
    loop {
        let mut dependency_profile = selected.clone();
        for gate in manifest
            .gates
            .iter()
            .filter(|gate| profile_rank(&selected) >= profile_rank(&gate.minimum_profile))
        {
            for dependency in &gate.depends_on {
                let dependency_gate = manifest
                    .gates
                    .iter()
                    .find(|candidate| candidate.id == *dependency)
                    .expect("dependency existence validated above");
                if profile_rank(&dependency_gate.minimum_profile)
                    > profile_rank(&dependency_profile)
                {
                    dependency_profile = dependency_gate.minimum_profile.clone();
                }
            }
        }
        if dependency_profile == selected {
            break;
        }
        increased(&dependency_profile);
        selected = dependency_profile;
    }
    selected
}

fn gates_for_profile(manifest: &GateManifest, selected: &str) -> Vec<String> {
    manifest
        .gates
        .iter()
        .filter(|gate| profile_rank(selected) >= profile_rank(&gate.minimum_profile))
        .map(|gate| gate.id.clone())
        .collect()
}

pub fn full_gate_inventory(
    manifest: &GateManifest,
) -> Result<(Vec<String>, Vec<String>), GatePlanError> {
    validate_manifest(manifest)?;
    let ids = manifest
        .gates
        .iter()
        .map(|gate| gate.id.clone())
        .collect::<Vec<_>>();
    let order = canonical_execution_order(manifest, &ids);
    Ok((ids, order))
}

pub fn validate_full_release_inventory(
    manifest: &GateManifest,
    plan: &GatePlan,
) -> Result<(), GatePlanError> {
    plan.validate_receipt_digest()?;
    let correct_schema = if manifest.schema_version == IMPACT_GATE_MANIFEST_SCHEMA_VERSION {
        plan.schema_version == IMPACT_GATE_PLAN_SCHEMA_VERSION
    } else {
        plan.schema_version == GATE_PLAN_SCHEMA_VERSION && plan.selected_profile == "strict"
    };
    let (ids, order) = full_gate_inventory(manifest)?;
    if !correct_schema
        || plan.kind != "repository_quality_route"
        || plan.stage != "release"
        || plan.required_gate_ids != ids
        || plan.execution_order != order
    {
        return Err(GatePlanError::PlanMismatch);
    }
    Ok(())
}

pub fn list_gate_profile(
    manifest: &GateManifest,
    profile: &str,
) -> Result<(String, Vec<String>, Vec<String>), GatePlanError> {
    validate_manifest(manifest)?;
    validate_profile(profile)?;
    let selected = profile_dependency_closure(manifest, profile.into(), |_| {});
    let ids = gates_for_profile(manifest, &selected);
    let order = canonical_execution_order(manifest, &ids);
    Ok((selected, ids, order))
}

pub(crate) fn canonical_execution_order(
    manifest: &GateManifest,
    selected_ids: &[String],
) -> Vec<String> {
    let selected = selected_ids.iter().cloned().collect::<BTreeSet<_>>();
    let mut indegree = selected
        .iter()
        .map(|id| {
            let gate = manifest
                .gates
                .iter()
                .find(|candidate| candidate.id == *id)
                .expect("selected gate exists in validated manifest");
            (
                id.clone(),
                gate.depends_on
                    .iter()
                    .filter(|dependency| selected.contains(*dependency))
                    .count(),
            )
        })
        .collect::<BTreeMap<_, _>>();
    let mut dependents = BTreeMap::<String, Vec<String>>::new();
    for id in &selected {
        let gate = manifest
            .gates
            .iter()
            .find(|candidate| candidate.id == *id)
            .expect("selected gate exists in validated manifest");
        for dependency in &gate.depends_on {
            if selected.contains(dependency) {
                dependents
                    .entry(dependency.clone())
                    .or_default()
                    .push(id.clone());
            }
        }
    }
    let mut ready = selected
        .iter()
        .filter(|id| indegree.get(*id) == Some(&0))
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut ordered = Vec::with_capacity(selected.len());
    while !ready.is_empty() {
        let next = ready
            .iter()
            .min_by_key(|id| {
                let gate = manifest
                    .gates
                    .iter()
                    .find(|candidate| candidate.id == **id)
                    .expect("selected gate exists in validated manifest");
                (gate_execution_priority(&gate.category), id.as_str())
            })
            .cloned()
            .expect("ready gate exists");
        ready.remove(&next);
        ordered.push(next.clone());
        for dependent in dependents.get(&next).into_iter().flatten() {
            let count = indegree
                .get_mut(dependent)
                .expect("dependent gate exists in validated manifest");
            *count -= 1;
            if *count == 0 {
                ready.insert(dependent.clone());
            }
        }
    }
    debug_assert_eq!(ordered.len(), selected.len());
    ordered
}

fn gate_execution_priority(category: &str) -> u8 {
    match category {
        "docs" => 0,
        "release" => 1,
        "workflow" => 2,
        "ci" => 3,
        "conformance" => 4,
        "evaluation" => 5,
        "performance" => 6,
        "workspace" => 7,
        _ => 8,
    }
}

pub fn validate_gate_plan(
    manifest: &GateManifest,
    input: &GatePlanInput,
    plan: &GatePlan,
) -> Result<(), GatePlanError> {
    plan.validate_receipt_digest()?;
    let expected = plan_gate_route(manifest, input)?;
    if &expected != plan {
        return Err(GatePlanError::PlanMismatch);
    }
    Ok(())
}

pub fn normalize_paths(paths: &[String]) -> Result<Vec<String>, GatePlanError> {
    crate::gate_scope_matching::normalize_gate_paths(paths).map_err(GatePlanError::UnsafePath)
}

pub fn validate_lifecycle_summary(summary: &Value) -> Result<(), GatePlanError> {
    let object = summary
        .as_object()
        .ok_or_else(|| GatePlanError::LifecycleInvalid("Summary must be an object".into()))?;
    let state = object.get("state").and_then(Value::as_str);
    if !matches!(
        state,
        Some("implementation_active" | "checkpointed" | "finish_ready")
    ) {
        return Err(GatePlanError::LifecycleInvalid(format!(
            "active lifecycle state {:?} cannot enter the CI route",
            state
        )));
    }
    if matches!(state, Some("checkpointed" | "finish_ready"))
        && object.get("checkpointCount").and_then(Value::as_u64) != Some(1)
    {
        return Err(GatePlanError::LifecycleInvalid(
            "checkpointed lifecycle does not contain exactly one checkpoint".into(),
        ));
    }
    if state == Some("finish_ready")
        && object.get("preflightState").and_then(Value::as_str) != Some("green")
    {
        return Err(GatePlanError::LifecycleInvalid(
            "finish_ready lifecycle is not backed by a green preflight".into(),
        ));
    }
    if object
        .get("failedGate")
        .is_some_and(|value| !value.is_null())
    {
        return Err(GatePlanError::LifecycleStale(
            "active lifecycle contains a failed transition marker".into(),
        ));
    }
    if object
        .get("finalizationState")
        .and_then(Value::as_str)
        .is_some_and(|value| matches!(value, "stale" | "invalid" | "blocked"))
    {
        return Err(GatePlanError::LifecycleStale(
            "active lifecycle contains a stale transition marker".into(),
        ));
    }
    Ok(())
}

fn classify_path(
    manifest: &GateManifest,
    path: &str,
    matches_pattern: impl Fn(&str, &str) -> bool,
) -> (String, String) {
    if manifest
        .release_owned_patterns
        .iter()
        .any(|pattern| matches_pattern(pattern, path))
    {
        return (
            "strict".into(),
            format!("release-owned path requires strict: {path}"),
        );
    }
    let matches = [
        ("light", &manifest.path_profiles.light),
        ("standard", &manifest.path_profiles.standard),
        ("strict", &manifest.path_profiles.strict),
    ]
    .into_iter()
    .filter(|(_, patterns)| {
        patterns
            .iter()
            .any(|pattern| matches_pattern(pattern, path))
    })
    .map(|(profile, _)| profile)
    .collect::<Vec<_>>();
    if let Some(profile) = matches
        .into_iter()
        .max_by_key(|profile| profile_rank(profile))
    {
        return (profile.into(), format!("{profile} path policy: {path}"));
    }
    (
        manifest.unknown_profile.clone(),
        format!(
            "unknown path defaults to {}: {path}",
            manifest.unknown_profile
        ),
    )
}

fn validate_profile(profile: &str) -> Result<(), GatePlanError> {
    if PROFILES.contains(&profile) {
        Ok(())
    } else {
        Err(GatePlanError::Profile(profile.into()))
    }
}

fn profile_rank(profile: &str) -> usize {
    PROFILES
        .iter()
        .position(|candidate| *candidate == profile)
        .unwrap_or(usize::MAX)
}

pub(crate) use crate::gate_scope_matching::wildcard_match;
use crate::gate_scope_matching::wildcard_match_units;

enum LegacyGlobPart {
    Star,
    Single,
    Literal(char),
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
}

fn compile_legacy_glob(pattern: &str) -> Option<Vec<LegacyGlobPart>> {
    let mut characters = pattern.chars().peekable();
    let mut parts = Vec::new();
    while let Some(character) = characters.next() {
        parts.push(match character {
            '*' => LegacyGlobPart::Star,
            '?' => LegacyGlobPart::Single,
            '[' => compile_legacy_glob_class(&mut characters)?,
            literal => LegacyGlobPart::Literal(literal),
        });
    }
    Some(parts)
}

fn compile_legacy_glob_class(
    characters: &mut std::iter::Peekable<impl Iterator<Item = char>>,
) -> Option<LegacyGlobPart> {
    let negated = characters.next_if_eq(&'!').is_some();
    let mut ranges = Vec::new();
    loop {
        let first = characters.next()?;
        if first == ']' {
            return (!ranges.is_empty()).then_some(LegacyGlobPart::Class { negated, ranges });
        }
        if !first.is_alphanumeric() {
            return None;
        }
        let last = if characters.next_if_eq(&'-').is_some() {
            characters
                .next()
                .filter(|last| last.is_alphanumeric() && *last >= first)?
        } else {
            first
        };
        ranges.push((first, last));
    }
}

fn legacy_wildcard_match(pattern: &[LegacyGlobPart], value: &str) -> bool {
    let value: Vec<_> = value.chars().collect();
    wildcard_match_units(
        pattern,
        &value,
        |token| matches!(token, LegacyGlobPart::Star),
        |token, &character| match token {
            LegacyGlobPart::Star => false,
            LegacyGlobPart::Single => true,
            LegacyGlobPart::Literal(literal) => *literal == character,
            LegacyGlobPart::Class { negated, ranges } => {
                ranges
                    .iter()
                    .any(|&(first, last)| (first..=last).contains(&character))
                    != *negated
            }
        },
    )
}

fn canonical_digest_without_receipt(plan: &GatePlan) -> Result<String, GatePlanError> {
    Ok(Digest::sha256_bytes(&canonical_json(&receipt_payload(plan)?)).to_string())
}

fn receipt_payload(plan: &GatePlan) -> Result<Value, GatePlanError> {
    let mut value =
        serde_json::to_value(plan).map_err(|error| GatePlanError::PlanJson(error.to_string()))?;
    let object = value
        .as_object_mut()
        .ok_or_else(|| GatePlanError::PlanJson("gate plan must serialize to an object".into()))?;
    object.remove("receiptDigest");
    Ok(value)
}

fn legacy_python_digest(value: &Value) -> String {
    use std::fmt::Write;

    let canonical = canonical_json(value);
    let canonical = std::str::from_utf8(&canonical).expect("canonical JSON is UTF-8");
    let mut ascii = String::with_capacity(canonical.len());
    for character in canonical.chars() {
        if character < '\u{007f}' {
            ascii.push(character);
        } else {
            for unit in character.encode_utf16(&mut [0; 2]) {
                write!(ascii, "\\u{unit:04x}").expect("writing to a String cannot fail");
            }
        }
    }
    Digest::sha256_bytes(ascii.as_bytes()).to_string()
}

fn canonical_json(value: &Value) -> Vec<u8> {
    match value {
        Value::Object(object) => {
            let mut sorted = BTreeMap::new();
            for (key, value) in object {
                sorted.insert(key, canonical_json(value));
            }
            let mut bytes = Vec::from(b"{".as_slice());
            for (index, (key, value)) in sorted.into_iter().enumerate() {
                if index > 0 {
                    bytes.push(b',');
                }
                bytes.extend(serde_json::to_vec(key).expect("JSON string cannot fail"));
                bytes.push(b':');
                bytes.extend(value);
            }
            bytes.push(b'}');
            bytes
        }
        Value::Array(values) => {
            let mut bytes = Vec::from(b"[".as_slice());
            for (index, value) in values.iter().enumerate() {
                if index > 0 {
                    bytes.push(b',');
                }
                bytes.extend(canonical_json(value));
            }
            bytes.push(b']');
            bytes
        }
        _ => serde_json::to_vec(value).expect("JSON scalar serialization cannot fail"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(unix, windows))]
    #[test]
    fn hosted_evidence_requires_regular_files_and_no_follow_components() {
        use std::{fs, path::Path};
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("root");
        let nested = root.join("nested");
        fs::create_dir_all(&nested).unwrap();
        fs::write(nested.join("receipt.json"), b"evidence").unwrap();
        fs::write(fixture.path().join("outside.json"), b"outside").unwrap();
        assert_eq!(
            read_hosted_evidence(&root, Path::new("nested/receipt.json")).unwrap(),
            b"evidence"
        );
        for invalid in ["", "..", "../outside.json", "nested", "nested/missing.json"] {
            assert!(
                read_hosted_evidence(&root, Path::new(invalid)).is_err(),
                "{invalid}"
            );
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(fixture.path().join("outside.json"), root.join("link.json"))
            .unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(
            fixture.path().join("outside.json"),
            root.join("link.json"),
        )
        .unwrap();
        assert!(read_hosted_evidence(&root, Path::new("link.json")).is_err());
        #[cfg(unix)]
        std::os::unix::fs::symlink(fixture.path(), root.join("linked")).unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(fixture.path(), root.join("linked")).unwrap();
        assert!(read_hosted_evidence(&root, Path::new("linked/outside.json")).is_err());
    }

    #[test]
    fn historical_python_digest_matches_fixed_ascii_encoding() {
        for (path, expected) in [
            (
                "docs/例.md",
                "sha256:6fe673724a0ac5c123ce15b1dedbabbb24f9b5b349a2d0ec4991d10dbc32295f",
            ),
            (
                "docs/𠮷.md",
                "sha256:45e7060fedabca4d183b0ab9c37fe04eb1974ed17e9bcc57787184171c144ea9",
            ),
        ] {
            let payload = serde_json::json!({"z": [path, "x\u{007f}"], "a": {"例": true}});
            assert_eq!(legacy_python_digest(&payload), expected);
        }
    }

    #[test]
    fn historical_question_mark_matches_one_unicode_scalar() {
        let matches =
            |pattern, path| legacy_wildcard_match(&compile_legacy_glob(pattern).unwrap(), path);
        assert!(matches("docs/?.md", "docs/𠮷.md"));
        assert!(!wildcard_match("docs/?.md", "docs/𠮷.md"));
        assert!(!matches("docs/?.md", "docs/e\u{301}.md"));
        assert!(matches("docs/e?.md", "docs/e\u{301}.md"));
        assert!(matches("docs/日本語-*.md", "docs/日本語-案内.md"));
    }

    #[test]
    fn historical_globs_accept_ordinary_classes_and_defer_ambiguous_classes() {
        for (pattern, path, expected) in [
            ("docs/[例𠮷].md", "docs/𠮷.md", true),
            ("docs/[a-z]?.md", "docs/e\u{301}.md", true),
            ("docs/日本語-[!x]*.md", "docs/日本語-案内.md", true),
            ("docs/日本語-[!x]*.md", "docs/日本語-x.md", false),
            ("docs/[ぁ-ん].md", "docs/い.md", true),
        ] {
            let glob = compile_legacy_glob(pattern).expect("compile ordinary character class");
            assert_eq!(
                legacy_wildcard_match(&glob, path),
                expected,
                "{pattern} {path}"
            );
        }
        for pattern in ["docs/[[]notes.md", "docs/[z-a].md", "docs/[a.md"] {
            assert!(compile_legacy_glob(pattern).is_none(), "{pattern}");
        }
    }

    fn manifest() -> GateManifest {
        GateManifest {
            gates: vec![
                GateDefinition {
                    category: "ci".into(),
                    command: vec!["true".into()],
                    covers: None,
                    depends_on: Vec::new(),
                    id: "ci_light".into(),
                    minimum_profile: "light".into(),
                    impact_inputs: None,
                    impact_always: false,
                    native_evidence: Vec::new(),
                    candidate_preflight: None,
                    responsibility: None,
                },
                GateDefinition {
                    category: "workspace".into(),
                    command: vec!["cargo".into(), "test".into()],
                    covers: None,
                    depends_on: vec!["ci_light".into()],
                    id: "workspace_standard".into(),
                    minimum_profile: "standard".into(),
                    impact_inputs: None,
                    impact_always: false,
                    native_evidence: Vec::new(),
                    candidate_preflight: None,
                    responsibility: None,
                },
            ],
            pre_push_regressions: Vec::new(),
            path_profiles: ProfilePatterns {
                light: vec!["docs/**".into()],
                standard: vec!["src/**".into()],
                strict: vec![".github/**".into()],
            },
            profile_order: PROFILES.iter().map(|value| (*value).into()).collect(),
            release_owned_patterns: vec!["release/**".into()],
            schema_version: 2,
            stage_floors: STAGES
                .iter()
                .map(|stage| ((*stage).into(), "light".into()))
                .collect(),
            unknown_profile: "strict".into(),
        }
    }

    #[test]
    fn shipped_inventory_plans_without_tiers_and_release_requires_every_gate() {
        let registry = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        assert_eq!(
            registry.schema_version, IMPACT_GATE_MANIFEST_SCHEMA_VERSION,
            "shipped inventory still uses verification tiers"
        );
        let mut facts = input(&["README.md"]);
        let ordinary = plan_gate_route(&registry, &facts).unwrap();
        assert_eq!(ordinary.schema_version, IMPACT_GATE_PLAN_SCHEMA_VERSION);
        assert!(
            serde_json::to_value(&ordinary)
                .unwrap()
                .get("selectedProfile")
                .is_none()
        );
        facts.requested_profile = Some("strict".into());
        assert!(matches!(
            plan_gate_route(&registry, &facts),
            Err(GatePlanError::Profile(_))
        ));
        facts.requested_profile = None;
        facts.stage = "release".into();
        let release = plan_gate_route(&registry, &facts).unwrap();
        let inventory = full_gate_inventory(&registry).unwrap();
        assert_eq!(
            (release.required_gate_ids, release.execution_order),
            inventory
        );
    }

    #[test]
    fn native_library_pre_push_regression_rejects_aliases_and_broad_selectors() {
        let mut trusted: serde_json::Value =
            serde_json::from_slice(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let registrations = trusted["prePushRegressions"].as_array_mut().unwrap();
        registrations.push(serde_json::json!({
            "id": "native_library_fixture",
            "package": "cockpit-verification",
            "nativePlatform": "linux",
            "targetKind": "library",
            "exactTests": ["tests::owned_fixture"],
            "reason": "Check the exact Linux library test.",
            "impactInputs": ["crates/cockpit-verification/src/execution/tests.rs"],
        }));
        let serialized = serde_json::to_vec(&trusted).unwrap();
        let decoded = load_manifest(&serialized).unwrap();
        let library = decoded.pre_push_regressions.last().unwrap();
        assert_eq!(
            library.arguments(),
            [
                "test",
                "--locked",
                "-p",
                "cockpit-verification",
                "--lib",
                "--",
                "--exact",
                "tests::owned_fixture",
            ],
        );
        assert!(
            library.can_execute_on(NativeExecutionHost::from_target_facts(
                "linux", "x86_64", true
            ))
        );
        assert!(
            !library.can_execute_on(NativeExecutionHost::from_target_facts(
                "macos", "x86_64", false
            ))
        );
        assert!(
            !library.can_execute_on(NativeExecutionHost::from_target_facts(
                "windows", "x86_64", false
            ))
        );
        assert!(
            serde_json::to_value(library)
                .unwrap()
                .get("testTarget")
                .is_none()
        );
        for (key, replacement) in [
            ("testTarget", serde_json::json!("other_lib")),
            ("exactTests", serde_json::json!([])),
        ] {
            let mut invalid = trusted.clone();
            invalid["prePushRegressions"]
                .as_array_mut()
                .unwrap()
                .last_mut()
                .unwrap()[key] = replacement;
            assert!(load_manifest(&serde_json::to_vec(&invalid).unwrap()).is_err());
        }
    }

    #[test]
    fn candidate_native_provider_fixture_keeps_exact_registered_mode_and_host() {
        let fixture = serde_json::json!({
            "id": "fixture_native_governance_provider",
            "package": "cockpit-cli",
            "testTarget": "governance_integrity_fixture_tool",
            "targetKind": "native_governance_event_metadata",
            "nativePlatform": "linux",
            "reason": "Check the native provider event fixture.",
            "impactInputs": ["crates/cockpit-cli/tests/governance_integrity_fixture_tool.rs"]
        });
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let expected = manifest
            .gates
            .iter()
            .find(|gate| gate.id == "ci_governance_integrity_native_event_metadata_regression")
            .unwrap();
        let mut declaration = serde_json::from_value::<PrePushRegression>(fixture).unwrap();
        assert!(
            declaration.can_execute_on(NativeExecutionHost::from_target_facts(
                "linux", "x86_64", true
            ))
        );
        assert!(
            !declaration.can_execute_on(NativeExecutionHost::from_target_facts(
                "macos", "x86_64", false
            ))
        );
        assert_eq!(declaration.arguments(), expected.command[1..]);
        let mut candidate = manifest.clone();
        candidate.pre_push_regressions.push(declaration.clone());
        assert!(validate_manifest(&candidate).is_ok());
        declaration.native_platform = None;
        *candidate.pre_push_regressions.last_mut().unwrap() = declaration.clone();
        assert!(validate_manifest(&candidate).is_err());
        declaration.native_platform = Some(NativeEvidencePlatform::Linux);
        declaration.exact_tests.push("unrelated".into());
        *candidate.pre_push_regressions.last_mut().unwrap() = declaration;
        assert!(validate_manifest(&candidate).is_err());
    }

    #[test]
    fn canonical_candidate_checks_keep_their_local_coverage() {
        let manifest =
            load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).expect("load the shipped manifest");
        let registered = |id: &str| {
            manifest
                .gates
                .iter()
                .find(|gate| gate.id == id)
                .unwrap_or_else(|| panic!("missing native candidate registration {id}"))
        };
        let finalization = registered("workflow_resource_finalization");
        assert!(
            finalization
                .command
                .starts_with(&["cargo".into(), "test".into()]),
            "workflow_resource_finalization: register the document regression as a direct Cargo test in tests/ci/repository_gate_manifest.json, so a zero-test exit cannot satisfy the gate"
        );
        assert_eq!(
            registered(DOCUMENTATION_ACCEPTANCE_ID).candidate_deferral(),
            Some("consumes the receipt that only the gate runner's promotion gate writes")
        );
        assert!(
            registered(MANIFEST_REGRESSION_ID)
                .command
                .iter()
                .any(|argument| argument
                    == "removing_any_current_evidence_field_does_not_satisfy_the_contract"),
            "ci_manifest_regression: candidate manifest regression must run the required evidence-field rejection test"
        );
        for id in [
            WORKFLOW_CONVERGENCE_ID,
            MANIFEST_REGRESSION_ID,
            CANDIDATE_PREFLIGHT_REGRESSION_ID,
            "ci_repository_prechecks",
            WORKSPACE_CLIPPY_ID,
            DOCUMENTATION_STATUS_REGRESSION_ID,
            PROMOTION_REGRESSION_ID,
            REPOSITORY_PRECHECKS_REGRESSION_ID,
            "ci_historical_gate_applicability",
            PENDING_PARITY_REGRESSION_ID,
            QUALITY_ROUTE_REGRESSION_ID,
            WORK_ITEM_RESOLUTION_REGRESSION_ID,
            "release_action_runtime",
            "release_annotated_tag",
            "ci_release_plan_resolution_regression",
            "docs_parity_regression",
            "ci_runtime_shadow_regression",
        ] {
            let mut gate = registered(id).clone();
            assert_eq!(
                gate.candidate_deferral(),
                None,
                "candidate registration drift: {id}"
            );
            if id != "release_action_runtime" {
                gate.command.push("different-argument".into());
                assert_eq!(
                    gate.candidate_deferral(),
                    Some(if id == WORKSPACE_CLIPPY_ID {
                        "needs a built Runtime or a long-running build"
                    } else {
                        "runs Cargo build or test"
                    }),
                    "{id}"
                );
            }
        }
    }

    #[test]
    fn candidate_deferral_preserves_existing_reason_precedence() {
        let mut gate = manifest().gates.remove(0);
        for (id, command, expected) in [
            ("ordinary", &["git", "--version"][..], None),
            ("ordinary", &["cargo", "fmt"][..], None),
            (
                "performance_example",
                &["cargo", "test", "target/release", "--promotion-receipt"][..],
                Some("needs a built Runtime or a long-running build"),
            ),
            (
                "ordinary",
                &["cargo", "test", "target/release", "--promotion-receipt"][..],
                Some("runs Cargo build or test"),
            ),
            (
                "ordinary",
                &["tool", "target/release", "--promotion-receipt"][..],
                Some("needs a built Runtime"),
            ),
            (
                "ordinary",
                &["tool", "--promotion-receipt"][..],
                Some("consumes the receipt that only the gate runner's promotion gate writes"),
            ),
        ] {
            gate.id = id.into();
            gate.command = command.iter().map(|part| (*part).into()).collect();
            assert_eq!(gate.candidate_deferral(), expected, "{id} {command:?}");
        }
    }

    fn input(paths: &[&str]) -> GatePlanInput {
        GatePlanInput {
            base_revision: "a".repeat(40),
            head_revision: "b".repeat(40),
            stage: "pull_request".into(),
            risk: "normal".into(),
            changed_paths: paths.iter().map(|path| (*path).into()).collect(),
            manifest_digest: "sha256:manifest".into(),
            ..GatePlanInput::default()
        }
    }

    #[test]
    fn mixed_documentation_and_generated_records_keep_the_historical_light_policy() {
        let mut manifest = manifest();
        manifest.path_profiles.strict.push(".ai/**".into());
        let input = input(&["docs/readme.md", ".ai/decisions/observer-snapshot.json"]);
        let historical = plan_legacy_gate_route(&manifest, &input)
            .expect("plan historical route")
            .expect("documentation and generated records are in scope");
        assert_eq!(historical.selected_profile, "light");
        assert_eq!(historical.required_gate_ids, ["ci_light"]);
        assert_eq!(
            historical.path_decisions[0].reason,
            "generated lifecycle record follows documentation-only route: .ai/decisions/observer-snapshot.json"
        );
        historical.validate_legacy_python_receipt_digest().unwrap();
        assert_eq!(
            plan_gate_route(&manifest, &input).unwrap().selected_profile,
            "strict"
        );
    }

    #[test]
    fn historical_routes_preserve_risk_precedence_profiles_and_stage_floors() {
        let mut manifest = manifest();
        manifest
            .stage_floors
            .insert("merge".into(), "strict".into());
        manifest
            .stage_floors
            .insert("release".into(), "strict".into());
        let cases = [
            ("low", None, "low", "light"),
            ("routine maintenance", None, "routine maintenance", "light"),
            ("normal", Some("low"), "low", "light"),
            ("low", Some("HIGH"), "HIGH", "strict"),
            ("normal", Some("destructive"), "destructive", "strict"),
            (" Critical ", Some("low"), " Critical ", "strict"),
            (" Destructive ", Some("normal"), " Destructive ", "strict"),
            ("high", Some("critical"), "high", "strict"),
        ];
        for (requested, contract, effective, automatic_profile) in cases {
            let mut facts = input(&["docs/readme.md"]);
            facts.risk = requested.into();
            if let Some(contract) = contract {
                facts.contract_path = Some(".ai/work-items/active/example.contract.json".into());
                facts.contract_digest = Some("sha256:contract".into());
                facts.contract_risk = Some(contract.into());
            }
            let plan = plan_legacy_gate_route(&manifest, &facts).unwrap().unwrap();
            assert_eq!(plan.requested_risk, requested);
            assert_eq!(plan.risk, effective);
            assert_eq!(plan.automatic_profile, automatic_profile);
            assert_eq!(plan.selected_profile, automatic_profile);
        }

        for (stage, automatic) in [
            ("task", "light"),
            ("pre_ci", "light"),
            ("pull_request", "light"),
            ("merge", "strict"),
            ("release", "strict"),
        ] {
            let mut facts = input(&["docs/readme.md"]);
            facts.risk = "low".into();
            facts.stage = stage.into();
            for requested in ["light", "standard", "strict"] {
                facts.requested_profile = Some(requested.into());
                let observed = plan_legacy_gate_route(&manifest, &facts);
                if automatic == "strict" && requested != "strict" {
                    assert!(matches!(
                        observed,
                        Err(GatePlanError::Profile(message))
                            if message == format!(
                                "explicit profile {requested} cannot lower automatic profile strict"
                            )
                    ));
                    continue;
                }
                let plan = observed.unwrap().unwrap();
                assert_eq!(plan.stage, stage);
                assert_eq!(plan.automatic_profile, automatic);
                assert_eq!(plan.selected_profile, requested);
                assert_eq!(plan.requested_profile.as_deref(), Some(requested));
                let gates = if requested == "light" {
                    &["ci_light"][..]
                } else {
                    &["ci_light", "workspace_standard"][..]
                };
                assert_eq!(plan.required_gate_ids, gates);
                assert_eq!(plan.execution_order, gates);
            }
        }
    }

    #[test]
    fn selects_highest_path_profile_and_gate_ids_in_manifest_order() {
        let plan =
            plan_gate_route(&manifest(), &input(&["docs/readme.md", "src/lib.rs"])).expect("plan");
        assert_eq!(plan.selected_profile, "standard");
        assert_eq!(
            plan.required_gate_ids,
            vec!["ci_light", "workspace_standard"]
        );
        assert_eq!(plan.execution_order, vec!["ci_light", "workspace_standard"]);
        assert_eq!(plan.changed_paths, vec!["docs/readme.md", "src/lib.rs"]);
    }

    #[test]
    fn dependency_closure_escalates_a_route_before_execution() {
        let mut manifest = manifest();
        manifest.gates[0].minimum_profile = "strict".into();
        manifest.gates[1].minimum_profile = "standard".into();
        let plan = plan_gate_route(&manifest, &input(&["src/lib.rs"])).expect("plan");
        assert_eq!(plan.automatic_profile, "standard");
        assert_eq!(plan.selected_profile, "strict");
        assert_eq!(
            plan.required_gate_ids,
            vec!["ci_light", "workspace_standard"]
        );
        assert!(
            plan.reasons
                .iter()
                .any(|reason| reason.contains("dependency closure"))
        );
    }

    #[test]
    fn rejects_unsafe_paths_before_rule_selection() {
        let error = plan_gate_route(&manifest(), &input(&["../outside.txt"]))
            .expect_err("path must be rejected");
        assert!(matches!(error, GatePlanError::UnsafePath(_)));
    }

    #[test]
    fn impact_registry_and_receipt_omit_retired_tiers() {
        let manifest_bytes = br#"{
            "schemaVersion":3,
            "gates":[{"id":"gate","category":"ci","command":["git","--version"],"impactInputs":["docs/**"]}]
        }"#;
        let manifest = load_manifest(manifest_bytes).unwrap();
        let mut input = input(&["docs/readme.md"]);
        let gate_plan = plan_gate_route(&manifest, &input).unwrap();
        assert_eq!(gate_plan.schema_version, IMPACT_GATE_PLAN_SCHEMA_VERSION);
        let report = serde_json::to_value(&gate_plan).unwrap();
        for field in [
            "requestedProfile",
            "automaticProfile",
            "selectedProfile",
            "pathDecisions",
        ] {
            assert!(report.get(field).is_none(), "{report}");
        }
        validate_gate_plan(
            &manifest,
            &input,
            &serde_json::from_value(report.clone()).unwrap(),
        )
        .unwrap();
        let mut injected = report;
        injected["selectedProfile"] = Value::String("strict".into());
        let injected: GatePlan = serde_json::from_value(injected).unwrap();
        assert_eq!(
            injected.validate_receipt_digest(),
            Err(GatePlanError::PlanMismatch)
        );
        input.requested_profile = Some("strict".into());
        assert!(matches!(
            plan_gate_route(&manifest, &input),
            Err(GatePlanError::Profile(_))
        ));
        let mut legacy_config = manifest;
        legacy_config
            .stage_floors
            .insert("release".into(), "light".into());
        assert!(matches!(
            validate_manifest(&legacy_config),
            Err(GatePlanError::Manifest(_))
        ));
    }

    #[test]
    fn impact_receipt_rejects_each_legacy_tier_even_with_recomputed_digest() {
        let manifest = load_manifest(br#"{"schemaVersion":3,"gates":[{"id":"gate","category":"ci","command":["git","--version"],"impactInputs":["docs/**"]}]}"#).unwrap();
        let original = plan_gate_route(&manifest, &input(&["docs/readme.md"])).unwrap();
        assert_eq!(original.schema_version, IMPACT_GATE_PLAN_SCHEMA_VERSION);
        original.validate_receipt_digest().unwrap();
        let mut variants = Vec::new();
        let mut requested = original.clone();
        requested.requested_profile = Some("strict".into());
        variants.push(requested);
        let mut automatic = original.clone();
        automatic.automatic_profile = "strict".into();
        variants.push(automatic);
        let mut selected = original.clone();
        selected.selected_profile = "strict".into();
        variants.push(selected);
        let mut decisions = original.clone();
        decisions.path_decisions.push(PathDecision {
            path: "docs/readme.md".into(),
            profile: "strict".into(),
            reason: "synthetic legacy".into(),
        });
        variants.push(decisions);
        for mut injected in variants {
            injected.receipt_digest = canonical_digest_without_receipt(&injected).unwrap();
            assert_eq!(
                injected.validate_receipt_digest(),
                Err(GatePlanError::PlanMismatch)
            );
        }

        let recomputed = std::cell::Cell::new(false);
        let result = validate_gate_plan_receipt_digest!(
            compare: gate_plan_exact_eq,
            schema: IMPACT_GATE_PLAN_SCHEMA_VERSION => IMPACT_GATE_PLAN_SCHEMA_VERSION,
            requested_profile: Some("strict"), automatic_profile_len: 0usize,
            path_decisions_len: 0usize, selected_profile_len: 0usize, zero: 0usize,
            supplied: "sealed", recomputed: { recomputed.set(true); Ok("sealed") },
            mismatch: GatePlanError::PlanMismatch,
        );
        assert_eq!(result, Err(GatePlanError::PlanMismatch));
        assert!(!recomputed.get());
    }

    #[test]
    fn release_selection_does_not_depend_on_development_tiers() {
        let mut manifest = manifest();
        manifest
            .stage_floors
            .insert("release".into(), "light".into());
        let mut input = input(&["docs/readme.md"]);
        input.stage = "release".into();
        let plan = plan_gate_route(&manifest, &input).unwrap();
        let (registered, order) = full_gate_inventory(&manifest).unwrap();
        assert_eq!(plan.required_gate_ids, registered);
        assert_eq!(plan.execution_order, order);
    }

    #[test]
    fn receipt_digest_is_stable_and_validation_reuses_same_facts() {
        let manifest = manifest();
        let input = input(&["docs/readme.md"]);
        let plan = plan_gate_route(&manifest, &input).expect("plan");
        validate_gate_plan(&manifest, &input, &plan).expect("same facts validate");
        let mut changed = input.clone();
        changed.changed_paths = vec!["src/lib.rs".into()];
        assert_eq!(
            validate_gate_plan(&manifest, &changed, &plan),
            Err(GatePlanError::PlanMismatch)
        );
    }

    #[test]
    fn manifest_dependencies_are_known_unique_and_acyclic() {
        let mut unknown = manifest();
        unknown.gates[1].depends_on = vec!["missing_gate".into()];
        assert!(matches!(
            validate_manifest(&unknown),
            Err(GatePlanError::Manifest(detail)) if detail.contains("unknown gate")
        ));

        let mut later = manifest();
        later.gates[1].depends_on = Vec::new();
        later.gates[0].depends_on = vec!["workspace_standard".into()];
        assert!(validate_manifest(&later).is_ok());

        let mut cycle = manifest();
        cycle.gates[0].depends_on = vec!["workspace_standard".into()];
        cycle.gates[1].depends_on = vec!["ci_light".into()];
        assert!(matches!(
            validate_manifest(&cycle),
            Err(GatePlanError::Manifest(detail)) if detail.contains("acyclic")
        ));

        let mut profile_conditional = manifest();
        profile_conditional.gates[0].minimum_profile = "light".into();
        profile_conditional.gates[1].minimum_profile = "standard".into();
        profile_conditional.gates[1].depends_on = vec!["ci_light".into()];
        assert!(validate_manifest(&profile_conditional).is_ok());
    }

    #[test]
    fn lifecycle_boundary_rejects_future_or_stale_states() {
        let invalid = serde_json::json!({"state":"closed"});
        assert!(matches!(
            validate_lifecycle_summary(&invalid),
            Err(GatePlanError::LifecycleInvalid(_))
        ));
        let stale = serde_json::json!({"state":"implementation_active","failedGate":"x"});
        assert!(matches!(
            validate_lifecycle_summary(&stale),
            Err(GatePlanError::LifecycleStale(_))
        ));
    }
}
