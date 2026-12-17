mod adopter_candidate;
mod adopter_candidate_handoff;
mod adopter_cleanup;
mod adopter_cleanup_evidence;
mod adopter_close;
mod adopter_download;
mod adopter_install_acceptance;
#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    all(windows, target_arch = "x86_64")
))]
mod adopter_install_entry;
mod adopter_migration_receipt;
mod adopter_phase_progress;
mod adopter_platform;
mod adopter_receipt;
mod adopter_result_summary;
mod adopter_runtime;
mod adopter_runtime_command;
mod adopter_same_schema_compatibility;
mod adopter_scaffold;
mod adopter_source_integrity;
#[cfg(any(
    target_os = "linux",
    target_os = "macos",
    all(windows, target_arch = "x86_64")
))]
mod adopter_upgrade_entry;
mod adopter_upgrade_identity;
mod adopter_upgrade_report_finish;
#[cfg(windows)]
mod adopter_windows_cleanup;
mod build_artifacts;
mod ci_aggregate;
#[path = "../../ci_failure_record.rs"]
mod ci_failure_record;
mod formula_smoke_server;
mod homebrew_smoke;
mod isolation_fallback;
#[cfg(unix)]
mod isolation_fixture;
mod preview_install;
#[cfg(test)]
mod release_native_test_git;
#[cfg(test)]
mod release_native_test_observation;
#[cfg(test)]
mod release_native_test_scope;
mod staged_acceptance_archive;
mod staged_acceptance_checksums;
mod staged_attempt_artifact;
mod staged_attempt_provider;
mod staged_attempt_validation;
mod staged_intel_publication;
pub use staged_intel_publication::{
    AppleSiliconCreateScope, AppleSiliconPublicationExecution, AppleSiliconPublicationHost,
    ScopedReleaseCreate, VerifiedAppleSiliconArtifacts, VerifiedAppleSiliconCreateGrant,
    VerifiedNewAppleSiliconRelease,
};
mod workflow_version_policy;

use std::{fmt::Write, fs, path::PathBuf, process::ExitCode};

use chrono::{DateTime, Utc};
use clap::{Args, Parser, Subcommand};
use cockpit_release::{
    archive::{ArchiveTarget, PackageInput, inspect_archive, package_archive},
    formula::{FormulaSource, render_formula},
    handoff::{
        Destination, HandoffDocument, Issuer, ReleaseBinding, SelectedReleaseHandoff,
        formula_tap_for_release,
    },
    manifest::{ReleaseManifest, write_checksums},
    provider::{verify_existing_release, verify_existing_selected_release},
    resume::{PhaseReceiptStore, plan_for_phase},
    sbom::{bind_sbom_file, validate_sbom_binding},
    version_consistency::{validate_public_release_assets, validate_source},
};

#[derive(Debug, Parser)]
#[command(
    name = "cockpit-release",
    version,
    about = "ai-cockpit release boundary tooling"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Args)]
struct SelectedReleaseInputs {
    #[arg(long)]
    manifest: PathBuf,
    #[arg(long)]
    dist: PathBuf,
    #[arg(long)]
    release_json: PathBuf,
    #[arg(long)]
    tag_commit: String,
    #[arg(long)]
    target: String,
}

#[derive(Debug, Args)]
struct UpgradeAcceptanceSummaryInputs {
    #[arg(long)]
    started_at: String,
    #[arg(long)]
    finished_at: String,
    #[arg(long, value_enum)]
    adopter_acceptance: UpgradeAcceptanceOutcome,
    #[arg(long, action = clap::ArgAction::Set)]
    release_published: bool,
    #[arg(long, action = clap::ArgAction::Set)]
    staged_candidate: bool,
    #[arg(long)]
    repository: String,
    #[arg(long)]
    from_tag: String,
    #[arg(long)]
    to_tag: String,
    #[arg(long)]
    target: String,
    #[arg(long)]
    rust_toolchain: String,
    #[arg(long)]
    from_runtime_version: String,
    #[arg(long)]
    to_runtime_version: String,
    #[arg(long)]
    from_runtime_digest: String,
    #[arg(long)]
    to_runtime_digest: String,
    #[arg(long)]
    repository_id: String,
    #[arg(long)]
    source_repository_id: String,
    #[arg(long, action = clap::ArgAction::Set)]
    close_decision_validated: bool,
    #[arg(long)]
    close_decision_work_item: String,
    #[arg(long)]
    close_decision_repository_id: String,
    #[arg(long)]
    close_decision_path: String,
    #[arg(long)]
    close_decision_digest: String,
    #[arg(long)]
    steps_jsonl: String,
    #[arg(long)]
    failure_reason: String,
}

#[derive(Debug, Args)]
struct UpgradeAcceptanceStepInputs {
    #[arg(long)]
    name: String,
    #[arg(long)]
    state: String,
    #[arg(long)]
    reason: String,
}

#[derive(Debug, Args)]
struct UpgradeAcceptanceReportUpdateInputs {
    #[command(subcommand)]
    operation: UpgradeAcceptanceReportUpdateOperation,
}

#[derive(Debug, Subcommand)]
enum UpgradeAcceptanceReportUpdateOperation {
    Cleanup {
        #[arg(long)]
        state: String,
        #[arg(long)]
        reason: String,
    },
    MarkFailed {
        #[arg(long)]
        reason: String,
    },
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum UpgradeAcceptanceOutcome {
    Passed,
    Failed,
}

impl SelectedReleaseInputs {
    fn verify(
        &self,
    ) -> Result<cockpit_release::provider::VerifiedSelectedRelease, cockpit_release::ReleaseError>
    {
        verify_existing_selected_release(
            &self.manifest,
            &self.dist,
            &self.release_json,
            &self.tag_commit,
            &self.target,
        )
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    Package {
        #[arg(long)]
        executable: PathBuf,
        #[arg(long)]
        license: PathBuf,
        #[arg(long)]
        readme: PathBuf,
        #[arg(long)]
        target: String,
        #[arg(long)]
        output: PathBuf,
    },
    WorkspaceVersion,
    #[command(hide = true)]
    IsolationManifest {
        #[arg(long)]
        root: PathBuf,
        #[arg(long)]
        scanner: PathBuf,
        #[arg(long, requires = "output", conflicts_with = "check_containment_of")]
        source_checkout_output: Option<PathBuf>,
        #[arg(long, requires = "source_checkout_output")]
        output: Option<PathBuf>,
        #[arg(long)]
        check_containment_of: Option<PathBuf>,
    },
    #[cfg(unix)]
    IsolationManifestRegression {
        #[arg(long)]
        repo: PathBuf,
    },
    #[command(hide = true)]
    ReleaseGateSourcePolicy {
        #[arg(long)]
        repo: PathBuf,
    },
    #[command(hide = true)]
    WorkflowSourcePolicy {
        #[arg(long)]
        workflow: PathBuf,
    },
    #[command(hide = true)]
    WorkflowVersionPolicy {
        #[arg(long)]
        workflow: PathBuf,
        #[arg(long, value_enum)]
        check: workflow_version_policy::VersionCheck,
    },
    PackageBuildArtifacts {
        #[arg(long)]
        target: String,
    },
    BindBuildSbom {
        #[arg(long)]
        target: String,
    },
    Inspect {
        #[arg(long)]
        archive: PathBuf,
        #[arg(long)]
        target: String,
    },
    BindSbom {
        #[arg(long)]
        sbom: PathBuf,
        #[arg(long)]
        archive: PathBuf,
        #[arg(long)]
        target: String,
        #[arg(long)]
        version: String,
    },
    Validate {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        dist: PathBuf,
        #[arg(
            long,
            help = "Write the validated archive targets and filenames as TSV"
        )]
        archive_list: Option<PathBuf>,
        #[arg(long)]
        inspect_archives: bool,
    },
    Manifest {
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        version: String,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        commit: String,
        #[arg(long)]
        cargo_lock_sha256: String,
    },
    #[command(hide = true)]
    VerifyBuildSource {
        #[arg(long)]
        target: Option<String>,
    },
    #[command(hide = true)]
    CiAggregate {
        #[arg(long)]
        dist: PathBuf,
    },
    Aggregate {
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        version: String,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        commit: String,
        #[arg(long)]
        cargo_lock_sha256: String,
        #[arg(long)]
        repository: Option<String>,
    },
    Checksums {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        dist: PathBuf,
    },
    ServeFormulaArchive {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        target: String,
    },
    VerifySmokeArchive {
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        target: String,
    },
    #[command(hide = true)]
    InspectBoundSmokeArchive {
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        target: String,
    },
    #[command(hide = true)]
    VerifyMacosRuntime {
        #[arg(long)]
        target: String,
    },
    #[command(hide = true)]
    SealPlatformHelper {
        #[arg(long)]
        lane: String,
    },
    #[command(hide = true)]
    RunHomebrewSmoke {
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        target: String,
    },
    #[command(hide = true)]
    VerifyPreviewNativeInstall {
        #[arg(long)]
        target: String,
    },
    RunSmokeArchive {
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        target: String,
    },
    FormulaArchiveReference {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        target: String,
    },
    Formula {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        fixture_base_url: Option<String>,
        #[arg(long, conflicts_with = "fixture_base_url")]
        repository: Option<String>,
    },
    Handoff {
        #[arg(long)]
        repository: Option<String>,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        workflow_ref: String,
        #[arg(long)]
        run_id: u64,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        commit: String,
        #[arg(long)]
        provider_release_id: u64,
        #[arg(long)]
        manifest_sha256: String,
        #[arg(long)]
        formula_sha256: String,
        #[arg(long)]
        issued_at: String,
        #[arg(long)]
        expires_at: String,
    },
    ValidateHandoff {
        #[arg(long)]
        repository: Option<String>,
        #[arg(long)]
        handoff: PathBuf,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        commit: String,
        #[arg(long)]
        provider_release_id: u64,
        #[arg(long)]
        manifest_sha256: String,
        #[arg(long)]
        formula_sha256: String,
    },
    SelectedReleaseHandoff {
        #[command(flatten)]
        release: SelectedReleaseInputs,
        #[arg(long)]
        output: PathBuf,
    },
    ValidateSelectedReleaseHandoff {
        #[command(flatten)]
        release: SelectedReleaseInputs,
        #[arg(long)]
        handoff: PathBuf,
    },
    ValidateSelectedReleaseCloseInputs {
        #[command(flatten)]
        release: SelectedReleaseInputs,
        #[arg(long)]
        handoff: PathBuf,
        #[arg(long)]
        repository: String,
        #[arg(long)]
        source_repository_id: String,
        #[arg(long)]
        install: PathBuf,
        #[arg(long)]
        upgrade: PathBuf,
        #[arg(long)]
        from_tag: String,
    },
    AcceptancePlan {
        #[arg(long, default_value = "full")]
        scope: String,
        #[arg(long)]
        identity: PathBuf,
        #[arg(long)]
        receipts: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    AcceptanceRecord {
        #[arg(long, default_value = "full")]
        scope: String,
        #[arg(long)]
        identity: PathBuf,
        #[arg(long)]
        receipts: PathBuf,
        #[arg(long)]
        phase: String,
        #[arg(long)]
        evidence: PathBuf,
        #[arg(long, default_value_t = 1)]
        attempt: u32,
        #[arg(long)]
        plan_output: Option<PathBuf>,
    },
    #[command(hide = true)]
    CleanAdopterRunRoot(adopter_cleanup::Inputs),
    #[cfg(windows)]
    #[command(hide = true)]
    AdopterWindowsCleanup(adopter_windows_cleanup::Inputs),
    #[command(hide = true)]
    RecordAdopterCleanup(adopter_cleanup_evidence::Inputs),
    #[command(hide = true)]
    AdopterPhaseProgress(adopter_phase_progress::Inputs),
    #[command(hide = true)]
    AdopterSourceIntegrity(adopter_source_integrity::Inputs),
    #[command(hide = true)]
    SummarizeAdopterResult(adopter_result_summary::Inputs),
    #[command(hide = true)]
    AdopterUpgradeReportFinish(adopter_upgrade_report_finish::Inputs),
    #[command(hide = true)]
    RenderAdopterUpgradePhaseIdentity(adopter_upgrade_identity::Inputs),
    #[command(hide = true)]
    RenderUpgradeAcceptanceSummary(UpgradeAcceptanceSummaryInputs),
    #[command(hide = true)]
    RenderUpgradeAcceptanceStep(UpgradeAcceptanceStepInputs),
    #[command(name = "__update-upgrade-acceptance-report", hide = true)]
    UpdateUpgradeAcceptanceReport(UpgradeAcceptanceReportUpdateInputs),
    #[command(hide = true)]
    AcceptanceClose {
        #[arg(long)]
        scope: String,
        #[arg(long)]
        identity: PathBuf,
        #[arg(long)]
        receipts: PathBuf,
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        evidence: PathBuf,
        #[arg(long, default_value_t = 1)]
        attempt: u32,
    },
    AcceptanceRecordFailure {
        #[arg(long, default_value = "full")]
        scope: String,
        #[arg(long)]
        identity: PathBuf,
        #[arg(long)]
        receipts: PathBuf,
        #[arg(long)]
        phase: String,
        #[arg(long)]
        failure_kind: String,
        #[arg(long)]
        failure_code: String,
        #[arg(long)]
        diagnostic: String,
        #[arg(long, default_value_t = 1)]
        attempt: u32,
    },
    #[command(hide = true)]
    StagedAcceptanceChecksums {
        #[arg(long)]
        directory: PathBuf,
        #[arg(long)]
        write: bool,
        #[arg(long)]
        exclude_nested_sha256sums: bool,
    },
    #[command(hide = true)]
    StagedAttemptArtifact {
        #[arg(value_parser = ["seal", "restore", "resolve-pair", "record-not-applicable"])]
        operation: String,
        #[arg(long)]
        stage: String,
        #[arg(long)]
        output: PathBuf,
    },
    #[cfg(target_os = "linux")]
    #[command(hide = true)]
    RunStagedAcceptance {
        #[arg(long)]
        stage: String,
        #[arg(long)]
        source_repo: PathBuf,
        #[arg(long)]
        output: PathBuf,
    },
    #[command(hide = true)]
    VerifyStagedAttemptBinding {
        #[arg(long)]
        directory: PathBuf,
        #[arg(long)]
        stage: String,
        #[arg(long)]
        prior_attempt: u64,
    },
    #[command(hide = true)]
    VerifyAdopterDownload(adopter_download::Inputs),
    #[command(hide = true)]
    PlanAdopterPublicDownload(adopter_download::PublicInputs),
    #[command(hide = true)]
    FetchAdopterReleaseMetadata(adopter_download::MetadataInputs),
    #[command(hide = true)]
    FetchAdopterPublicAssets(adopter_download::FetchInputs),
    #[command(hide = true)]
    PrepareAdopterCandidate(adopter_candidate::Inputs),
    #[command(hide = true)]
    CompleteAdopterCandidateHandoff(adopter_candidate_handoff::Inputs),
    #[command(hide = true)]
    RunAdopterRuntimeStep(adopter_runtime_command::Inputs),
    #[command(hide = true)]
    RunAdopterInstall(adopter_runtime_command::install::Inputs),
    #[command(hide = true)]
    RunAdopterInstallAcceptance(adopter_install_acceptance::Inputs),
    #[cfg(any(
        target_os = "linux",
        target_os = "macos",
        all(windows, target_arch = "x86_64")
    ))]
    AdopterAcceptance(adopter_install_entry::Inputs),
    #[cfg(any(
        target_os = "linux",
        target_os = "macos",
        all(windows, target_arch = "x86_64")
    ))]
    AdopterUpgradeAcceptance(adopter_upgrade_entry::Inputs),
    #[command(hide = true, name = "run-adopter-command")]
    RunAdopter(adopter_runtime_command::OrdinaryCommandInputs),
    #[command(hide = true)]
    RunNMinusOneVerification(adopter_runtime_command::n_minus_one_verification::Inputs),
    #[command(hide = true)]
    RunNMinusOnePredecessor(adopter_runtime_command::n_minus_one_predecessor::Inputs),
    #[command(hide = true)]
    RunNMinusOneUpgrade(adopter_runtime_command::n_minus_one_upgrade::Inputs),
    #[command(hide = true)]
    ValidateNMinusOneFinishStatus(adopter_runtime_command::n_minus_one_finish_status::Inputs),
    #[command(hide = true)]
    AdopterNMinusOneHistory(adopter_runtime_command::n_minus_one_history::Inputs),
    #[command(hide = true)]
    ScaffoldAdopter(adopter_scaffold::Inputs),
    #[command(hide = true)]
    PrepareNMinusOneFixture(adopter_scaffold::PrepareNMinusOneFixtureInputs),
    #[command(hide = true)]
    ValidateNMinusOneMigrationReceipt(adopter_migration_receipt::Inputs),
    #[command(hide = true)]
    RecordNMinusOneSameSchemaState(adopter_same_schema_compatibility::Inputs),
    #[command(hide = true)]
    PinAdopterRuntime(adopter_runtime::Inputs),
    #[command(hide = true)]
    ExtractStagedAcceptanceArtifact {
        #[arg(long)]
        archive: PathBuf,
        #[arg(long)]
        directory: PathBuf,
    },
    #[command(hide = true)]
    ValidateStagedIntelPublication(staged_intel_publication::Inputs),
    #[command(hide = true)]
    ValidateStagedAppleSiliconDelivery(staged_intel_publication::Inputs),
    #[command(hide = true)]
    ValidateStagedAppleSiliconPublication(staged_intel_publication::Inputs),
    #[command(hide = true)]
    PublishStagedAppleSilicon(staged_intel_publication::Inputs),
    #[command(hide = true)]
    CreateStagedIntelRelease {
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        preflight: PathBuf,
        #[arg(long)]
        repository: String,
    },
    VerifyProviderRelease {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        dist: PathBuf,
        #[arg(long)]
        release_json: PathBuf,
        #[arg(long)]
        tag_commit: String,
    },
    ReduceCloseState {
        #[arg(last = true)]
        reasons: Vec<String>,
    },
    ValidateAdopterAcceptanceReceipt {
        #[arg(long)]
        receipt: PathBuf,
        #[arg(long)]
        phases: Option<PathBuf>,
        #[arg(long)]
        tag: String,
        #[arg(long)]
        kind: String,
    },
    PublicVersionConsistency {
        #[arg(long)]
        repo: PathBuf,
        #[arg(long)]
        repository: String,
        #[arg(long)]
        tag: String,
    },
    VersionConsistency {
        #[arg(long)]
        repo: PathBuf,
        #[arg(long, requires = "tag")]
        candidate: Option<String>,
        #[arg(long, requires = "candidate")]
        tag: Option<String>,
    },
}

fn main() -> ExitCode {
    #[cfg(unix)]
    if let Some(status) = isolation_fixture::scanner_fixture_entry() {
        return status;
    }
    run_entry(None)
}

pub fn run_entry(apple_silicon_host: Option<&AppleSiliconPublicationHost<'_>>) -> ExitCode {
    match run(Cli::parse().command, apple_silicon_host) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("cockpit-release: {error}");
            ExitCode::FAILURE
        }
    }
}

fn aggregate_candidate(
    dist: &std::path::Path,
    version: &str,
    tag: &str,
    commit: &str,
    cargo_lock_sha256: &str,
    repository: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let manifest =
        ReleaseManifest::from_staged_dist(version, tag, commit, cargo_lock_sha256, dist)?;
    write_candidate_manifest(dist, manifest, repository)
}

fn write_candidate_manifest(
    dist: &std::path::Path,
    manifest: ReleaseManifest,
    repository: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let formula = render_formula(&manifest, production_formula_source(repository)?)?;
    let manifest_path = dist.join("release-manifest.json");
    fs::write(&manifest_path, manifest.canonical_bytes()?)?;
    let formula_dir = dist.join("Formula");
    fs::create_dir_all(&formula_dir)?;
    fs::write(formula_dir.join("ai-cockpit.rb"), formula)?;
    let manifest = ReleaseManifest::parse_str(&fs::read_to_string(&manifest_path)?)?;
    write_checksums(&manifest, dist)?;
    let manifest = ReleaseManifest::parse_str(&fs::read_to_string(manifest_path)?)?;
    let validated = manifest.validate_staged(dist)?;
    println!("validated {} files", validated.files.len());
    Ok(())
}

fn run(
    command: Command,
    apple_silicon_host: Option<&AppleSiliconPublicationHost<'_>>,
) -> Result<ExitCode, Box<dyn std::error::Error>> {
    match command {
        Command::Package {
            executable,
            license,
            readme,
            target,
            output,
        } => {
            let input = PackageInput {
                executable,
                license,
                readme,
                target: ArchiveTarget::from_rust_target(&target)?,
            };
            let record = package_archive(&input, &output)?;
            build_artifacts::print_archive_record(&record)?;
        }
        Command::WorkspaceVersion => println!("{}", build_artifacts::workspace_version()?),
        Command::IsolationManifest {
            root,
            scanner,
            source_checkout_output,
            output,
            check_containment_of,
        } => {
            return isolation_fallback::run(
                &root,
                &scanner,
                source_checkout_output.as_deref(),
                output.as_deref(),
                check_containment_of.as_deref(),
            );
        }
        #[cfg(unix)]
        Command::IsolationManifestRegression { repo } => {
            return Ok(isolation_fixture::run(&repo)?);
        }
        Command::ReleaseGateSourcePolicy { repo } => {
            return Ok(workflow_version_policy::run_release_gate_regression(&repo)?);
        }
        Command::WorkflowSourcePolicy { workflow } => {
            return Ok(workflow_version_policy::run_full_source_policy(&workflow)?);
        }
        Command::WorkflowVersionPolicy { workflow, check } => return Ok(check.run(&workflow)?),
        Command::PackageBuildArtifacts { target } => build_artifacts::package(&target)?,
        Command::BindBuildSbom { target } => build_artifacts::bind_sbom(&target)?,
        Command::Inspect { archive, target } => {
            let inspection = inspect_archive(&archive, ArchiveTarget::from_rust_target(&target)?)?;
            println!("{}", serde_json::to_string(&inspection.members)?);
        }
        Command::BindSbom {
            sbom,
            archive,
            target,
            version,
        } => {
            let target = ArchiveTarget::from_rust_target(&target)?;
            bind_sbom_file(&sbom, &archive, target, &version)?;
            validate_sbom_binding(&sbom, &archive, target, &version)?;
        }
        Command::Validate {
            manifest,
            dist,
            archive_list,
            inspect_archives,
        } => {
            let manifest = ReleaseManifest::parse_str(&fs::read_to_string(manifest)?)?;
            let validated = manifest.validate_staged(&dist)?;
            if let Some(path) = archive_list {
                let mut listing = String::new();
                for artifact in manifest.artifacts() {
                    writeln!(
                        &mut listing,
                        "{}\t{}",
                        artifact.target, artifact.archive.filename
                    )?;
                }
                fs::write(path, listing)?;
            }
            println!("validated {} files", validated.files.len());
            if inspect_archives {
                for artifact in manifest.artifacts() {
                    let archive = dist.join(&artifact.archive.filename);
                    let target = ArchiveTarget::from_rust_target(&artifact.target)?;
                    let inspection = inspect_archive(&archive, target)?;
                    println!("{}", serde_json::to_string(&inspection.members)?);
                }
            }
        }
        Command::Manifest {
            dist,
            output,
            version,
            tag,
            commit,
            cargo_lock_sha256,
        } => {
            let manifest = ReleaseManifest::from_staged_dist(
                &version,
                &tag,
                &commit,
                &cargo_lock_sha256,
                &dist,
            )?;
            fs::write(&output, manifest.canonical_bytes()?)?;
        }
        Command::VerifyBuildSource { target } => {
            ci_aggregate::verify_build_source(target.as_deref())?
        }
        Command::CiAggregate { dist } => ci_aggregate::run(dist)?,
        Command::Aggregate {
            dist,
            version,
            tag,
            commit,
            cargo_lock_sha256,
            repository,
        } => {
            aggregate_candidate(
                &dist,
                &version,
                &tag,
                &commit,
                &cargo_lock_sha256,
                repository,
            )?;
        }
        Command::Checksums { manifest, dist } => {
            let manifest = ReleaseManifest::parse_str(&fs::read_to_string(manifest)?)?;
            write_checksums(&manifest, &dist)?;
            manifest.validate_staged(&dist)?;
        }
        Command::ServeFormulaArchive {
            manifest,
            dist,
            target,
        } => {
            let manifest = ReleaseManifest::parse_str(&fs::read_to_string(manifest)?)?;
            formula_smoke_server::serve(&manifest, &dist, &target)?;
        }
        Command::VerifySmokeArchive { dist, target } => {
            println!("{}", build_artifacts::verify_smoke_archive(&dist, &target)?);
        }
        Command::InspectBoundSmokeArchive { dist, target } => {
            let archive = build_artifacts::verify_smoke_archive(&dist, &target)?;
            let inspection = inspect_archive(
                &dist.join(archive),
                ArchiveTarget::from_rust_target(&target)?,
            )?;
            println!("{}", serde_json::to_string(&inspection.members)?);
        }
        Command::VerifyMacosRuntime { target } => build_artifacts::verify_macos_runtime(&target)?,
        Command::SealPlatformHelper { lane } => build_artifacts::seal_platform_helper(&lane)?,
        Command::RunHomebrewSmoke { dist, target } => {
            let result = homebrew_smoke::run(&dist, &target);
            if result.is_err() {
                ci_failure_record::record(
                    "homebrew_smoke",
                    Some(&target),
                    "smoke_failed",
                    None,
                    &[],
                    false,
                );
            }
            result?;
        }
        Command::VerifyPreviewNativeInstall { target } => preview_install::run(&target)?,
        Command::RunSmokeArchive { dist, target } => {
            let result = build_artifacts::run_smoke_archive(&dist, &target);
            if result.is_err() {
                ci_failure_record::record(
                    "archive_smoke",
                    Some(&target),
                    "smoke_failed_before_exit",
                    None,
                    &[],
                    false,
                );
            }
            return result;
        }
        Command::FormulaArchiveReference { manifest, target } => {
            let manifest = ReleaseManifest::parse_str(&fs::read_to_string(manifest)?)?;
            let archive = manifest
                .artifacts()
                .iter()
                .find(|artifact| artifact.target == target)
                .ok_or_else(|| format!("release manifest has no archive for target {target}"))?;
            println!("{}\t{}", manifest.tag, archive.archive.filename);
        }
        Command::Formula {
            manifest,
            output,
            fixture_base_url,
            repository,
        } => {
            write_formula(&manifest, &output, fixture_base_url, repository)?;
        }
        Command::Handoff {
            repository,
            output,
            workflow_ref,
            run_id,
            tag,
            commit,
            provider_release_id,
            manifest_sha256,
            formula_sha256,
            issued_at,
            expires_at,
        } => {
            let issued_at: DateTime<Utc> = issued_at.parse::<DateTime<Utc>>()?;
            let expires_at: DateTime<Utc> = expires_at.parse::<DateTime<Utc>>()?;
            let repository = selected_formula_repository(repository)?;
            let destination = formula_tap_for_release(&repository)?;
            let handoff = HandoffDocument::new(
                Issuer {
                    repository,
                    workflow_ref,
                    run_id,
                },
                Destination {
                    repository: destination,
                    base_ref: "main".into(),
                    path: "Formula/ai-cockpit.rb".into(),
                },
                ReleaseBinding {
                    tag,
                    commit,
                    provider_release_id,
                    manifest_sha256,
                    formula_sha256,
                },
                "open_pull_request".into(),
                issued_at,
                expires_at,
            )?;
            fs::write(output, handoff.canonical_bytes()?)?;
        }
        Command::ValidateHandoff {
            repository,
            handoff,
            tag,
            commit,
            provider_release_id,
            manifest_sha256,
            formula_sha256,
        } => {
            let repository = selected_formula_repository(repository)?;
            let document = read_bound_publish_handoff(
                &handoff,
                &repository,
                &ReleaseBinding {
                    tag,
                    commit,
                    provider_release_id,
                    manifest_sha256,
                    formula_sha256,
                },
            )?;
            println!(
                "{}",
                serde_json::to_string(&serde_json::json!({
                    "tag": document.release.tag,
                    "commit": document.release.commit,
                    "providerReleaseId": document.release.provider_release_id,
                    "requestId": document.request_id,
                }))?
            );
        }
        Command::SelectedReleaseHandoff { release, output } => {
            let verified = release.verify()?;
            let document = SelectedReleaseHandoff::from_verified(&verified);
            document.verified_runtime_digest(&release.dist)?;
            fs::write(output, document.canonical_bytes()?)?;
        }
        Command::ValidateSelectedReleaseHandoff { release, handoff } => {
            println!("{}", validate_selected_handoff(&release, &handoff)?);
        }
        Command::ValidateSelectedReleaseCloseInputs {
            release,
            handoff,
            repository,
            source_repository_id,
            install,
            upgrade,
            from_tag,
        } => {
            let verified = release.verify()?;
            let bytes = fs::read(handoff)?;
            let binding = SelectedReleaseHandoff::bind_close(&bytes, &verified)?;
            let document = SelectedReleaseHandoff::from_verified(&verified);
            document.validate_public_close_inputs(
                &repository,
                &source_repository_id,
                &release.dist,
                &install,
                &upgrade,
                &from_tag,
            )?;
            print!("{}", String::from_utf8(binding.canonical_bytes()?)?);
        }
        Command::AcceptancePlan {
            scope,
            identity,
            receipts,
            output,
        } => {
            let identity: cockpit_release::acceptance::ReleaseIdentity =
                serde_json::from_slice(&fs::read(identity)?)?;
            let store = PhaseReceiptStore::load(&receipts, &identity)?;
            let scope = parse_acceptance_scope(&scope)?;
            let plan = store.plan_for_scope(scope)?;
            write_acceptance_plan(&output, &identity, scope, &plan.actions)?;
        }
        Command::AcceptanceRecord {
            scope,
            identity,
            receipts,
            phase,
            evidence,
            attempt,
            plan_output,
        } => {
            let identity: cockpit_release::acceptance::ReleaseIdentity =
                serde_json::from_slice(&fs::read(identity)?)?;
            let phase = parse_release_phase(&phase)?;
            let scope = parse_acceptance_scope(&scope)?;
            let store = PhaseReceiptStore::update_atomic(&receipts, &identity, |store| {
                store.record_success(phase, attempt, phase.as_str(), &evidence)
            })?;
            let plan = store.plan_for_scope(scope)?;
            if let Some(action) = plan_for_phase(&plan, phase) {
                println!("{}", serde_json::to_string(action)?);
            }
            if let Some(output) = plan_output {
                write_acceptance_plan(&output, &identity, scope, &plan.actions)?;
            }
        }
        Command::CleanAdopterRunRoot(inputs) => {
            adopter_cleanup::run(inputs)?;
        }
        #[cfg(windows)]
        Command::AdopterWindowsCleanup(inputs) => {
            return Ok(adopter_windows_cleanup::run(inputs)?);
        }
        Command::RecordAdopterCleanup(inputs) => {
            adopter_cleanup_evidence::record(inputs)?;
        }
        Command::AdopterPhaseProgress(inputs) => {
            return Ok(adopter_phase_progress::run(inputs)?);
        }
        Command::AdopterSourceIntegrity(inputs) => {
            return adopter_source_integrity::run(inputs);
        }
        Command::SummarizeAdopterResult(inputs) => {
            return Ok(adopter_result_summary::run(inputs)?);
        }
        Command::AdopterUpgradeReportFinish(inputs) => {
            return Ok(adopter_upgrade_report_finish::run(inputs)?);
        }
        Command::RenderAdopterUpgradePhaseIdentity(inputs) => {
            adopter_upgrade_identity::run(inputs)?;
        }
        Command::RenderUpgradeAcceptanceSummary(inputs) => {
            let steps = match cockpit_release::upgrade_acceptance_summary::read_steps_jsonl(
                std::path::Path::new(&inputs.steps_jsonl),
            ) {
                Ok(steps) => steps,
                Err(error) => {
                    eprintln!("cockpit-release: invalid upgrade acceptance steps: {error}");
                    return Ok(ExitCode::from(2));
                }
            };
            let rendered = cockpit_release::upgrade_acceptance_summary::render(
                cockpit_release::upgrade_acceptance_summary::UpgradeAcceptanceSummaryInput {
                    started_at: inputs.started_at,
                    finished_at: inputs.finished_at,
                    exit_code: match inputs.adopter_acceptance {
                        UpgradeAcceptanceOutcome::Passed => 0,
                        UpgradeAcceptanceOutcome::Failed => 1,
                    },
                    release_published: inputs.release_published,
                    staged_candidate: inputs.staged_candidate,
                    repository: inputs.repository,
                    from_tag: inputs.from_tag,
                    to_tag: inputs.to_tag,
                    target: inputs.target,
                    rust_toolchain: Some(inputs.rust_toolchain),
                    from_runtime_version: Some(inputs.from_runtime_version),
                    to_runtime_version: Some(inputs.to_runtime_version),
                    from_runtime_digest: Some(inputs.from_runtime_digest),
                    to_runtime_digest: Some(inputs.to_runtime_digest),
                    repository_id: Some(inputs.repository_id),
                    source_repository_id: Some(inputs.source_repository_id),
                    close_decision:
                        cockpit_release::upgrade_acceptance_summary::UpgradeCloseDecision {
                            validated: inputs.close_decision_validated,
                            work_item_id: Some(inputs.close_decision_work_item),
                            repository_id: Some(inputs.close_decision_repository_id),
                            artifact_path: Some(inputs.close_decision_path),
                            digest: Some(inputs.close_decision_digest),
                        },
                    steps,
                    failure_reason: Some(inputs.failure_reason),
                },
            )?;
            std::io::Write::write_all(&mut std::io::stdout().lock(), rendered.as_bytes())?;
        }
        Command::RenderUpgradeAcceptanceStep(inputs) => {
            let rendered = cockpit_release::upgrade_acceptance_summary::render_step(
                &inputs.name,
                &inputs.state,
                Some(&inputs.reason),
            )?;
            let mut stdout = std::io::stdout().lock();
            std::io::Write::write_all(&mut stdout, rendered.as_bytes())?;
            std::io::Write::write_all(&mut stdout, b"\n")?;
        }
        Command::UpdateUpgradeAcceptanceReport(inputs) => {
            let mut input = Vec::new();
            std::io::Read::read_to_end(&mut std::io::stdin().lock(), &mut input)?;
            let update = match inputs.operation {
                UpgradeAcceptanceReportUpdateOperation::Cleanup { state, reason } => {
                    cockpit_release::upgrade_acceptance_summary::AcceptanceReportUpdate::Cleanup {
                        state,
                        reason,
                    }
                }
                UpgradeAcceptanceReportUpdateOperation::MarkFailed { reason } => {
                    cockpit_release::upgrade_acceptance_summary::AcceptanceReportUpdate::MarkFailed {
                        reason,
                    }
                }
            };
            let rendered =
                cockpit_release::upgrade_acceptance_summary::update_report(&input, update)?;
            std::io::Write::write_all(&mut std::io::stdout().lock(), rendered.as_bytes())?;
        }
        Command::AcceptanceClose {
            scope,
            identity,
            receipts,
            output,
            evidence,
            attempt,
        } => {
            match adopter_close::record(
                parse_acceptance_scope(&scope)?,
                &identity,
                &receipts,
                &output,
                &evidence,
                attempt,
            ) {
                Ok(action) => println!("{action}"),
                Err(error) => {
                    if let Some(source) = error.source_error() {
                        eprintln!("cockpit-release: {source}");
                    }
                    println!("{}", error.failure_reason());
                    return Ok(ExitCode::FAILURE);
                }
            }
        }
        Command::AcceptanceRecordFailure {
            scope,
            identity,
            receipts,
            phase,
            failure_kind,
            failure_code,
            diagnostic,
            attempt,
        } => {
            let identity: cockpit_release::acceptance::ReleaseIdentity =
                serde_json::from_slice(&fs::read(identity)?)?;
            let phase = parse_release_phase(&phase)?;
            let scope = parse_acceptance_scope(&scope)?;
            let kind = parse_failure_kind(&failure_kind)?;
            let failure =
                cockpit_release::recovery::PhaseFailure::new(kind, failure_code, diagnostic);
            let store = PhaseReceiptStore::update_atomic(&receipts, &identity, |store| {
                store.record_failure(phase, attempt, failure)
            })?;
            if let Some(action) = plan_for_phase(&store.plan_for_scope(scope)?, phase) {
                println!("{}", serde_json::to_string(action)?);
            }
        }
        Command::StagedAcceptanceChecksums {
            directory,
            write,
            exclude_nested_sha256sums,
        } => {
            let mode = match (write, exclude_nested_sha256sums) {
                (false, false) => staged_acceptance_checksums::ChecksumMode::Verify,
                (true, false) => staged_acceptance_checksums::ChecksumMode::Write,
                (true, true) => staged_acceptance_checksums::ChecksumMode::WriteExcludingNestedSums,
                (false, true) => {
                    return Err(
                        "nested SHA256SUMS exclusion is only valid while generating checksums"
                            .into(),
                    );
                }
            };
            staged_acceptance_checksums::run(&directory, mode)?;
        }
        Command::StagedAttemptArtifact {
            operation,
            stage,
            output,
        } => {
            staged_attempt_artifact::run(&operation, &stage, &output)?;
        }
        #[cfg(target_os = "linux")]
        Command::RunStagedAcceptance {
            stage,
            source_repo,
            output,
        } => {
            return staged_attempt_artifact::execute(&stage, source_repo, output);
        }
        Command::VerifyStagedAttemptBinding {
            directory,
            stage,
            prior_attempt,
        } => {
            staged_acceptance_archive::verify_attempt_binding(&directory, &stage, prior_attempt)?;
        }
        Command::VerifyAdopterDownload(inputs) => {
            println!("{}", adopter_download::verify(inputs)?);
        }
        Command::PlanAdopterPublicDownload(inputs) => {
            println!("{}", adopter_download::public_plan(inputs)?);
        }
        Command::FetchAdopterReleaseMetadata(inputs) => {
            adopter_download::fetch_metadata(inputs)?;
        }
        Command::FetchAdopterPublicAssets(inputs) => {
            adopter_download::fetch(inputs)?;
        }
        Command::PrepareAdopterCandidate(inputs) => {
            println!("{}", adopter_candidate::prepare(inputs)?);
        }
        Command::CompleteAdopterCandidateHandoff(inputs) => {
            let (version, digest) = adopter_candidate_handoff::run(inputs)?;
            println!("{version}\t{digest}");
        }
        Command::RunAdopterRuntimeStep(inputs) => {
            if let Some(status) = adopter_runtime_command::run(inputs)?
                && !status.success()
            {
                std::process::exit(adopter_runtime_command::exit_code(status));
            }
        }
        Command::RunAdopterInstall(inputs) => {
            return Ok(adopter_runtime_command::install::run(inputs)?);
        }
        Command::RunAdopterInstallAcceptance(inputs) => {
            return Ok(adopter_install_acceptance::run(inputs)?);
        }
        #[cfg(any(
            target_os = "linux",
            target_os = "macos",
            all(windows, target_arch = "x86_64")
        ))]
        Command::AdopterAcceptance(inputs) => {
            return Ok(adopter_install_entry::run(inputs)?);
        }
        Command::RunAdopter(inputs) => {
            return Ok(adopter_runtime_command::run_ordinary(inputs)?);
        }
        Command::RunNMinusOneVerification(inputs) => {
            return Ok(adopter_runtime_command::n_minus_one_verification::run(
                inputs,
            )?);
        }
        Command::RunNMinusOnePredecessor(inputs) => {
            return Ok(adopter_runtime_command::n_minus_one_predecessor::run(
                inputs,
            )?);
        }
        Command::RunNMinusOneUpgrade(inputs) => {
            return Ok(adopter_runtime_command::n_minus_one_upgrade::run(inputs)?);
        }
        #[cfg(any(
            target_os = "linux",
            target_os = "macos",
            all(windows, target_arch = "x86_64")
        ))]
        Command::AdopterUpgradeAcceptance(inputs) => {
            return Ok(adopter_upgrade_entry::run(inputs)?);
        }
        Command::ValidateNMinusOneFinishStatus(inputs) => {
            return Ok(adopter_runtime_command::n_minus_one_finish_status::run(
                inputs,
            ));
        }
        Command::AdopterNMinusOneHistory(inputs) => {
            return Ok(adopter_runtime_command::n_minus_one_history::run(inputs)?);
        }
        Command::ScaffoldAdopter(inputs) => {
            adopter_scaffold::run(inputs)?;
        }
        Command::PrepareNMinusOneFixture(inputs) => {
            return Ok(adopter_scaffold::prepare_n_minus_one_fixture(inputs)?);
        }
        Command::ValidateNMinusOneMigrationReceipt(inputs) => {
            return Ok(adopter_migration_receipt::validate(inputs));
        }
        Command::RecordNMinusOneSameSchemaState(inputs) => {
            return adopter_same_schema_compatibility::record(inputs);
        }
        Command::PinAdopterRuntime(inputs) => {
            println!("{}", adopter_runtime::pin(inputs)?);
        }
        Command::ExtractStagedAcceptanceArtifact { archive, directory } => {
            staged_acceptance_archive::extract(&archive, &directory)?;
        }
        Command::ValidateStagedIntelPublication(inputs) => {
            staged_intel_publication::validate(&inputs)?;
        }
        Command::ValidateStagedAppleSiliconDelivery(inputs) => {
            staged_intel_publication::validate_apple_silicon_delivery(&inputs)?;
        }
        Command::ValidateStagedAppleSiliconPublication(inputs) => {
            staged_intel_publication::validate_apple_silicon_publication(
                &inputs,
                apple_silicon_host,
            )?;
        }
        Command::PublishStagedAppleSilicon(inputs) => {
            println!(
                "{}",
                staged_intel_publication::publish_apple_silicon(&inputs, apple_silicon_host)?
            );
        }
        Command::CreateStagedIntelRelease {
            dist,
            preflight,
            repository,
        } => {
            staged_intel_publication::create_staged_intel_release(&dist, &preflight, &repository)?;
        }
        Command::VerifyProviderRelease {
            manifest,
            dist,
            release_json,
            tag_commit,
        } => {
            let receipt = verify_existing_release(&manifest, &dist, &release_json, &tag_commit)?;
            println!("{}", serde_json::to_string(&receipt)?);
        }
        Command::ReduceCloseState { reasons } => {
            let state = if reasons.is_empty() {
                "passed"
            } else {
                "failed"
            };
            println!(
                "{}",
                serde_json::json!({"state": state, "failureRoots": reasons})
            );
        }
        Command::ValidateAdopterAcceptanceReceipt {
            receipt,
            phases,
            tag,
            kind,
        } => {
            adopter_receipt::validate(
                &receipt,
                phases
                    .as_deref()
                    .unwrap_or_else(|| std::path::Path::new("")),
                &tag,
                &kind,
            )
            .map_err(|error| format!("adopter acceptance receipt validation failed: {error}"))?;
        }
        Command::PublicVersionConsistency {
            repo,
            repository,
            tag,
        } => {
            cockpit_verification::workflow_structure::validate_release_version_route_in_repository(
                &repo,
            )?;
            validate_public_release_assets(&repo, &repository, &tag)?;
            println!("post-release public asset check passed: {tag} ({repository})");
        }
        Command::VersionConsistency {
            repo,
            candidate,
            tag,
        } => {
            if let (Some(candidate), Some(tag)) = (candidate, tag) {
                let report = cockpit_cli::candidate_version::validate_candidate_snapshot(
                    &repo, &candidate, &tag,
                )?;
                println!("{}", serde_json::to_string(&report)?);
                return Ok(ExitCode::SUCCESS);
            }
            let report = validate_source(&repo)?;
            println!("{}", serde_json::to_string(&report)?);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn read_bound_publish_handoff(
    path: &std::path::Path,
    repository: &str,
    expected: &ReleaseBinding,
) -> anyhow::Result<HandoffDocument> {
    validate_bound_publish_handoff(&fs::read_to_string(path)?, repository, expected)
}

fn validate_bound_publish_handoff(
    contents: &str,
    repository: &str,
    expected: &ReleaseBinding,
) -> anyhow::Result<HandoffDocument> {
    let document = HandoffDocument::parse_str(contents)?;
    document.validate(repository, Utc::now())?;
    anyhow::ensure!(
        &document.release == expected,
        "handoff does not bind the requested public Release"
    );
    Ok(document)
}

fn validate_selected_handoff(
    release: &SelectedReleaseInputs,
    handoff: &std::path::Path,
) -> anyhow::Result<String> {
    let verified = release.verify()?;
    let bytes = fs::read(handoff)?;
    SelectedReleaseHandoff::bind_close(&bytes, &verified)?;
    SelectedReleaseHandoff::from_verified(&verified).verified_runtime_digest(&release.dist)?;
    use sha2::Digest;
    Ok(format!(
        "sha256:{}",
        hex::encode(sha2::Sha256::digest(bytes))
    ))
}

fn parse_failure_kind(value: &str) -> Result<cockpit_release::recovery::FailureKind, String> {
    use cockpit_release::recovery::FailureKind;
    match value {
        "interruption" => Ok(FailureKind::Interruption),
        "timeout" => Ok(FailureKind::Timeout),
        "network" => Ok(FailureKind::Network),
        "runner" => Ok(FailureKind::Runner),
        "cleanup" => Ok(FailureKind::Cleanup),
        "input_changed" => Ok(FailureKind::InputChanged),
        "validation" => Ok(FailureKind::Validation),
        "identity_mismatch" => Ok(FailureKind::IdentityMismatch),
        "scope_changed" => Ok(FailureKind::ScopeChanged),
        "authority_changed" => Ok(FailureKind::AuthorityChanged),
        "base_changed" => Ok(FailureKind::BaseChanged),
        "already_published" => Ok(FailureKind::AlreadyPublished),
        "unknown" => Ok(FailureKind::Unknown),
        _ => Err(format!("unknown failure kind: {value}")),
    }
}

fn parse_release_phase(value: &str) -> Result<cockpit_release::acceptance::ReleasePhase, String> {
    use cockpit_release::acceptance::ReleasePhase;
    match value {
        "prepare" => Ok(ReleasePhase::Prepare),
        "source_verification_build" => Ok(ReleasePhase::SourceVerificationBuild),
        "candidate_acceptance" => Ok(ReleasePhase::CandidateAcceptance),
        "publish" => Ok(ReleasePhase::Publish),
        "public_acceptance" => Ok(ReleasePhase::PublicAcceptance),
        "close" => Ok(ReleasePhase::Close),
        _ => Err(format!("unknown release phase: {value}")),
    }
}

fn parse_acceptance_scope(
    value: &str,
) -> Result<cockpit_release::acceptance::AcceptanceScope, String> {
    use cockpit_release::acceptance::AcceptanceScope;
    match value {
        "full" => Ok(AcceptanceScope::Full),
        "candidate" => Ok(AcceptanceScope::Candidate),
        "public" => Ok(AcceptanceScope::Public),
        _ => Err(format!("unknown acceptance scope: {value}")),
    }
}

fn write_acceptance_plan(
    output: &std::path::Path,
    identity: &cockpit_release::acceptance::ReleaseIdentity,
    scope: cockpit_release::acceptance::AcceptanceScope,
    actions: impl serde::Serialize,
) -> Result<(), Box<dyn std::error::Error>> {
    let document = serde_json::json!({
        "schemaVersion": 1,
        "scope": scope,
        "identityDigest": identity.digest(),
        "actions": actions,
    });
    fs::write(output, serde_json::to_vec_pretty(&document)?)?;
    Ok(())
}

fn selected_formula_repository(repository: Option<String>) -> anyhow::Result<String> {
    let hosted_repository = std::env::var("GITHUB_REPOSITORY").ok();
    if let (Some(explicit), Some(hosted)) = (&repository, &hosted_repository) {
        anyhow::ensure!(
            explicit == hosted,
            "Formula repository differs from the workflow repository"
        );
    }
    repository
        .or(hosted_repository)
        .ok_or_else(|| anyhow::anyhow!("provide --repository for the production release"))
}

fn production_formula_source(repository: Option<String>) -> anyhow::Result<FormulaSource> {
    let repository = selected_formula_repository(repository)?;
    Ok(FormulaSource::Production {
        release_origin: format!("https://github.com/{repository}/releases/download/"),
    })
}

fn write_formula(
    manifest_path: &std::path::Path,
    output: &std::path::Path,
    fixture_base_url: Option<String>,
    repository: Option<String>,
) -> Result<(), Box<dyn std::error::Error>> {
    let manifest = ReleaseManifest::parse_str(&fs::read_to_string(manifest_path)?)?;
    let source = if let Some(base_url) = fixture_base_url {
        FormulaSource::Fixture { base_url }
    } else {
        production_formula_source(repository)?
    };
    fs::write(output, render_formula(&manifest, source)?)?;
    Ok(())
}
