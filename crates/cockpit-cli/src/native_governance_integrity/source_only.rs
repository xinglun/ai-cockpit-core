use anyhow::{Result, ensure};
use cockpit_repository::{
    is_source_only_governance_repository, pending_parity::source_only_registry_findings,
    source_only_governance_ledger_findings,
};
use serde_json::Value;
use std::path::Path;

use super::{GovernanceRecords, extend_workspace_and_adapter_findings, observe_workspace_version};

pub(super) struct ObservedSourceOnlyRoot<'a>(&'a Path);

impl<'a> ObservedSourceOnlyRoot<'a> {
    pub(super) fn observe(repository: &'a Path) -> Result<Self> {
        ensure!(
            repository.is_dir() && is_source_only_governance_repository(repository),
            "source-only governance integrity requires an unattached repository"
        );
        Ok(Self(repository))
    }

    pub(super) fn read_registry(self) -> SourceOnlyObservation<'a> {
        let registry_findings = source_only_registry_findings(self.0);
        SourceOnlyObservation {
            root: self,
            registry_findings,
        }
    }
}

pub(super) struct SourceOnlyObservation<'a> {
    root: ObservedSourceOnlyRoot<'a>,
    registry_findings: Vec<Value>,
}

impl SourceOnlyObservation<'_> {
    #[cfg(any(target_os = "linux", all(test, unix)))]
    pub(super) fn complete_with_locked_metadata(
        self,
        metadata: &[u8],
        lock: &[u8],
    ) -> Result<(
        cockpit_release::version_consistency::WorkspaceVersion,
        GovernanceRecords,
    )> {
        use anyhow::Context;
        let metadata_root: Value =
            serde_json::from_slice(metadata).context("read observed Cargo metadata")?;
        let workspace_root = metadata_root["workspace_root"]
            .as_str()
            .context("observed Cargo metadata does not identify the workspace root")?;
        ensure!(
            Path::new(workspace_root).canonicalize()? == self.root.0,
            "observed Cargo metadata belongs to another workspace"
        );
        let version = cockpit_release::version_consistency::validate_observed_workspace_versions(
            metadata,
            std::str::from_utf8(lock).context("observed Cargo.lock is not UTF-8")?,
        )?;
        Ok((version, self.complete(false)?))
    }

    pub(super) fn workspace_version(&self) -> (String, Option<String>) {
        observe_workspace_version(self.root.0)
    }

    pub(super) fn complete(self, metadata_unavailable: bool) -> Result<GovernanceRecords> {
        let mut findings = self.registry_findings;
        findings.extend(
            source_only_governance_ledger_findings(self.root.0)
                .map_err(|error| anyhow::anyhow!("read governance parity rows: {error}"))?,
        );
        extend_workspace_and_adapter_findings(self.root.0, &mut findings, metadata_unavailable)?;
        Ok(GovernanceRecords {
            findings,
            inventory: Vec::new(),
            problems: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository_gate_report::{
        GovernanceIntegrityRequest, finalize_governance_integrity_report,
    };
    use std::fs;

    fn source_fixture(root: &Path, metadata: &str) {
        fs::create_dir_all(root.join(".ai")).unwrap();
        fs::write(root.join(".ai/README.md"), "# Source-only fixture\n").unwrap();
        fs::create_dir_all(root.join("docs/reference")).unwrap();
        fs::write(
            root.join("docs/reference/pending-parity-registry.json"),
            b"{",
        )
        .unwrap();
        for path in cockpit_verification::parity_inputs::PARITY_PAGES
            .iter()
            .take(2)
        {
            fs::write(root.join(path), "# Parity fixture\n").unwrap();
        }
        fs::write(root.join("cargo-metadata.json"), metadata).unwrap();
    }

    fn report(
        root: &Path,
        report_name: &str,
        records: GovernanceRecords,
        version: String,
        error: Option<String>,
    ) -> (i32, Value) {
        let report_path = root.join(report_name);
        let exit = finalize_governance_integrity_report(GovernanceIntegrityRequest {
            report_path: report_path.clone(),
            repository: None,
            documentation_policy_state: "not_applicable_unattached".into(),
            current_cycle_start: None,
            current_release: version,
            findings: records.findings,
            inventory: records.inventory,
            problems: records.problems,
            metadata_error: error,
        })
        .unwrap();
        (
            exit,
            serde_json::from_slice(&fs::read(report_path).unwrap()).unwrap(),
        )
    }

    #[test]
    fn source_observation_keeps_original_report_version_findings_and_failure() {
        for metadata in [r#"{"packages":[{"source":null,"version":"1.2.3"}]}"#, "{"] {
            let root = tempfile::tempdir().unwrap();
            let repository = root.path();
            source_fixture(repository, metadata);
            let (old_version, old_error) = match super::super::current_release(repository) {
                Ok(version) => (version, None),
                Err(error) => ("unknown".into(), Some(format!("{error:#}"))),
            };
            let mut old_findings = source_only_registry_findings(repository);
            old_findings.extend(source_only_governance_ledger_findings(repository).unwrap());
            if old_error.is_some() {
                old_findings.push(serde_json::json!({
                    "workItemId": "repository", "code": "unknown_problem",
                    "path": "cargo-metadata", "severity": "error"
                }));
            }
            old_findings.extend(super::super::adapter_integrity::findings(repository).unwrap());
            let old = report(
                repository,
                "legacy.json",
                GovernanceRecords {
                    findings: old_findings,
                    inventory: Vec::new(),
                    problems: Vec::new(),
                },
                old_version,
                old_error,
            );
            let observed = ObservedSourceOnlyRoot::observe(repository)
                .unwrap()
                .read_registry();
            let (version, error) = observed.workspace_version();
            let records = observed.complete(error.is_some()).unwrap();
            let new = report(repository, "new.json", records, version, error);
            assert_eq!(old, new);
            let findings = new.1["findings"].as_array().unwrap();
            assert!(
                findings
                    .iter()
                    .any(|f| f["code"] == "invalid_pending_parity_registry")
            );
            assert!(
                findings
                    .iter()
                    .any(|f| f["code"] == "missing_parity_document")
            );
            assert_eq!(
                findings.iter().any(|f| f["code"] == "unknown_problem"),
                metadata == "{"
            );
        }
    }

    #[test]
    fn source_only_role_refuses_attached_or_non_repository_shape_before_observation() {
        let root = tempfile::tempdir().unwrap();
        let repository = root.path();
        assert!(ObservedSourceOnlyRoot::observe(repository).is_ok());
        assert!(ObservedSourceOnlyRoot::observe(&repository.join("absent")).is_err());
        fs::create_dir_all(repository.join(".ai/work-items")).unwrap();
        assert!(ObservedSourceOnlyRoot::observe(repository).is_err());
    }
}

#[cfg(all(test, unix))]
mod diagnostic_source;
