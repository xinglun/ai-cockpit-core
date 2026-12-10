use cockpit_core::Digest;
use serde::Serialize;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveDisposition {
    Archived,
    Superseded,
    Retired,
    Replaced,
}

pub struct VerifiedArchiveFacts {
    pub work_item_id: String,
    pub disposition: ArchiveDisposition,
    pub manifest_digest: Digest,
    pub historical_run: Option<VerifiedHistoricalRun>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoricalCoverage {
    RecordedExecutionOnly,
    ValidatedCoverageManifest,
}

pub struct VerifiedHistoricalRun {
    pub coverage: HistoricalCoverage,
    pub receipt_digest: Digest,
    pub source_snapshot_digest: Digest,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveExperience {
    work_item_id: String,
    archive_disposition: ArchiveDisposition,
    archive_evidence: EvidenceReference,
    #[serde(skip_serializing_if = "Option::is_none")]
    historical_verification: Option<HistoricalVerification>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct EvidenceReference {
    path: String,
    digest: Digest,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoricalVerification {
    source_snapshot_digest: Digest,
    coverage: HistoricalCoverage,
    evidence: EvidenceReference,
}

pub fn project(facts: VerifiedArchiveFacts) -> ArchiveExperience {
    let id = facts.work_item_id;
    ArchiveExperience {
        archive_disposition: facts.disposition,
        archive_evidence: EvidenceReference {
            path: format!(".ai/work-items/archive/{id}.archive.json"),
            digest: facts.manifest_digest,
        },
        historical_verification: facts.historical_run.map(|run| HistoricalVerification {
            source_snapshot_digest: run.source_snapshot_digest,
            coverage: run.coverage,
            evidence: EvidenceReference {
                path: format!(".ai/evidence/{id}.verification.json"),
                digest: run.receipt_digest,
            },
        }),
        work_item_id: id,
    }
}

pub const DEFAULT_EXPERIENCE_LIMIT: usize = 10;
pub const MAX_EXPERIENCE_LIMIT: usize = 50;

pub struct ArchiveExperienceQuery {
    pub work_item_id: Option<String>,
    pub context_work_item_id: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveExperienceResult {
    pub schema_version: u32,
    pub repository_id: String,
    pub query_head: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_work_item_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_contract_digest: Option<Digest>,
    pub coverage: ExperienceCoverage,
    pub records: Vec<ArchiveExperience>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExperienceCoverage {
    pub state: CoverageState,
    pub examined_count: usize,
    pub unavailable_count: usize,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageState {
    Complete,
    Partial,
}
