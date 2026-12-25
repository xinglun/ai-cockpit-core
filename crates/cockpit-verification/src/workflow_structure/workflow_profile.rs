use serde::Deserialize;
use std::sync::LazyLock;

pub const PROFILE_PATH: &str = "tests/ci/release-platform-profile.json";
const COMMITTED: &str = include_str!("../../../../tests/ci/release-platform-profile.json");
const RUST_TOOLCHAIN: &str = include_str!("../../../../rust-toolchain.toml");

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Platform {
    pub target: String,
    pub os: String,
    pub architecture: String,
    pub runner_image: String,
    pub extension: String,
    pub helper_artifact: String,
    pub helper_binary: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HistoricalRunner {
    pub target: String,
    pub os: String,
    pub architecture: String,
    pub runner_image: String,
    pub extension: String,
    pub helper_artifact: String,
    pub helper_binary: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EvidenceNames {
    pub native_preflight: String,
    pub native_result: String,
    pub native_diagnostics: String,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Budgets {
    pub build_mac_minutes: u16,
    pub build_linux_minutes: u16,
    pub build_windows_minutes: u16,
    pub native_default_job_minutes: u16,
    pub native_default_step_minutes: u16,
    pub native_intel_job_minutes: u16,
    pub native_intel_step_minutes: u16,
    pub homebrew_smoke_minutes: u16,
    pub workspace_default_owner_seconds: u64,
    pub workspace_intel_owner_seconds: u64,
    pub release_workspace_workers: usize,
    pub ordinary_public_workers: usize,
    pub ordinary_default_workers: usize,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkflowProfile {
    pub schema_version: u16,
    pub current: Vec<Platform>,
    pub historical_through: String,
    pub historical_runner_images: Vec<HistoricalRunner>,
    pub budgets: Budgets,
    pub evidence_names: EvidenceNames,
}

pub const TARGET_ORDER: [&str; 5] = [
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-pc-windows-msvc",
];

impl WorkflowProfile {
    pub fn from_source(source: &str) -> Result<Self, String> {
        let value: Self = serde_json::from_str(source).map_err(|e| e.to_string())?;
        if value.schema_version != 1
            || value.current.len() != TARGET_ORDER.len()
            || value.historical_runner_images.len() != TARGET_ORDER.len()
            || value.budgets.homebrew_smoke_minutes == 0
        {
            return Err("invalid release platform profile shape".into());
        }
        let mut runners = std::collections::BTreeSet::new();
        for target in TARGET_ORDER {
            let entries = value
                .current
                .iter()
                .filter(|entry| entry.target == target)
                .collect::<Vec<_>>();
            let [entry] = entries.as_slice() else {
                return Err(format!("missing or duplicate platform {target}"));
            };
            let (arch, os) = target.split_once('-').ok_or("malformed stable target")?;
            let expected_arch = if arch == "aarch64" { "arm64" } else { arch };
            let expected_os = if os == "apple-darwin" {
                "macos"
            } else if os == "pc-windows-msvc" {
                "windows"
            } else {
                "linux"
            };
            let expected_extension = if expected_os == "windows" {
                "zip"
            } else {
                "tar.gz"
            };
            let artifact_os = if expected_os == "linux" {
                "ubuntu"
            } else {
                expected_os
            };
            if entry.architecture != expected_arch
                || entry.os != expected_os
                || entry.extension != expected_extension
                || entry.helper_artifact != format!("{artifact_os}-{expected_arch}")
                || entry.helper_binary
                    != if expected_os == "windows" {
                        "cockpit-release.exe"
                    } else {
                        "cockpit-release"
                    }
                || !entry.runner_image.starts_with(&format!("{artifact_os}-"))
                || entry.runner_image.contains("latest")
                || (expected_os == "macos"
                    && entry.runner_image.ends_with("-intel") != (arch == "x86_64"))
                || (expected_os == "linux"
                    && entry.runner_image.ends_with("-arm") != (arch == "aarch64"))
                || !runners.insert(&entry.runner_image)
            {
                return Err(format!("invalid platform identity or budget for {target}"));
            }
            if value
                .historical_runner_images
                .iter()
                .filter(|historical| historical.target == target)
                .count()
                != 1
            {
                return Err(format!("invalid historical runner profile for {target}"));
            }
        }
        let budget = &value.budgets;
        if [
            budget.build_mac_minutes,
            budget.build_linux_minutes,
            budget.build_windows_minutes,
            budget.native_default_step_minutes,
            budget.native_intel_step_minutes,
        ]
        .contains(&0)
            || budget.native_default_job_minutes <= budget.native_default_step_minutes
            || budget.native_intel_job_minutes <= budget.native_intel_step_minutes
            || budget.workspace_default_owner_seconds == 0
            || budget.workspace_intel_owner_seconds == 0
            || budget.workspace_default_owner_seconds
                >= u64::from(budget.native_default_step_minutes) * 60
            || budget.workspace_intel_owner_seconds
                >= u64::from(budget.native_intel_step_minutes) * 60
            || [
                budget.release_workspace_workers,
                budget.ordinary_public_workers,
                budget.ordinary_default_workers,
            ]
            .contains(&0)
        {
            return Err("invalid platform execution budget".into());
        }
        let evidence = &value.evidence_names;
        if !evidence
            .native_preflight
            .contains("${{ github.run_attempt }}")
            || [&evidence.native_result, &evidence.native_diagnostics]
                .iter()
                .any(|name| {
                    !name.contains("${{ github.run_attempt }}")
                        || !name.contains("${{ matrix.target }}")
                })
            || evidence.native_result == evidence.native_diagnostics
        {
            return Err("release native evidence must bind attempt and target".into());
        }
        Ok(value)
    }

    pub fn platform(&self, target: &str) -> &Platform {
        self.current
            .iter()
            .find(|entry| entry.target == target)
            .expect("known validated platform")
    }

    pub fn ordered(&self) -> impl Iterator<Item = &Platform> {
        TARGET_ORDER.map(|target| self.platform(target)).into_iter()
    }

    pub fn build_timeout_expression(&self) -> String {
        format!(
            "${{{{ (matrix.target == '{}' || matrix.target == '{}') && {} || (matrix.target == '{}' || matrix.target == '{}') && {} || {} }}}}",
            TARGET_ORDER[2],
            TARGET_ORDER[3],
            self.budgets.build_mac_minutes,
            TARGET_ORDER[0],
            TARGET_ORDER[1],
            self.budgets.build_linux_minutes,
            self.budgets.build_windows_minutes
        )
    }

    pub fn native_timeout_expression(&self, step: bool) -> String {
        let (intel, default) = if step {
            (
                self.budgets.native_intel_step_minutes,
                self.budgets.native_default_step_minutes,
            )
        } else {
            (
                self.budgets.native_intel_job_minutes,
                self.budgets.native_default_job_minutes,
            )
        };
        format!(
            "${{{{ matrix.target == '{}' && {intel} || {default} }}}}",
            TARGET_ORDER[3]
        )
    }
}

pub static PROFILE: LazyLock<WorkflowProfile> = LazyLock::new(|| {
    WorkflowProfile::from_source(COMMITTED).expect("valid committed release platform profile")
});

pub fn rust_channel() -> &'static str {
    RUST_TOOLCHAIN
        .lines()
        .find_map(|line| line.trim().strip_prefix("channel = \"")?.strip_suffix('"'))
        .expect("committed Rust toolchain version")
}
