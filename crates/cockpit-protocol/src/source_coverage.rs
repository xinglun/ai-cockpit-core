use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceCoverageGap {
    pub path: String,
    pub uncovered_lines: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceCoverageUnavailable {
    NoRuntimeImpact,
    NoMatchingVerification,
    SourceUnconfirmed,
    CollectionFailed,
    InvalidReport,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum SourceCoverageAdvisory {
    NotMeasured {
        reason: SourceCoverageUnavailable,
    },
    Measured {
        workspace: bool,
        packages: Vec<String>,
        measured_changed_files: usize,
        changed_files_with_gaps: usize,
        gaps: Vec<SourceCoverageGap>,
        elapsed_ms: u64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        required_scenarios_without_declared_check: Vec<String>,
    },
}
