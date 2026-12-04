use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    process::{Command, ExitCode},
};

use anyhow::{Context, Result, bail};
use clap::{Args, Subcommand};
use cockpit_release::{
    acceptance::{AcceptanceScope, ReleaseIdentity, ReleasePhase},
    recovery::{FailureKind, PhaseAction, PhaseFailure, RecoveryPlan, RetryStrategy},
    resume::{PhaseReceiptStore, plan_for_phase},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub(crate) mod upgrade_publish_handoff;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[command(subcommand)]
    operation: Operation,
}

#[derive(Debug, Subcommand)]
enum Operation {
    Refresh(RefreshInputs),
    Action(ActionInputs),
    SourceVerification(Box<SourceVerificationInputs>),
    UpgradePublishHandoff(upgrade_publish_handoff::Inputs),
    RecordSuccess(RecordSuccessInputs),
    RecordFailure(RecordFailureInputs),
}

#[derive(Debug, Args)]
pub(crate) struct SourceVerificationInputs {
    #[arg(long)]
    pub(crate) source_repository: PathBuf,
    #[arg(long)]
    pub(crate) source_repository_id: String,
    #[arg(long)]
    pub(crate) target_manifest: PathBuf,
    #[arg(long)]
    pub(crate) scanner: PathBuf,
    #[arg(long)]
    pub(crate) source_manifest: PathBuf,
    #[arg(long)]
    pub(crate) source_verification_output: PathBuf,
    #[arg(long)]
    pub(crate) from_tag: String,
    #[arg(long)]
    pub(crate) from_version: String,
    #[arg(long)]
    pub(crate) from_manifest: PathBuf,
    #[arg(long)]
    pub(crate) to_tag: String,
    #[arg(long)]
    pub(crate) to_version: String,
    #[arg(long)]
    pub(crate) target: String,
    #[arg(long)]
    pub(crate) archive_extension: String,
    #[arg(long)]
    pub(crate) runtime_digest: String,
    #[arg(long, default_value = "")]
    pub(crate) formula_digest: String,
    #[arg(long, default_value = "")]
    pub(crate) handoff_digest: String,
    #[arg(long, default_value = "homebrew-handoff.json")]
    pub(crate) handoff_asset: String,
    #[arg(long)]
    pub(crate) output_dir: PathBuf,
    #[arg(long)]
    pub(crate) phase_identity: PathBuf,
    #[arg(long)]
    pub(crate) scope: String,
    #[arg(long)]
    pub(crate) receipts: PathBuf,
    #[arg(long)]
    pub(crate) plan: PathBuf,
    #[arg(long)]
    pub(crate) prepare_evidence: PathBuf,
    #[arg(long)]
    pub(crate) runtime_evidence: PathBuf,
    #[arg(long)]
    pub(crate) steps_jsonl: PathBuf,
    #[arg(long, default_value_t = 1)]
    pub(crate) attempt: u32,
}

#[derive(Debug, Args)]
pub(crate) struct RefreshInputs {
    #[arg(long)]
    pub(crate) scope: String,
    #[arg(long)]
    pub(crate) identity: PathBuf,
    #[arg(long)]
    pub(crate) receipts: PathBuf,
    #[arg(long)]
    pub(crate) output: PathBuf,
}

#[derive(Debug, Args)]
struct ActionInputs {
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    phase: String,
}

#[derive(Debug, Args)]
pub(crate) struct RecordSuccessInputs {
    #[arg(long)]
    pub(crate) scope: String,
    #[arg(long)]
    pub(crate) identity: PathBuf,
    #[arg(long)]
    pub(crate) receipts: PathBuf,
    #[arg(long)]
    pub(crate) plan: PathBuf,
    #[arg(long)]
    pub(crate) plan_output: PathBuf,
    #[arg(long)]
    pub(crate) phase: String,
    #[arg(long)]
    pub(crate) evidence: PathBuf,
    #[arg(long, default_value_t = 1)]
    pub(crate) attempt: u32,
    #[arg(long)]
    pub(crate) steps_jsonl: PathBuf,
}

#[derive(Debug, Args)]
pub(crate) struct RecordFailureInputs {
    #[arg(long)]
    pub(crate) scope: String,
    #[arg(long)]
    pub(crate) identity: PathBuf,
    #[arg(long)]
    pub(crate) receipts: PathBuf,
    #[arg(long)]
    pub(crate) plan: PathBuf,
    #[arg(long, default_value = "")]
    pub(crate) phase: String,
    #[arg(long)]
    pub(crate) fallback_phase: String,
    #[arg(long)]
    pub(crate) failure_kind: String,
    #[arg(long)]
    pub(crate) failure_code: String,
    #[arg(long)]
    pub(crate) diagnostic: String,
    #[arg(long)]
    pub(crate) failure_receipt: PathBuf,
    #[arg(long, default_value_t = 1)]
    pub(crate) attempt: u32,
}

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode> {
    match inputs.operation {
        Operation::Refresh(inputs) => refresh(inputs).map(|()| ExitCode::SUCCESS),
        Operation::Action(inputs) => action(inputs).map(|()| ExitCode::SUCCESS),
        Operation::SourceVerification(inputs) => source_verification(*inputs),
        Operation::UpgradePublishHandoff(inputs) => upgrade_publish_handoff::run(inputs),
        Operation::RecordSuccess(inputs) => record_success(inputs).map(|outcome| {
            println!("{outcome}");
            ExitCode::SUCCESS
        }),
        Operation::RecordFailure(inputs) => record_failure(inputs),
    }
}

pub(crate) fn refresh(inputs: RefreshInputs) -> Result<()> {
    let scope = parse::<AcceptanceScope>(&inputs.scope, "acceptance scope")?;
    let identity = read_identity(&inputs.identity)?;
    let store = PhaseReceiptStore::load(&inputs.receipts, &identity)?;
    let plan = store.plan_for_scope(scope)?;
    super::write_acceptance_plan(&inputs.output, &identity, scope, &plan.actions)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    Ok(())
}

fn action(inputs: ActionInputs) -> Result<()> {
    let phase = parse::<ReleasePhase>(&inputs.phase, "release phase")?;
    let plan = read_plan(&inputs.plan)?;
    println!("{}", action_token(&plan, phase)?);
    Ok(())
}

pub(crate) fn record_success(inputs: RecordSuccessInputs) -> Result<&'static str> {
    record_success_with(inputs, || Ok(()))
}

pub(crate) fn record_success_with(
    inputs: RecordSuccessInputs,
    before_record: impl FnOnce() -> Result<()>,
) -> Result<&'static str> {
    let scope = parse::<AcceptanceScope>(&inputs.scope, "acceptance scope")?;
    let phase = parse::<ReleasePhase>(&inputs.phase, "release phase")?;
    let identity = read_identity(&inputs.identity)?;
    let plan = read_plan(&inputs.plan)?;
    if !phase_should_run(&plan, phase)? {
        append_reused_step(&inputs.steps_jsonl, phase)?;
        return Ok("reused");
    }
    before_record()?;
    let store = PhaseReceiptStore::update_atomic(&inputs.receipts, &identity, |store| {
        store.record_success(phase, inputs.attempt, phase.as_str(), &inputs.evidence)
    })?;
    let plan = store.plan_for_scope(scope)?;
    super::write_acceptance_plan(&inputs.plan_output, &identity, scope, &plan.actions)
        .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    Ok("recorded")
}

pub(crate) fn phase_should_run(plan: &RecoveryPlan, phase: ReleasePhase) -> Result<bool> {
    let action = plan_for_phase(plan, phase)
        .with_context(|| format!("acceptance plan has no action for phase {}", phase.as_str()))?;
    match action {
        PhaseAction::Reuse { .. } | PhaseAction::NotApplicable { .. } => Ok(false),
        PhaseAction::Run { .. } => Ok(true),
        PhaseAction::Retry { strategy, .. } => match strategy {
            RetryStrategy::RetryCurrentPhase | RetryStrategy::RestartFromPhase => Ok(true),
            RetryStrategy::RetryCleanupOnly => {
                bail!(
                    "acceptance phase {} requires cleanup-only recovery",
                    phase.as_str()
                )
            }
            RetryStrategy::RequireSuccessor | RetryStrategy::Block => {
                bail!(
                    "acceptance phase {} is blocked until its recovery boundary changes",
                    phase.as_str()
                )
            }
        },
        PhaseAction::Blocked { .. } => {
            bail!(
                "acceptance phase {} is blocked by an invalid prerequisite",
                phase.as_str()
            )
        }
    }
}

fn bound_source_commit(
    repository: &std::path::Path,
    manifest: &std::path::Path,
    manifest_bytes: &[u8],
) -> Result<String> {
    let target_manifest: Value = serde_json::from_slice(manifest_bytes)
        .with_context(|| format!("parse target release manifest {}", manifest.display()))?;
    let release_source_commit = target_manifest
        .get("commit")
        .and_then(Value::as_str)
        .context("target release manifest commit is missing or invalid")?
        .to_owned();

    let source_revision = git_output(
        repository,
        &["rev-parse", "HEAD^{commit}"],
        "resolve source checkout HEAD",
    )?;
    let source_revision = String::from_utf8(source_revision)
        .context("decode source checkout HEAD")?
        .trim_end_matches(['\r', '\n'])
        .to_owned();
    if release_source_commit != source_revision {
        bail!("target release manifest commit does not match source checkout HEAD");
    }
    Ok(release_source_commit)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SourceVerification {
    pub(crate) source_commit: String,
    pub(crate) source_status: String,
    pub(crate) source_ai_digest: String,
}

fn source_verification(inputs: SourceVerificationInputs) -> Result<ExitCode> {
    let (status, result) =
        source_verification_with(inputs, |input| record_success(input).map(|_| ()))?;
    if let Some(result) = result {
        serde_json::to_writer(std::io::stdout().lock(), &result)?;
        println!();
    }
    Ok(status)
}

pub(crate) fn source_verification_with(
    inputs: SourceVerificationInputs,
    mut record: impl FnMut(RecordSuccessInputs) -> Result<()>,
) -> Result<(ExitCode, Option<SourceVerification>)> {
    let target_manifest_bytes = fs::read(&inputs.target_manifest).with_context(|| {
        format!(
            "read target release manifest {}",
            inputs.target_manifest.display()
        )
    })?;
    let release_source_commit = bound_source_commit(
        &inputs.source_repository,
        &inputs.target_manifest,
        &target_manifest_bytes,
    )?;
    let source_status = git_output(
        &inputs.source_repository,
        &["status", "--porcelain=v1"],
        "read source checkout status",
    )?;
    let source_status = String::from_utf8(source_status)
        .context("decode source checkout status")?
        .trim_end_matches(['\r', '\n'])
        .to_owned();

    let manifest_status = super::isolation_fallback::run(
        &inputs.source_repository,
        &inputs.scanner,
        Some(&inputs.output_dir),
        Some(&inputs.source_manifest),
        None,
    )
    .map_err(|error| anyhow::anyhow!(error.to_string()))?;
    if manifest_status != ExitCode::SUCCESS {
        return Ok((manifest_status, None));
    }

    let source_ai_path = inputs.source_repository.join(".ai/project.json");
    let source_ai_digest = if source_ai_path.is_file() {
        format!(
            "sha256:{}",
            cockpit_release::manifest::sha256_file(&source_ai_path)?
        )
    } else {
        String::new()
    };
    append_step(&inputs.steps_jsonl, "public-release-pins", "passed", None)?;

    let runtime_version = inputs.to_version.clone();
    let phase_identity = inputs.phase_identity.clone();
    let receipts = inputs.receipts.clone();
    let plan = inputs.plan.clone();
    let scope_text = inputs.scope.clone();
    let attempt = inputs.attempt;
    let steps_jsonl = inputs.steps_jsonl.clone();

    let identity_inputs = super::adopter_upgrade_identity::Inputs {
        source_repository_id: inputs.source_repository_id.clone(),
        source_commit: release_source_commit.clone(),
        source_repository: inputs.source_repository.clone(),
        from_tag: inputs.from_tag,
        from_version: inputs.from_version,
        from_manifest: inputs.from_manifest,
        to_tag: inputs.to_tag,
        to_version: inputs.to_version,
        to_manifest: inputs.target_manifest.clone(),
        target: inputs.target,
        archive_extension: inputs.archive_extension,
        runtime_digest: inputs.runtime_digest.clone(),
        formula_digest: inputs.formula_digest,
        handoff_digest: inputs.handoff_digest,
        handoff_asset: inputs.handoff_asset,
        output_dir: inputs.output_dir,
        output: inputs.phase_identity.clone(),
    };
    super::adopter_upgrade_identity::run(identity_inputs)?;

    let scope = parse::<AcceptanceScope>(&scope_text, "acceptance scope")?;
    refresh(RefreshInputs {
        scope: scope_text.clone(),
        identity: phase_identity.clone(),
        receipts: receipts.clone(),
        output: plan.clone(),
    })?;
    record(RecordSuccessInputs {
        scope: scope_text.clone(),
        identity: phase_identity.clone(),
        receipts: receipts.clone(),
        plan: plan.clone(),
        plan_output: plan.clone(),
        phase: ReleasePhase::Prepare.as_str().to_owned(),
        evidence: inputs.prepare_evidence.clone(),
        attempt,
        steps_jsonl: steps_jsonl.clone(),
    })?;

    let source_verification = serde_json::json!({
        "schemaVersion": 1,
        "phase": "source_verification_build",
        "source": {
            "repository": inputs.source_repository.display().to_string(),
            "repositoryId": inputs.source_repository_id.clone(),
            "commit": release_source_commit.clone(),
            "status": source_status.clone(),
            "manifestDigest": format!(
                "sha256:{}",
                cockpit_release::manifest::sha256_file(&inputs.source_manifest)?
            ),
        },
        "runtime": {
            "version": runtime_version,
            "digest": inputs.runtime_digest.clone(),
        },
    });
    if !crate::adopter_install_acceptance::matches_existing_report(
        &inputs.source_verification_output,
        &source_verification,
    )? {
        crate::adopter_install_acceptance::write_json(
            &inputs.source_verification_output,
            &source_verification,
        )
        .with_context(|| {
            format!(
                "write source verification report {}",
                inputs.source_verification_output.display()
            )
        })?;
    }
    record(RecordSuccessInputs {
        scope: scope_text.clone(),
        identity: phase_identity.clone(),
        receipts: receipts.clone(),
        plan: plan.clone(),
        plan_output: plan.clone(),
        phase: ReleasePhase::SourceVerificationBuild.as_str().to_owned(),
        evidence: inputs.source_verification_output.clone(),
        attempt,
        steps_jsonl: steps_jsonl.clone(),
    })?;
    if scope == AcceptanceScope::Public {
        record(RecordSuccessInputs {
            scope: scope_text,
            identity: phase_identity,
            receipts,
            plan: plan.clone(),
            plan_output: plan,
            phase: ReleasePhase::Publish.as_str().to_owned(),
            evidence: inputs.runtime_evidence,
            attempt,
            steps_jsonl,
        })?;
    }

    Ok((
        ExitCode::SUCCESS,
        Some(SourceVerification {
            source_commit: release_source_commit,
            source_status,
            source_ai_digest,
        }),
    ))
}

fn git_output(root: &std::path::Path, arguments: &[&str], action: &str) -> Result<Vec<u8>> {
    let output =
        crate::adopter_platform::output(Command::new("git").arg("-C").arg(root).args(arguments))
            .with_context(|| format!("start Git to {action}"))?;
    if !output.status.success() {
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        bail!("Git could not {action}: {}", diagnostic.trim_end());
    }
    Ok(output.stdout)
}

fn append_step(
    path: &std::path::Path,
    name: &str,
    state: &str,
    reason: Option<&str>,
) -> Result<()> {
    let line = cockpit_release::upgrade_acceptance_summary::render_step(name, state, reason)?;
    let mut steps = OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .with_context(|| format!("open adopter step log {}", path.display()))?;
    steps.write_all(line.as_bytes())?;
    steps.write_all(b"\n")?;
    Ok(())
}

pub(crate) fn record_failure(inputs: RecordFailureInputs) -> Result<ExitCode> {
    Ok(match record_failure_with_diagnostic(inputs)? {
        FailureRecord::Recorded => ExitCode::SUCCESS,
        FailureRecord::Fallback(diagnostic) => {
            println!("{diagnostic}");
            ExitCode::FAILURE
        }
    })
}

pub(crate) enum FailureRecord {
    Recorded,
    Fallback(String),
}

pub(crate) fn record_failure_with_diagnostic(inputs: RecordFailureInputs) -> Result<FailureRecord> {
    let fallback_phase = if inputs.phase.is_empty() {
        inputs.fallback_phase.as_str()
    } else {
        inputs.phase.as_str()
    };
    if !inputs.plan.is_file() || !inputs.identity.is_file() {
        write_unbound_failure_receipt(
            &inputs.failure_receipt,
            fallback_phase,
            &inputs.failure_kind,
            "acceptance_phase_failed_before_identity",
            if inputs.diagnostic.is_empty() {
                "failure occurred before an identity-bound phase plan was persisted"
            } else {
                &inputs.diagnostic
            },
            inputs.attempt,
            &inputs.identity,
        )?;
        return Ok(FailureRecord::Recorded);
    }

    let phase = if inputs.phase.is_empty() {
        let plan = match read_plan(&inputs.plan) {
            Ok(plan) => plan,
            Err(_) => {
                return finish_unbound_failure(
                    &inputs,
                    FailureFallback {
                        phase: &inputs.fallback_phase,
                        kind: "validation",
                        code: "acceptance_phase_plan_invalid",
                        diagnostic: "identity-bound phase plan is malformed and could not identify the failed phase",
                    },
                );
            }
        };
        match first_runnable_phase(&plan) {
            Some(phase) => phase,
            None => {
                return finish_unbound_failure(
                    &inputs,
                    FailureFallback {
                        phase: &inputs.fallback_phase,
                        kind: "validation",
                        code: "acceptance_phase_plan_empty",
                        diagnostic: "identity-bound phase plan contains no runnable phase",
                    },
                );
            }
        }
    } else {
        match parse::<ReleasePhase>(&inputs.phase, "release phase") {
            Ok(phase) => phase,
            Err(error) => {
                eprintln!("{error:#}");
                return finish_unbound_failure(
                    &inputs,
                    FailureFallback {
                        phase: &inputs.phase,
                        kind: &inputs.failure_kind,
                        code: "acceptance_phase_failure_persist_failed",
                        diagnostic: &format!(
                            "could not persist identity-bound failure receipt for {}",
                            inputs.phase
                        ),
                    },
                );
            }
        }
    };

    let result = (|| {
        let scope = parse::<AcceptanceScope>(&inputs.scope, "acceptance scope")?;
        let identity = read_identity(&inputs.identity)?;
        let kind = parse::<FailureKind>(&inputs.failure_kind, "failure kind")?;
        let failure = PhaseFailure::new(kind, &inputs.failure_code, &inputs.diagnostic);
        let store = PhaseReceiptStore::update_atomic(&inputs.receipts, &identity, |store| {
            store.record_failure(phase, inputs.attempt, failure)
        })?;
        let plan = store.plan_for_scope(scope)?;
        Ok::<_, anyhow::Error>(plan_for_phase(&plan, phase).cloned())
    })();

    match result {
        Ok(_) => Ok(FailureRecord::Recorded),
        Err(error) => {
            eprintln!("{error:#}");
            finish_unbound_failure(
                &inputs,
                FailureFallback {
                    phase: phase.as_str(),
                    kind: &inputs.failure_kind,
                    code: "acceptance_phase_failure_persist_failed",
                    diagnostic: &format!(
                        "could not persist identity-bound failure receipt for {}",
                        phase.as_str()
                    ),
                },
            )
        }
    }
}

struct FailureFallback<'a> {
    phase: &'a str,
    kind: &'a str,
    code: &'a str,
    diagnostic: &'a str,
}

fn finish_unbound_failure(
    inputs: &RecordFailureInputs,
    fallback: FailureFallback<'_>,
) -> Result<FailureRecord> {
    if let Err(error) = write_unbound_failure_receipt(
        &inputs.failure_receipt,
        fallback.phase,
        fallback.kind,
        fallback.code,
        fallback.diagnostic,
        inputs.attempt,
        &inputs.identity,
    ) {
        eprintln!(
            "adopter upgrade acceptance failure receipt could not be persisted: {}",
            fallback.diagnostic
        );
        eprintln!("{error:#}");
    }
    Ok(FailureRecord::Fallback(fallback.diagnostic.to_owned()))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UnboundFailureReceipt<'a> {
    schema_version: u8,
    kind: &'static str,
    status: &'static str,
    phase: &'a str,
    failure_kind: &'a str,
    failure_code: &'a str,
    diagnostic: &'a str,
    attempt: u32,
    identity_state: &'static str,
    recovery: Recovery<'a>,
    persisted_phase_receipt: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Recovery<'a> {
    strategy: &'static str,
    phase: &'a str,
}

pub(crate) fn write_unbound_failure_receipt(
    output: &std::path::Path,
    phase: &str,
    failure_kind: &str,
    failure_code: &str,
    diagnostic: &str,
    attempt: u32,
    identity: &std::path::Path,
) -> Result<()> {
    let identity_state = if identity.is_file()
        && fs::symlink_metadata(identity).is_ok_and(|metadata| !metadata.file_type().is_symlink())
    {
        "available"
    } else {
        "unavailable"
    };
    let strategy = match failure_kind {
        "input_changed" | "identity_mismatch" | "validation" | "scope_changed"
        | "authority_changed" | "base_changed" | "already_published" => {
            "blocked_until_inputs_repaired"
        }
        _ => "retry_current_phase",
    };
    let receipt = UnboundFailureReceipt {
        schema_version: 1,
        kind: "release_phase_failure",
        status: "failed",
        phase,
        failure_kind,
        failure_code,
        diagnostic,
        attempt,
        identity_state,
        recovery: Recovery { strategy, phase },
        persisted_phase_receipt: false,
    };
    let mut bytes = serde_json::to_vec_pretty(&receipt)?;
    bytes.push(b'\n');
    fs::write(output, bytes).with_context(|| format!("write failure receipt {}", output.display()))
}

fn first_runnable_phase(plan: &RecoveryPlan) -> Option<ReleasePhase> {
    plan.actions.iter().find_map(|action| match action {
        PhaseAction::Run { phase } | PhaseAction::Retry { phase, .. } => Some(*phase),
        PhaseAction::NotApplicable { .. }
        | PhaseAction::Reuse { .. }
        | PhaseAction::Blocked { .. } => None,
    })
}

fn read_identity(path: &std::path::Path) -> Result<ReleaseIdentity> {
    serde_json::from_slice(
        &fs::read(path).with_context(|| format!("read identity {}", path.display()))?,
    )
    .with_context(|| format!("parse identity {}", path.display()))
}

pub(crate) fn read_plan(path: &std::path::Path) -> Result<RecoveryPlan> {
    let document: Value = serde_json::from_slice(
        &fs::read(path).with_context(|| format!("read acceptance plan {}", path.display()))?,
    )
    .with_context(|| format!("parse acceptance plan {}", path.display()))?;
    let actions = document
        .get("actions")
        .cloned()
        .context("acceptance plan has no actions")?;
    let actions = serde_json::from_value(actions).context("parse acceptance plan actions")?;
    Ok(RecoveryPlan { actions })
}

fn action_token(plan: &RecoveryPlan, phase: ReleasePhase) -> Result<&'static str> {
    match plan_for_phase(plan, phase)
        .with_context(|| format!("acceptance plan has no action for phase {}", phase.as_str()))?
    {
        PhaseAction::Run { .. } => Ok("run"),
        PhaseAction::Retry { strategy, .. } => Ok(match strategy {
            RetryStrategy::RetryCurrentPhase => "retry:retry_current_phase",
            RetryStrategy::RetryCleanupOnly => "retry:retry_cleanup_only",
            RetryStrategy::RestartFromPhase => "retry:restart_from_phase",
            RetryStrategy::RequireSuccessor => "retry:require_successor",
            RetryStrategy::Block => "retry:block",
        }),
        PhaseAction::Reuse { .. } => Ok("reuse"),
        PhaseAction::NotApplicable { .. } => Ok("not_applicable"),
        PhaseAction::Blocked { .. } => Ok("blocked"),
    }
}

fn append_reused_step(path: &std::path::Path, phase: ReleasePhase) -> Result<()> {
    let line = cockpit_release::upgrade_acceptance_summary::render_step(
        &format!("phase-{}", phase.as_str()),
        "passed",
        Some("reused identity-bound phase receipt"),
    )?;
    let mut steps = OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .with_context(|| format!("open adopter step log {}", path.display()))?;
    steps.write_all(line.as_bytes())?;
    steps.write_all(b"\n")?;
    Ok(())
}

fn parse<T: for<'de> Deserialize<'de>>(value: &str, label: &str) -> Result<T> {
    serde_json::from_value(Value::String(value.to_owned()))
        .with_context(|| format!("parse {label} {value}"))
}
