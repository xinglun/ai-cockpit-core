use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, ensure};
use serde_json::Value;

use crate::{
    adopter_cleanup as cleanup, adopter_cleanup_evidence as evidence,
    adopter_phase_progress as phase, adopter_platform, adopter_result_summary as summary,
    staged_acceptance_checksums::{self, ChecksumMode},
};

use super::{CleanupTarget, Entry, PriorRecovery, State, now, read_value, regular};

pub(super) fn finish(entry: &Entry, state: &State, mut status: u8, reason: Option<String>) -> u8 {
    let output: &::std::path::PathBuf = &entry.inputs.output;
    let progress = sidecar(state, "install-acceptance-progress.json");
    let archive = sidecar(state, "install-handoff.json");
    let close = sidecar(state, "install-close-binding.json");
    let current_phase = text(&progress, "currentPhase").unwrap_or_else(|| "prepare".into());
    let mut reason = reason.or_else(|| text(&progress, "failureReason"));
    if status != 0 {
        if reason.is_none() {
            reason = Some(format!("command exited with status {status}"));
        }
        if let Some(failure) = &state.early_failure {
            if let Err(error) = phase::write_unbound_failure_receipt(
                &output.join("phase-failure.json"),
                failure.phase,
                failure.kind,
                failure.code,
                reason.as_deref().unwrap_or_default(),
                entry.attempt,
                &output.join("phase-identity.json"),
            ) {
                eprintln!("adopter acceptance failure receipt could not be persisted: {error:#}");
                status = 1;
            }
        } else {
            let kind = failure_kind(status);
            if let Err(error) = record_failure(
                entry,
                state,
                "",
                &current_phase,
                &kind,
                reason.as_deref().unwrap_or_default(),
            ) {
                eprintln!("{error:#}");
                reason = text(
                    &read_optional(&output.join("phase-failure.json")),
                    "diagnostic",
                )
                .or(reason);
                status = 1;
            }
        }
    }

    let report = summary::Inputs {
        output: output.clone(),
        steps_jsonl: state
            .root
            .as_ref()
            .map(|root| root.path.join("steps.jsonl"))
            .filter(|path| fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0)),
        exit_code: status,
        started_at: entry.started_at.clone(),
        finished_at: now(),
        release_published: progress["releasePublished"] == true,
        staged_candidate: progress["stagedCandidate"] == true,
        repository: entry.inputs.repository.clone(),
        tag: entry.inputs.tag.clone(),
        target: entry.inputs.target.clone(),
        rust_toolchain: state.rust_toolchain.clone(),
        runtime_version: text(&progress, "runtimeVersion"),
        runtime_digest: text(&progress, "runtimeDigest"),
        repository_id: text(&archive, "repositoryId"),
        source_repository_id: Some(entry.source_repository_id.clone()),
        close_decision_validated: close["validated"] == true,
        close_decision_work_item: text(&close, "workItemId"),
        close_decision_repository_id: text(&close, "repositoryId"),
        close_decision_digest: text(&close, "decisionDigest"),
        close_decision_path: text(&close, "artifactPath"),
        failure_reason: reason,
        write_initial_checksums: true,
    };
    if let Err(error) = summary::write_report(&report) {
        eprintln!("acceptance receipt write failed: {error:#}");
        status = 1;
    }
    if let Err(error) = staged_acceptance_checksums::run(output, ChecksumMode::Write) {
        eprintln!("initial checksum receipt write failed: {error}");
        status = 1;
    }

    let (cleanup_report, cleanup_passed) = remove_current(state);
    if !cleanup_passed {
        let diagnostic = format!("cleanup failed: {}", cleanup_report.reason);
        if !state.prior.failed
            && let Err(error) = record_failure(
                entry,
                state,
                "close",
                &current_phase,
                "cleanup",
                &diagnostic,
            )
        {
            eprintln!("{error:#}");
        }
        eprintln!(
            "adopter acceptance cleanup failed: {}",
            cleanup_report.reason
        );
        status = 1;
    }

    if let Some(interrupted) = adopter_platform::interruption_status()
        && status == 0
    {
        status = interrupted;
        let diagnostic = format!("command exited with status {status}");
        if let Err(error) = record_failure(
            entry,
            state,
            "",
            &current_phase,
            "interruption",
            &diagnostic,
        ) {
            eprintln!("{error:#}");
            status = 1;
        }
        if let Err(error) = evidence::mark_failed(&output.join("acceptance.json"), &diagnostic) {
            eprintln!("acceptance receipt write failed: {error:#}");
            status = 1;
        }
    }

    let target = state.root.as_ref().or(state.prior.target.as_ref());
    let flags = evidence::EvidenceInputs {
        output: output.clone(),
        state: if cleanup_passed {
            evidence::CleanupState::Passed
        } else {
            evidence::CleanupState::Failed
        },
        reason: cleanup_report.reason,
        removed: cleanup_report.removed,
        validated: cleanup_report.validated || cleanup_report.removed,
        target_path: target
            .map(|v| v.path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        target_parent: target
            .map(|v| v.parent.to_string_lossy().into_owned())
            .unwrap_or_default(),
        target_basename: target.map(|v| v.basename.clone()).unwrap_or_default(),
        target_identity: target.map(|v| v.device_inode.clone()).unwrap_or_default(),
        prior_state: if state.prior.state.is_empty() {
            "not_attempted"
        } else {
            state.prior.state
        }
        .into(),
        prior_reason: state.prior.reason.clone(),
    };
    if let Err(error) = evidence::record(evidence::Inputs {
        evidence: flags,
        scope: entry.scope,
        finalize: true,
        close_ready: status == 0,
        attempt: entry.attempt,
    }) {
        eprintln!("{error:#}");
        status = 1;
    }
    status
}

pub(super) fn remove_current(state: &State) -> (cleanup::Report, bool) {
    if state.prior.failed {
        return (
            cleanup::Report {
                reason: state.prior.reason.clone(),
                ..cleanup::Report::default()
            },
            false,
        );
    }
    let Some(target) = &state.root else {
        return (
            cleanup::Report {
                validated: true,
                removed: true,
                reason: "run_root was never created".into(),
            },
            true,
        );
    };
    let (report, removal) = cleanup::cleanup(&cleanup::Inputs {
        parent: target.parent.clone(),
        root: target.path.clone(),
        device_inode: target.device_inode.clone(),
        report: true,
    });
    if let Err(error) = &removal {
        eprintln!("{error:#}");
    }
    (report, removal.is_ok())
}

pub(super) fn recover_prior(entry: &Entry) -> PriorRecovery {
    let prior = read_optional(&entry.inputs.output.join("cleanup.json"));
    if prior["state"] != "failed" {
        return PriorRecovery::default();
    }
    let target = match prior_target(&prior["target"]) {
        Ok(target) => target,
        Err(error) => {
            return PriorRecovery {
                failed: true,
                state: "blocked",
                reason: error.to_string(),
                target: None,
            };
        }
    };
    let result = recover_target(entry, &target);
    if let Err(error) = result {
        return PriorRecovery {
            failed: true,
            state: "blocked",
            reason: error.to_string(),
            target: Some(target),
        };
    }
    PriorRecovery {
        failed: false,
        state: "passed",
        reason: "prior validated run_root was removed before resuming acceptance".into(),
        target: Some(target),
    }
}

fn prior_target(value: &Value) -> Result<CleanupTarget> {
    Ok(CleanupTarget {
        path: PathBuf::from(
            text(value, "path").context("prior cleanup receipt has no exact target path")?,
        ),
        parent: PathBuf::from(
            text(value, "parent").context("prior cleanup receipt has no target parent")?,
        ),
        basename: text(value, "basename")
            .context("prior cleanup receipt has no target basename")?,
        device_inode: text(value, "deviceInode")
            .context("prior cleanup receipt has no device/inode identity")?,
    })
}

fn recover_target(entry: &Entry, target: &CleanupTarget) -> Result<()> {
    let validate = || -> Result<PathBuf> {
        let parent = target.parent.canonicalize()?;
        let physical = target.path.canonicalize()?;
        let metadata = fs::symlink_metadata(&target.path)?;
        ensure!(
            cleanup::safe_run_parent(&parent)
                && physical.starts_with(&parent)
                && physical != parent
                && target
                    .basename
                    .starts_with("ai-cockpit-adopter-acceptance.")
                && physical.file_name().and_then(|value| value.to_str())
                    == Some(target.basename.as_str())
                && metadata.is_dir()
                && cleanup::directory_identity(&target.path)? == target.device_inode
                && !entry.source.canonicalize()?.starts_with(&physical)
                && !entry.inputs.output.canonicalize()?.starts_with(&physical),
            "invalid previous run root"
        );
        Ok(physical
            .parent()
            .context("previous run root has no parent")?
            .to_path_buf())
    };
    let parent = validate().context(
        "prior cleanup target is absent or no longer matches its recorded safety identity",
    )?;
    let (_, result) = cleanup::cleanup(&cleanup::Inputs {
        parent,
        root: target.path.clone(),
        device_inode: target.device_inode.clone(),
        report: false,
    });
    result.context("prior validated run_root could not be removed")
}

fn record_failure(
    entry: &Entry,
    state: &State,
    phase_name: &str,
    fallback_phase: &str,
    kind: &str,
    diagnostic: &str,
) -> Result<()> {
    let output = &entry.inputs.output;
    let plan = state
        .root
        .as_ref()
        .map(|root| root.path.join("phase-plan.json"))
        .unwrap_or_default();
    let result = phase::record_failure(phase::RecordFailureInputs {
        scope: entry.scope_name().into(),
        identity: output.join("phase-identity.json"),
        receipts: output.join("phase-receipts.json"),
        plan,
        phase: phase_name.into(),
        fallback_phase: fallback_phase.into(),
        failure_kind: kind.into(),
        failure_code: "acceptance_phase_failed".into(),
        diagnostic: diagnostic.into(),
        failure_receipt: output.join("phase-failure.json"),
        attempt: entry.attempt,
    })?;
    ensure!(
        result == ExitCode::SUCCESS,
        "adopter acceptance failure receipt could not be persisted"
    );
    Ok(())
}

fn failure_kind(status: u8) -> String {
    if matches!(status, 130 | 143) {
        return "interruption".into();
    }
    env::var("AI_COCKPIT_ACCEPTANCE_FAILURE_KIND")
        .ok()
        .filter(|kind| !kind.is_empty())
        .unwrap_or_else(|| "runner".into())
}

fn sidecar(state: &State, name: &str) -> Value {
    state
        .root
        .as_ref()
        .map(|root| read_optional(&root.path.join(name)))
        .unwrap_or(Value::Null)
}

fn read_optional(path: &Path) -> Value {
    if regular(path) {
        read_value(path).unwrap_or(Value::Null)
    } else {
        Value::Null
    }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value[key]
        .as_str()
        .filter(|field| !field.is_empty())
        .map(str::to_owned)
}
