use cockpit_core::{Digest, file_size_policy::FileSizeDisposition};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepositoryFileSizeReport {
    pub candidate: String,
    pub comparison_base: String,
    pub policy_digest: Digest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    pub blocked: usize,
    pub warnings: usize,
    pub advisory_red: usize,
    pub grandfathered: usize,
    pub findings: Vec<RepositoryFileSizeFinding>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RepositoryFileSizeFinding {
    pub path: String,
    pub bytes: u64,
    pub limit_bytes: u64,
    pub green_max_bytes: u64,
    pub disposition: FileSizeDisposition,
}

impl std::fmt::Display for RepositoryFileSizeReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(reason) = &self.unavailable {
            return write!(
                f,
                "file-size check unavailable; not blocked (report-only): {reason}"
            );
        }
        if self.blocked == 0 {
            write!(
                f,
                "file-size check: {} warnings, {} reported red, {} existing debt; not blocked",
                self.warnings, self.advisory_red, self.grandfathered
            )?;
        } else {
            write!(
                f,
                "🔴 file-size check blocked ({}); split the affected files and rerun the same work item",
                self.blocked
            )?;
        }
        for item in &self.findings {
            write!(
                f,
                "; {}: {} bytes (limit {}, green <= {}, {:?})",
                item.path, item.bytes, item.limit_bytes, item.green_max_bytes, item.disposition
            )?;
        }
        Ok(())
    }
}
