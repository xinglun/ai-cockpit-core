use std::{env, process::ExitCode};

use anyhow::{Context, Result, ensure};

use super::{Entry, RUN_PREFIX, Recovery, RunTarget, State, read_optional, regular, text};
use crate::{
    UpgradeAcceptanceOutcome, UpgradeAcceptanceSummaryInputs,
    adopter_cleanup::{self as cleanup, Report},
    adopter_cleanup_evidence::{CleanupState, EvidenceInputs},
    adopter_install_entry::now,
    adopter_phase_progress as phase, adopter_platform, adopter_upgrade_report_finish as report,
};

pub(super) fn finish(entry: &Entry, state: &mut State, status: u8, reason: String) -> ExitCode {
    finish_with_cleanup(entry, state, status, reason, cleanup::cleanup_upgrade)
}

fn finish_with_cleanup(
    entry: &Entry,
    state: &mut State,
    mut status: u8,
    mut reason: String,
    cleanup: impl FnOnce(&cleanup::Inputs) -> (Report, Result<()>),
) -> ExitCode {
    if let Err(error) = load_close_binding(state) {
        eprintln!("adopter upgrade acceptance failed: {error:#}");
        status = 1;
        if reason.is_empty() {
            reason = error.to_string();
        }
    }
    if status != 0 {
        if reason.is_empty() {
            reason = format!("command exited with status {status}");
        }
        apply_failure_record(entry, state, &mut status, "", &mut reason);
    }
    let root = state.root.as_ref().map(|target| &target.path);
    let binding = &state.close_binding;
    let (summary_status, sums_status) = report::initialize(report::InitialInputs {
        output_dir: entry.inputs.output.clone(),
        summary: UpgradeAcceptanceSummaryInputs {
            started_at: entry.started.clone(),
            finished_at: now(),
            adopter_acceptance: if status == 0 {
                UpgradeAcceptanceOutcome::Passed
            } else {
                UpgradeAcceptanceOutcome::Failed
            },
            release_published: state.release_published,
            staged_candidate: state.staged_candidate,
            repository: entry.inputs.repository.clone(),
            from_tag: entry.inputs.from_tag.clone(),
            to_tag: entry.inputs.to_tag.clone(),
            target: entry.inputs.target.clone(),
            rust_toolchain: state.rust_toolchain.clone(),
            from_runtime_version: state.from.version.clone(),
            to_runtime_version: state.to.version.clone(),
            from_runtime_digest: state.from.digest.clone(),
            to_runtime_digest: state.to.digest.clone(),
            repository_id: state.repository_id.clone(),
            source_repository_id: entry.source_id.clone(),
            close_decision_validated: binding["validated"] == true,
            close_decision_work_item: text(binding, "workItemId"),
            close_decision_repository_id: text(binding, "repositoryId"),
            close_decision_path: text(binding, "artifactPath"),
            close_decision_digest: text(binding, "decisionDigest"),
            steps_jsonl: root
                .map(|path| path.join("steps.jsonl").to_string_lossy().into_owned())
                .unwrap_or_default(),
            failure_reason: reason.clone(),
        },
    });
    if summary_status != 0 {
        status = 1;
        reason = format!("acceptance receipt write failed (status {summary_status})");
    }
    if sums_status != 0 {
        status = 1;
        if reason.is_empty() {
            reason = format!("initial checksum receipt write failed (status {sums_status})");
        }
    }

    let (cleanup_report, cleanup_passed) = remove_current(state, cleanup);
    if !cleanup_passed {
        reason = format!("cleanup failed: {}", cleanup_report.reason);
        if state.recovery.status != "blocked" {
            apply_failure_record(entry, state, &mut status, "close", &mut reason);
        }
    }
    if status == 0
        && let Some(interrupted) = adopter_platform::interruption_status()
    {
        status = interrupted;
        reason = format!("command exited with status {status}");
        apply_failure_record(entry, state, &mut status, "", &mut reason);
        if let Err(error) = report::mark_acceptance_failed(&entry.inputs.output, &reason) {
            eprintln!("{error}");
            status = 1;
        }
    }
    let target = state.root.as_ref().or(state.recovery.target.as_ref());
    let evidence = EvidenceInputs {
        output: entry.inputs.output.clone(),
        state: if cleanup_passed {
            CleanupState::Passed
        } else {
            CleanupState::Failed
        },
        reason: cleanup_report.reason,
        removed: cleanup_report.removed,
        validated: cleanup_report.validated || cleanup_report.removed,
        target_path: target
            .map(|t| t.path.to_string_lossy().into_owned())
            .unwrap_or_default(),
        target_parent: target
            .map(|t| t.parent.to_string_lossy().into_owned())
            .unwrap_or_default(),
        target_basename: target.map(|t| t.name.clone()).unwrap_or_default(),
        target_identity: target.map(|t| t.identity.clone()).unwrap_or_default(),
        prior_state: if state.recovery.status.is_empty() {
            "not_attempted"
        } else {
            state.recovery.status
        }
        .into(),
        prior_reason: state.recovery.reason.clone(),
    };
    report::seal(report::SealInputs {
        cleanup: evidence,
        exit_code: status,
        cleanup_result: u8::from(!cleanup_passed),
        failure_reason: reason,
        close_ready: state.close_ready && status == 0,
        scope: entry.scope_name().into(),
        identity: entry.identity(),
        receipts: entry.receipts(),
        attempt: entry.attempt.to_string(),
    })
}

pub(super) fn load_close_binding(state: &mut State) -> Result<()> {
    let Some(root) = &state.root else {
        return Ok(());
    };
    if state.repository_id.is_empty() {
        state.repository_id = text(
            &read_optional(&root.path.join("predecessor-stage.json")),
            "repositoryId",
        );
    }
    let path = root.path.join("upgrade-close-binding.json");
    if regular(&path) {
        let binding = super::read_value(&path)?;
        ensure!(
            binding["validated"] == true
                && binding["repositoryId"].as_str() == Some(state.repository_id.as_str())
                && ["workItemId", "decisionDigest", "artifactPath"]
                    .into_iter()
                    .all(|key| binding[key].as_str().is_some_and(|value| !value.is_empty())),
            "upgrade lifecycle handoff is malformed"
        );
        state.close_binding = binding;
    }
    Ok(())
}

pub(super) fn recover_prior(entry: &Entry, recovery: &mut Recovery) -> Result<()> {
    let prior = read_optional(&entry.inputs.output.join("cleanup.json"));
    if prior["state"] != "failed" {
        return Ok(());
    }
    let target = &prior["target"];
    let field = |name: &str, message: &'static str| -> Result<String> {
        target[name]
            .as_str()
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .context(message)
    };
    recovery.target = Some(RunTarget {
        path: field("path", "prior cleanup receipt has no exact target path")?.into(),
        parent: field("parent", "prior cleanup receipt has no target parent")?.into(),
        name: field("basename", "prior cleanup receipt has no target basename")?,
        identity: field(
            "deviceInode",
            "prior cleanup receipt has no device/inode identity",
        )?,
    });
    let target = recovery
        .target
        .as_ref()
        .context("prior cleanup target is missing")?;
    let validate = || -> Result<()> {
        let parent = adopter_platform::canonical_command_path(&target.parent)?;
        let root = adopter_platform::canonical_command_path(&target.path)?;
        ensure!(
            target.path.is_absolute()
                && target.parent.is_absolute()
                && cleanup::safe_run_parent(&parent)
                && root.parent() == Some(parent.as_path())
                && target.name.starts_with(RUN_PREFIX)
                && root.file_name().and_then(|name| name.to_str()) == Some(target.name.as_str())
                && cleanup::directory_identity(&target.path)? == target.identity
                && !entry.source.starts_with(&root)
                && !entry.inputs.output.starts_with(&root),
            "invalid previous run root"
        );
        Ok(())
    };
    validate().context(
        "prior cleanup target is absent or no longer matches its recorded safety identity",
    )?;
    cleanup::cleanup_upgrade(&target.cleanup(false))
        .1
        .context("prior validated run_root could not be removed")?;
    recovery.status = "passed";
    recovery.reason = "prior validated run_root was removed before resuming acceptance".into();
    Ok(())
}

impl RunTarget {
    fn cleanup(&self, report: bool) -> cleanup::Inputs {
        cleanup::Inputs {
            parent: self.parent.clone(),
            root: self.path.clone(),
            device_inode: self.identity.clone(),
            report,
        }
    }
}

fn remove_current(
    state: &State,
    cleanup: impl FnOnce(&cleanup::Inputs) -> (Report, Result<()>),
) -> (Report, bool) {
    if state.recovery.status == "blocked" {
        return (
            Report {
                reason: state.recovery.reason.clone(),
                ..Report::default()
            },
            false,
        );
    }
    let Some(target) = &state.root else {
        return (
            Report {
                removed: true,
                validated: true,
                reason: "run_root was never created".into(),
            },
            true,
        );
    };
    let (report, result) = cleanup(&target.cleanup(true));
    if let Err(error) = &result {
        eprintln!("{error:#}");
    }
    (report, result.is_ok())
}

fn apply_failure_record(
    entry: &Entry,
    state: &State,
    status: &mut u8,
    requested: &str,
    reason: &mut String,
) {
    match record_failure(entry, state, *status, requested, reason) {
        Ok(phase::FailureRecord::Recorded) => {}
        Ok(phase::FailureRecord::Fallback(diagnostic)) => {
            *status = 1;
            *reason = diagnostic;
            println!("{reason}");
            eprintln!("adopter upgrade acceptance failure receipt could not be persisted");
        }
        Err(error) => {
            *status = 1;
            eprintln!("{error:#}");
        }
    }
}

fn record_failure(
    entry: &Entry,
    state: &State,
    status: u8,
    requested: &str,
    reason: &str,
) -> Result<phase::FailureRecord> {
    let output = entry.inputs.output.join("phase-failure.json");
    let identity = entry.identity();
    if let Some(early) = &state.early {
        return phase::write_unbound_failure_receipt(
            &output,
            early.phase,
            early.kind,
            early.code,
            reason,
            entry.attempt,
            &identity,
        )
        .map(|()| phase::FailureRecord::Recorded);
    }
    let plan = state
        .root
        .as_ref()
        .map(|root| root.path.join("phase-plan.json"))
        .unwrap_or_default();
    let kind = if requested == "close" {
        "cleanup".into()
    } else if matches!(status, 130 | 143) && regular(&plan) && regular(&identity) {
        "interruption".into()
    } else {
        env::var("AI_COCKPIT_ACCEPTANCE_FAILURE_KIND")
            .ok()
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "runner".into())
    };
    phase::record_failure_with_diagnostic(phase::RecordFailureInputs {
        scope: entry.scope_name().into(),
        identity,
        receipts: entry.receipts(),
        plan,
        phase: requested.into(),
        fallback_phase: state.phase.clone().unwrap_or_else(|| "prepare".into()),
        failure_kind: kind,
        failure_code: "acceptance_phase_failed".into(),
        diagnostic: reason.into(),
        failure_receipt: output,
        attempt: entry.attempt,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adopter_upgrade_entry::Inputs;
    use sha2::{Digest, Sha256};
    use std::{fs, path::Path};

    fn setup() -> (tempfile::TempDir, Entry, State) {
        let fixture = tempfile::tempdir().unwrap();
        let parent = adopter_platform::canonical_command_path(fixture.path()).unwrap();
        let name = format!("{RUN_PREFIX}fixture");
        let root = parent.join(&name);
        let output = parent.join("output");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&output).unwrap();
        fs::File::create(root.join("steps.jsonl")).unwrap();
        let identity = cleanup::directory_identity(&root).unwrap();
        let entry = Entry {
            inputs: Inputs {
                repository: "fixture/project".into(),
                from_tag: "v0.2.5".into(),
                to_tag: "v0.2.6".into(),
                target: "x86_64-unknown-linux-gnu".into(),
                output: output.clone(),
                source_repo: None,
                to_candidate_dir: None,
                publish_handoff: None,
                selected_release_handoff: None,
                resume: false,
            },
            source: parent.join("source"),
            source_id: format!("sha256:{}", "1".repeat(64)),
            temp_parent: parent.clone(),
            started: now(),
            attempt: 1,
            extension: "tar.gz",
            scope: crate::adopter_cleanup_evidence::CleanupScope::Candidate,
        };
        let state = State {
            root: Some(RunTarget {
                path: root,
                parent,
                name,
                identity,
            }),
            ..State::default()
        };
        (fixture, entry, state)
    }

    #[test]
    fn validated_removal_failure_is_sealed_with_the_retained_target() {
        let (_fixture, entry, mut state) = setup();
        let output = entry.inputs.output.clone();
        let target = state.root.as_ref().unwrap();
        let root = target.path.clone();
        let parent = target.parent.clone();
        let name = target.name.clone();
        let identity = target.identity.clone();
        let mut removal_attempts = 0;
        let code = finish_with_cleanup(&entry, &mut state, 1, "offline fixture".into(), |inputs| {
            assert_eq!(inputs.root, root);
            assert_eq!(inputs.parent, parent);
            assert_eq!(inputs.device_inode, identity);
            assert!(inputs.report);
            cleanup::cleanup_upgrade_with(inputs, |path| {
                assert_eq!(path, root.as_path());
                removal_attempts += 1;
                Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
            })
        });
        assert_eq!(removal_attempts, 5);
        assert_eq!(code, ExitCode::FAILURE);
        let acceptance = read_optional(&output.join("acceptance.json"));
        assert_eq!(acceptance["adopterAcceptance"], "failed");
        assert_eq!(acceptance["releasePublished"], false);
        assert_eq!(acceptance["cleanupState"], "failed");
        assert_eq!(
            acceptance["cleanupError"],
            "validated run_root removal failed"
        );
        let receipt = read_optional(&output.join("cleanup.json"));
        assert_eq!(receipt["state"], "failed");
        assert_eq!(receipt["removed"], false);
        assert_eq!(receipt["validated"], true);
        assert_eq!(receipt["target"]["path"], root.to_string_lossy().as_ref());
        assert_eq!(
            receipt["target"]["parent"],
            parent.to_string_lossy().as_ref()
        );
        assert_eq!(receipt["target"]["basename"], name);
        assert_eq!(receipt["target"]["deviceInode"], identity);
        assert!(root.is_dir());

        let sums = fs::read_to_string(output.join("SHA256SUMS")).unwrap();
        for name in ["acceptance.json", "cleanup.json", "phase-failure.json"] {
            assert!(
                sums.lines()
                    .any(|line| line.ends_with(&format!("  {name}")))
            );
        }
        for line in sums.lines() {
            let (expected, name) = line.split_once("  ").unwrap();
            assert!(
                Path::new(name)
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)))
            );
            assert_eq!(
                hex::encode(Sha256::digest(fs::read(output.join(name)).unwrap())),
                expected,
                "{name}"
            );
        }
    }

    fn write_identity(entry: &Entry) {
        let identity = serde_json::json!({
            "source": {
                "repository": "sha256:source",
                "commit": "0123456789abcdef0123456789abcdef01234567",
                "cargoLockDigest": format!("sha256:{}", "c".repeat(64))
            },
            "candidate": {
                "version": "1.3.0",
                "tag": "v1.3.0",
                "manifestDigest": format!("sha256:{}", "d".repeat(64)),
                "assets": {"ai-cockpit-v1.3.0-x86_64-unknown-linux-gnu.tar.gz": "e".repeat(64)}
            },
            "previous": null,
            "runtime": {
                "version": "1.3.0",
                "digest": format!("sha256:{}", "b".repeat(64))
            },
            "target": entry.inputs.target,
            "isolation": {
                "home": "/tmp/adopter/home",
                "xdgConfigHome": "/tmp/adopter/xdg",
                "tmp": "/tmp/adopter/tmp",
                "cargoHome": "/tmp/adopter/cargo"
            }
        });
        fs::write(entry.identity(), serde_json::to_vec(&identity).unwrap()).unwrap();
    }

    #[test]
    fn invalid_and_empty_plans_seal_the_validation_diagnostic() {
        for (plan, failure_code, diagnostic) in [
            (
                "{",
                "acceptance_phase_plan_invalid",
                "identity-bound phase plan is malformed and could not identify the failed phase",
            ),
            (
                r#"{"actions":[]}"#,
                "acceptance_phase_plan_empty",
                "identity-bound phase plan contains no runnable phase",
            ),
        ] {
            let (_fixture, entry, mut state) = setup();
            write_identity(&entry);
            let run_root = &state.root.as_ref().unwrap().path;
            fs::write(run_root.join("phase-plan.json"), plan).unwrap();
            let status = finish(&entry, &mut state, 9, "ordinary phase failed".into());
            assert_eq!(status, ExitCode::FAILURE, "{failure_code}");

            let output = &entry.inputs.output;
            let acceptance = read_optional(&output.join("acceptance.json"));
            assert_eq!(acceptance["failureReason"], diagnostic);
            let receipt = read_optional(&output.join("phase-failure.json"));
            assert_eq!(receipt["kind"], "release_phase_failure");
            assert_eq!(receipt["phase"], "prepare");
            assert_eq!(receipt["failureKind"], "validation");
            assert_eq!(receipt["failureCode"], failure_code);
            assert_eq!(receipt["identityState"], "available");
            assert_eq!(receipt["persistedPhaseReceipt"], false);
            assert_eq!(
                receipt["recovery"]["strategy"],
                "blocked_until_inputs_repaired"
            );
            assert_eq!(receipt["diagnostic"], diagnostic);
            assert!(!entry.receipts().exists());
        }
    }

    #[test]
    fn bound_runner_failure_preserves_exit_status_and_diagnostic() {
        let (_fixture, entry, mut state) = setup();
        write_identity(&entry);
        let plan = state.root.as_ref().unwrap().path.join("phase-plan.json");
        phase::refresh(phase::RefreshInputs {
            scope: entry.scope_name().into(),
            identity: entry.identity(),
            receipts: entry.receipts(),
            output: plan,
        })
        .unwrap();

        let diagnostic = "ordinary child exited with status 7";
        assert_eq!(
            finish(&entry, &mut state, 7, diagnostic.into()),
            ExitCode::from(7)
        );
        let output = &entry.inputs.output;
        assert_eq!(
            read_optional(&output.join("acceptance.json"))["failureReason"],
            diagnostic
        );
        let receipt = read_optional(&entry.receipts());
        assert_eq!(receipt["results"][0]["phase"], "prepare");
        assert_eq!(receipt["results"][0]["status"], "failed");
        assert_eq!(receipt["results"][0]["failure"]["kind"], "runner");
        assert_eq!(
            receipt["results"][0]["failure"]["code"],
            "acceptance_phase_failed"
        );
        assert_eq!(receipt["results"][0]["failure"]["diagnostic"], diagnostic);
        assert!(!output.join("phase-failure.json").exists());
    }

    #[test]
    fn missing_identity_seals_an_unbound_runner_failure() {
        let (_fixture, entry, mut state) = setup();
        let diagnostic = "ordinary phase failed before identity was available";
        assert_eq!(
            finish(&entry, &mut state, 23, diagnostic.into()),
            ExitCode::from(23)
        );
        let output = &entry.inputs.output;
        assert_eq!(
            read_optional(&output.join("acceptance.json"))["failureReason"],
            diagnostic
        );
        assert!(!entry.receipts().exists());
        let receipt = read_optional(&output.join("phase-failure.json"));
        assert_eq!(receipt["phase"], "prepare");
        assert_eq!(receipt["failureKind"], "runner");
        assert_eq!(
            receipt["failureCode"],
            "acceptance_phase_failed_before_identity"
        );
        assert_eq!(receipt["diagnostic"], diagnostic);
        assert_eq!(receipt["identityState"], "unavailable");
        assert_eq!(receipt["persistedPhaseReceipt"], false);
    }
}
