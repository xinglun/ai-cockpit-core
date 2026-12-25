use super::bounded_child::{ChildFailure, Deadline};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub(super) struct Progress {
    target: PathBuf,
    binding: Value,
    deadline: Deadline,
    native: Vec<String>,
    proofs: Vec<String>,
}

impl Progress {
    pub(super) fn start(target: &Path, binding: Value, deadline: Deadline) -> Result<Self> {
        let progress = Self {
            target: target.to_path_buf(),
            binding,
            deadline,
            native: Vec::new(),
            proofs: Vec::new(),
        };
        progress.persist_partial("running", Value::Null, Value::Null)?;
        Ok(progress)
    }

    pub(super) fn phase<T>(
        &self,
        phase: &str,
        unit: &str,
        operation: impl FnOnce(Deadline) -> Result<T>,
    ) -> Result<T> {
        let deadline = self.deadline;
        let current = json!({"phase":phase,"unit":unit});
        let elapsed = || ChildFailure {
            operation: phase.into(),
            reason: "phase_deadline",
            direct_reaped: None,
        };
        let result = if deadline.reached() {
            Err(elapsed().into())
        } else {
            self.persist_partial("running", current.clone(), Value::Null)?;
            operation(deadline).and_then(|value| {
                if deadline.reached() {
                    Err(elapsed().into())
                } else {
                    Ok(value)
                }
            })
        };
        match result {
            Ok(value) => Ok(value),
            Err(error) => {
                let failure = error.downcast_ref::<ChildFailure>();
                let status = json!({
                    "phase": phase,
                    "unit": unit,
                    "operation": failure.map(|failure| &failure.operation),
                    "reason": failure.map_or("phase_failed", |failure| failure.reason),
                    "directChildReaped": failure.and_then(|failure| failure.direct_reaped),
                    "descendantCleanupConfirmed": false,
                });
                self.persist_partial("failed", current, status)
                    .context(error.to_string())?;
                Err(error)
            }
        }
    }

    pub(super) fn bind_verified_source(&mut self, source_files: Value, route_digest: Value) {
        self.binding["bindingState"] = json!("verified");
        self.binding["sourceFiles"] = source_files;
        self.binding["routeReceiptDigest"] = route_digest;
    }

    pub(super) fn native_complete(&mut self, id: &str) {
        self.native.push(id.into());
    }

    pub(super) fn proof_complete(&mut self, key: &str) {
        self.proofs.push(key.into());
    }

    fn persist_partial(&self, state: &str, current: Value, failure: Value) -> Result<()> {
        let mut report = self.binding.clone();
        report["state"] = json!(state);
        report["complete"] = json!(false);
        report["completedNativeGateIds"] = json!(self.native);
        report["completedProofIds"] = json!(self.proofs);
        report["currentPhase"] = current;
        report["failure"] = failure;
        self.write_report(&report, state != "running")
    }

    pub(super) fn persist(&self, report: &Value) -> Result<()> {
        self.write_report(report, true)
    }

    fn write_report(&self, report: &Value, sync: bool) -> Result<()> {
        let mut out = tempfile::NamedTempFile::new_in(&self.target)?;
        serde_json::to_writer_pretty(out.as_file_mut(), report)?;
        if sync {
            out.as_file().sync_all()?;
        }
        out.persist(self.target.join("hci-governance-proof.json"))?;
        Ok(())
    }
}
