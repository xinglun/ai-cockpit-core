use cockpit_core::Digest;

use crate::gate_plan::{
    GatePlanError, canonical_execution_order, full_gate_inventory, load_manifest,
};
use crate::incremental_impact::{ChangedPath, SelectionMode, select_manifest_development_gates};

use cockpit_protocol::ReleasePublishTarget;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiagnosticSource<'a> {
    pub source_sha: &'a str,
    pub base_sha: &'a str,
    pub workflow_sha: &'a str,
    pub requested_target: &'a str,
    pub observed_target: &'a str,
}

#[derive(Clone, Copy, Debug)]
pub enum DiagnosticScope<'a> {
    Ordinary {
        verified_changes: Option<&'a [ChangedPath]>,
    },
    ReleaseTests,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiagnosticGatePlan<'a> {
    source: DiagnosticSource<'a>,
    manifest_digest: Digest,
    release_tests: bool,
    selection: SelectionMode,
    gate_ids: Vec<String>,
    execution_order: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum DiagnosticPlanError {
    #[error("diagnostic verification requires full pinned source, base and workflow revisions")]
    InvalidRevision,
    #[error("unsupported diagnostic native target")]
    UnsupportedTarget,
    #[error("requested diagnostic target does not match the observed native target")]
    TargetMismatch,
    #[error("diagnostic execution roster differs from the registered plan")]
    RosterMismatch,
    #[error(transparent)]
    Manifest(#[from] GatePlanError),
}

fn pinned_revision(revision: &str) -> bool {
    revision.len() == 40
        && revision.bytes().any(|byte| byte != b'0')
        && revision
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub fn compile<'a>(
    manifest_bytes: &[u8],
    source: DiagnosticSource<'a>,
    scope: DiagnosticScope<'_>,
) -> Result<DiagnosticGatePlan<'a>, DiagnosticPlanError> {
    if ![source.source_sha, source.base_sha, source.workflow_sha]
        .into_iter()
        .all(pinned_revision)
    {
        return Err(DiagnosticPlanError::InvalidRevision);
    }
    if source
        .requested_target
        .parse::<ReleasePublishTarget>()
        .is_err()
        || source
            .observed_target
            .parse::<ReleasePublishTarget>()
            .is_err()
    {
        return Err(DiagnosticPlanError::UnsupportedTarget);
    }
    if source.requested_target != source.observed_target {
        return Err(DiagnosticPlanError::TargetMismatch);
    }
    let manifest = load_manifest(manifest_bytes)?;
    let (all, canonical_order) = full_gate_inventory(&manifest)?;
    let (selection, gate_ids, execution_order) = match scope {
        DiagnosticScope::Ordinary {
            verified_changes: Some(changes),
        } => {
            let selected = select_manifest_development_gates(&manifest, &all, changes, false);
            let order = canonical_execution_order(&manifest, &selected.gate_ids);
            (selected.mode, selected.gate_ids, order)
        }
        DiagnosticScope::Ordinary {
            verified_changes: None,
        }
        | DiagnosticScope::ReleaseTests => (SelectionMode::Full, all, canonical_order),
    };
    Ok(DiagnosticGatePlan {
        source,
        manifest_digest: Digest::sha256_bytes(manifest_bytes),
        release_tests: matches!(scope, DiagnosticScope::ReleaseTests),
        selection,
        gate_ids,
        execution_order,
    })
}

impl<'a> DiagnosticGatePlan<'a> {
    pub fn source(&self) -> DiagnosticSource<'a> {
        self.source
    }

    pub fn manifest_digest(&self) -> &Digest {
        &self.manifest_digest
    }

    pub fn release_tests(&self) -> bool {
        self.release_tests
    }

    pub fn selection(&self) -> SelectionMode {
        self.selection
    }

    pub fn gate_ids(&self) -> &[String] {
        &self.gate_ids
    }

    pub fn execution_order(&self) -> &[String] {
        &self.execution_order
    }

    pub fn verify_roster(
        &self,
        ids: &[String],
        order: &[String],
    ) -> Result<(), DiagnosticPlanError> {
        if self.gate_ids != ids || self.execution_order != order {
            return Err(DiagnosticPlanError::RosterMismatch);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
