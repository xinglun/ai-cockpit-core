use anyhow::{Context, Result};
use clap::{ArgAction, Args, Parser, Subcommand};
use cockpit_agent::AgentExitCode;
use cockpit_git::GitRepository;
use cockpit_knowledge::{Query, query_with_metrics};
use cockpit_protocol::{
    AgentProvider, ConcurrencyBoundary, CoordinationEvent, CoordinationRequest,
    CoordinationRequestState, DataClassification, DelegatedEvidence, ENVIRONMENT_DRIFT_CAPABILITY,
    EvidenceAssurance, EvidencePersistence, EvidenceRetention, HumanDecision,
    ReleaseEvidenceBinding, ReleasePlan, ReleasePlanEnvelope, ReleasePublishTarget,
    ReleaseRequestInput, RepositoryConfig, RuntimeCapabilityBinding, RuntimeContext,
    VerificationStage, VerificationTier, WorktreeRegistration, validate_protocol_version,
};
use cockpit_repository::{
    RepositoryVerificationPolicy, RepositoryVerificationRequest, WorkItemStartOptions,
    archive_historical_work_item_with_runtime, close_work_item_with_decision_and_runtime,
    close_work_item_with_structured_decision_and_runtime, generate_knowledge,
    preflight_work_item_with_caller, prepare_archive_outcome_delivery,
    retire_active_work_item_with_runtime, scaffold_work_item,
};
use cockpit_verification::gate_plan::{
    GATE_PLAN_FAILURE_EXIT_CODE, GatePlan, GatePlanError, GatePlanFailure, GatePlanInput,
    failure_metadata, load_manifest, plan_gate_route, read_hosted_evidence, validate_gate_plan,
    validate_lifecycle_summary,
};
use cockpit_verification::incremental_impact::{ChangeKind, ChangedPath, DevelopmentImpactReceipt};
use serde::de::DeserializeOwned;
use serde_json::json;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

mod ci_quality_route;
mod cognitive_benefit;
pub mod dependency_audit;
mod dependency_audit_verdict;
mod development_impact;
mod documentation_acceptance;
mod documentation_reader;
mod first_party_script_policy;
mod historical_applicability;
mod historical_gate_receipt;
mod hosted_runtime_artifacts;
mod hosted_runtime_command;
mod hosted_runtime_orchestrator;
mod hosted_worktree_cleanup;
mod local_process_diagnostics;
mod local_repository_gates;
mod managed_verification;
mod native_gate_execution;
mod native_governance_integrity;
mod no_warnings;
mod parity_fixture_documents;
mod pending_parity_registry;
mod pending_parity_registry_binding;
mod pending_parity_registry_history;
mod pending_parity_registry_lifecycle;
mod process_observer_test_runner;
mod public_help;
mod reference_inventory_gate;
mod reference_source_policy;
mod release_plan_resolution;
mod release_transition;
mod repository_gate_inventory;
mod repository_gate_report;
mod repository_precheck;
mod repository_setup;
mod runtime_identity;
mod scoped_release_stage;
mod windows_suite_aggregation;
mod work_item_selection;
mod workspace_package_runner;
mod zip_directory;

#[derive(Debug, Parser)]
#[command(
    about = "Inspect, verify and govern repository work with explicit authority and evidence"
)]
#[command(name = "ai-cockpit", version)]
struct Cli {
    #[arg(
        help = "Explicit request-scoped caller metadata, never inferred from a policy or environment"
    )]
    #[arg(long, global = true)]
    task_caller: Option<PathBuf>,
    #[command(subcommand)]
    command: CommandKind,
}

#[derive(Debug)]
struct GatePlanCliFailure {
    detail: String,
    payload: GatePlanFailure,
}

impl GatePlanCliFailure {
    fn from_error(error: anyhow::Error) -> Self {
        let detail = format!("{error:#}");
        Self {
            payload: failure_metadata(&detail),
            detail,
        }
    }
}

impl std::fmt::Display for GatePlanCliFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.detail)
    }
}

impl std::error::Error for GatePlanCliFailure {}

#[derive(Debug, Subcommand)]
enum CommandKind {
    #[command(
        about = "Inspect repository identity, integration and Runtime capabilities without modifying them"
    )]
    Inspect {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(
            help = "Emit the stable machine-readable JSON projection. This is also the default output for this read-only diagnostic"
        )]
        #[arg(long)]
        json: bool,
    },
    #[command(
        about = "Evaluate a Contract against current repository facts and record its preflight decision"
    )]
    Preflight {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(
            help = "Path to the Contract JSON file for this operation",
            required_unless_present = "id"
        )]
        #[arg(long)]
        contract: Option<PathBuf>,
        #[arg(
            long,
            conflicts_with = "contract",
            help = "Use the current bound Contract for an accepted activation recovery awaiting review"
        )]
        id: Option<String>,
    },
    #[command(
        about = "Observe current repository facts and governance without running project checks"
    )]
    Observe {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
    },
    #[command(
        about = "Emit a deterministic JSONL filesystem isolation manifest in one Rust process. `--paths-file` accepts a NUL-delimited source path list when Git, rather than a whole-tree walk, defines the source boundary"
    )]
    IsolationManifest {
        #[arg(help = "Root directory whose filesystem entries are inspected")]
        #[arg(long)]
        root: PathBuf,
        #[arg(help = "Destination output file; stdout is used when this option is omitted")]
        #[arg(long)]
        output: Option<PathBuf>,
        #[arg(help = "NUL-delimited relative source path list supplied by Git")]
        #[arg(long)]
        paths_file: Option<PathBuf>,
        #[arg(
            help = "Relative output directory whose ancestor metadata is masked in a source-checkout manifest"
        )]
        #[arg(long)]
        mask_ancestors_of: Option<PathBuf>,
        #[arg(
            long,
            conflicts_with_all = ["paths_file", "mask_ancestors_of"],
            help = "Select Git checkout paths and .ai entries, excluding the given output directory"
        )]
        source_checkout_output: Option<PathBuf>,
        #[arg(
            long,
            help = "Check symlink containment in an existing JSON Lines isolation manifest",
            conflicts_with_all = ["output", "paths_file", "mask_ancestors_of", "source_checkout_output"]
        )]
        check_containment_of: Option<PathBuf>,
    },
    #[command(about = "Attach this repository and write its local AI Cockpit integration records")]
    Attach {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(
            long,
            value_name = "REMOTE:BRANCH",
            conflicts_with = "list_development_bases",
            help = "Set the project's exact tracked development target, for example origin:develop"
        )]
        development_base: Option<String>,
        #[arg(
            long,
            help = "List locally observed development base choices as JSON without attaching"
        )]
        list_development_bases: bool,
        #[arg(
            long,
            help = "Do not prompt for a development base; if multiple choices exist on first attach, supply --development-base"
        )]
        non_interactive: bool,
    },
    #[command(about = "Show current repository governance, evidence and recommended next actions")]
    Status {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(
            help = "Emit the stable machine-readable JSON projection. This is also the default output for this read-only diagnostic"
        )]
        #[arg(long)]
        json: bool,
    },
    #[command(
        about = "Check compatibility between this Runtime and the attached repository protocol"
    )]
    Compatibility {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
    },
    #[command(about = "Plan or explicitly apply an attached repository protocol migration")]
    Migrate {
        #[command(subcommand)]
        command: MigrateCommand,
    },
    #[command(about = "Declare and start an implementation Work Item through native admission")]
    Start {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Human-owned intent for the Work Item")]
        #[arg(long)]
        intent: String,
        #[arg(help = "Concrete goal the Work Item must achieve")]
        #[arg(long)]
        goal: String,
        #[arg(help = "Comma-separated repository-relative paths or supported scope patterns")]
        #[arg(long, value_delimiter = ',')]
        scope: Vec<String>,
        #[arg(help = "Comma-separated paths or patterns that remain explicitly excluded")]
        #[arg(long, value_delimiter = ',')]
        out_of_scope: Vec<String>,
        #[arg(help = "Declared risk classification; it does not grant authority")]
        #[arg(long, default_value = "normal")]
        risk: String,
        #[arg(help = "Declared authority state; native evidence must still justify it")]
        #[arg(long, default_value = "missing")]
        authority: String,
        #[arg(
            help = "Repeat this option for multiple criteria.  Acceptance text is governance prose and may legitimately contain commas; parsing it as a delimiter silently changes the Contract bytes"
        )]
        #[arg(long, action = ArgAction::Append)]
        acceptance: Vec<String>,
        #[arg(
            help = "Required evidence classes. Supported forms: verification, verification_receipt, verification-receipt, delegated:<provider>, delegated_evidence, external_evidence, or a non-empty custom label. Lifecycle stage names such as public-install belong to later evidence and are rejected at this boundary"
        )]
        #[arg(long, value_delimiter = ',')]
        required_evidence: Vec<String>,
        #[arg(
            help = "Explicit verification command; repeat for multiple commands. When omitted, Runtime records the repository-observed default"
        )]
        #[arg(long, action = ArgAction::Append)]
        verification: Vec<String>,
        #[arg(help = "JSON array of typed, unverified ScenarioCoverageEntry plans")]
        #[arg(long)]
        scenario_coverage: Option<PathBuf>,
        #[arg(help = "Explicit local development-review policy; requires formal owner review")]
        #[arg(long)]
        development_review: Option<PathBuf>,
        #[arg(help = "Explicit bounded local policy; declaration alone does not approve it")]
        #[arg(long)]
        task_authorization: Option<PathBuf>,
        #[arg(
            help = "Persist preflight and create one before-edit checkpoint when the decision has no blockers or human-confirmation boundary"
        )]
        #[arg(long, default_value_t = false)]
        prepare: bool,
        #[arg(help = "Source reference to append before preflight; repeat for multiple")]
        #[arg(long, action = ArgAction::Append)]
        source: Vec<String>,
    },
    #[command(about = "Record the native before-edit checkpoint for a Work Item")]
    Checkpoint {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(
        about = "Evaluate current evidence and governance before marking a Work Item finish-ready"
    )]
    Finish {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Emit machine-only output without the human Outcome handoff on stderr")]
        #[arg(long)]
        json: bool,
        #[arg(
            help = "Conversation language for the human Outcome; when omitted the adapter locale/environment is used"
        )]
        #[arg(
            long,
            value_parser = clap::builder::PossibleValuesParser::new(
                cockpit_protocol::WORK_ITEM_OUTCOME_LANGUAGE_VALUES.iter().copied()
            )
        )]
        language: Option<String>,
    },
    #[command(about = "Archive a finish-ready Work Item with its retained evidence")]
    Archive {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(
            help = "Emit valid JSON; the full Outcome remains in outcomeDelivery while the separate human handoff on stderr is suppressed"
        )]
        #[arg(long)]
        json: bool,
        #[arg(help = "Conversation language for the archived human Outcome delivery")]
        #[arg(
            long,
            value_parser = clap::builder::PossibleValuesParser::new(
                cockpit_protocol::WORK_ITEM_OUTCOME_LANGUAGE_VALUES.iter().copied()
            )
        )]
        language: Option<String>,
    },
    #[command(
        about = "Archive complete schema-v2 evidence produced by an older Runtime. This explicit compatibility route does not rerun source verification; finalization and close remain required after archive"
    )]
    ArchiveHistorical {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(
            help = "Emit valid JSON; the full Outcome remains in outcomeDelivery while the separate human handoff is suppressed"
        )]
        #[arg(long)]
        json: bool,
        #[arg(help = "Conversation language for the archived human Outcome delivery")]
        #[arg(
            long,
            value_parser = clap::builder::PossibleValuesParser::new(
                cockpit_protocol::WORK_ITEM_OUTCOME_LANGUAGE_VALUES.iter().copied()
            )
        )]
        language: Option<String>,
    },
    #[command(about = "Record an explicit human close decision after required lifecycle checks")]
    Close {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Actual human decision to record; this option cannot create approval")]
        #[arg(long)]
        human_decision: String,
        #[arg(help = "Actor identity explicitly supplied for the decision or observation")]
        #[arg(long)]
        actor: Option<String>,
        #[arg(help = "Concrete source of the actual decision authority")]
        #[arg(long)]
        authority_source: Option<String>,
        #[arg(help = "Reason supporting the explicit decision or recovery")]
        #[arg(long)]
        reason: Option<String>,
        #[arg(help = "Comma-separated references to the evidence supporting this decision")]
        #[arg(long, value_delimiter = ',')]
        evidence_ref: Vec<String>,
        #[arg(help = "Comma-separated exact policy identifiers binding this decision")]
        #[arg(long, value_delimiter = ',')]
        policy_ref: Vec<String>,
        #[arg(help = "RFC 3339 timestamp at which the actual decision was made")]
        #[arg(long)]
        decided_at: Option<String>,
        #[arg(help = "Explicit condition required before paused work may resume")]
        #[arg(long)]
        resume_condition: Option<String>,
        #[arg(help = "Emit machine-only output without the human Outcome handoff on stderr")]
        #[arg(long)]
        json: bool,
        #[arg(help = "Conversation language for the human Outcome")]
        #[arg(
            long,
            value_parser = clap::builder::PossibleValuesParser::new(
                cockpit_protocol::WORK_ITEM_OUTCOME_LANGUAGE_VALUES.iter().copied()
            )
        )]
        language: Option<String>,
    },
    #[command(
        about = "Plan or execute bounded verification with exact command and evidence identities"
    )]
    Verify {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item to bind to this operation")]
        #[arg(long)]
        work_item: Option<String>,
        #[arg(help = "Explicit verification program; repeat for multiple commands")]
        #[arg(long, action = ArgAction::Append)]
        command: Vec<String>,
        #[arg(
            help = "Select exact current declared node IDs. Repeat to select several; omission selects the full declaration inventory. Selection is not full coverage"
        )]
        #[arg(long, action=ArgAction::Append, requires="work_item", conflicts_with_all=["command","args","archived_recovery"])]
        node: Vec<String>,
        #[arg(help = "Comma-separated program arguments, preserving their declared order")]
        #[arg(long, value_delimiter = ',')]
        args: Vec<String>,
        #[arg(
            help = "Maximum worker count. Work Item verification defaults to serial and rejects parallel requests until per-node dependencies and outputs can be verified by the Runtime"
        )]
        #[arg(long, default_value_t = 1)]
        workers: usize,
        #[arg(help = "Governance stage: task, pre_ci, pr, merge or release")]
        #[arg(long, default_value = "task")]
        stage: String,
        #[arg(
            help = "Finite command timeout in seconds. Explicit values require a finite Contract or repository policy ceiling; omission defaults to 600 seconds for Cargo package tests and 300 seconds otherwise"
        )]
        #[arg(long)]
        timeout_seconds: Option<u64>,
        #[arg(
            help = "Execute selected commands freshly, ignoring all reusable receipts. Omit --node for the final complete declared chain"
        )]
        #[arg(long)]
        fresh: bool,
        #[arg(
            help = "Resolve the route and emit its deterministic verification plan without spawning project verification commands"
        )]
        #[arg(long)]
        plan_only: bool,
        #[arg(
            help = "Required for pr/merge/release when no Work Item Contract supplies the immutable base revision"
        )]
        #[arg(long)]
        base_revision: Option<String>,
        #[arg(
            help = "Run one fresh, current-Runtime verification for an archived Work Item and append a source-integration recovery receipt"
        )]
        #[arg(long)]
        archived_recovery: bool,
    },
    #[command(
        about = "Evaluate the Contract/policy route without writing repository governance evidence.  CI uses this before executing its command gate"
    )]
    Gate {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Path to the Contract JSON file for this operation")]
        #[arg(long)]
        contract: PathBuf,
        #[arg(help = "Governance stage: task, pre_ci, pr, merge or release")]
        #[arg(long, default_value = "pr")]
        stage: String,
        #[arg(help = "Runner identity to record with this verification or gate")]
        #[arg(long, default_value = "hosted")]
        runner: String,
        #[arg(help = "Immutable base revision used for the source comparison")]
        #[arg(long)]
        base_revision: Option<String>,
        #[arg(
            help = "JSON report output path, relative to --repo unless absolute. Overwrites an existing file; paths inside .ai are rejected"
        )]
        #[arg(long)]
        report: Option<PathBuf>,
    },
    #[command(
        about = "Validate an existing Contract quality-gate report against its repository-bound route receipt without executing any gates"
    )]
    GateReport {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Path to the existing JSON report used by this operation")]
        #[arg(long)]
        report: PathBuf,
        #[arg(help = "Path to the repository-bound route receipt JSON")]
        #[arg(long)]
        route_receipt: PathBuf,
    },
    #[command(
        about = "Build or validate the shared Rust CI gate plan.  The compatibility Python route may delegate here so production and regression paths use one manifest/rule implementation"
    )]
    GatePlan {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Path to the gate manifest JSON")]
        #[arg(long)]
        manifest: PathBuf,
        #[arg(help = "Base revision for the gate route comparison")]
        #[arg(long)]
        base: Option<String>,
        #[arg(help = "Head revision for the gate route comparison")]
        #[arg(long)]
        head: Option<String>,
        #[arg(
            long,
            help = "Gate-manifest stage",
            value_parser = public_help::AdvertisedStringValues(&cockpit_verification::gate_plan::STAGES)
        )]
        stage: Option<String>,
        #[arg(help = "Declared risk classification; it does not grant authority")]
        #[arg(long)]
        risk: Option<String>,
        #[arg(help = "Path to the Contract JSON file for this operation")]
        #[arg(long)]
        contract: Option<PathBuf>,
        #[arg(
            long,
            help = "Requested gate profile",
            value_parser = public_help::AdvertisedStringValues(&cockpit_verification::gate_plan::PROFILES)
        )]
        profile: Option<String>,
        #[arg(help = "Receipt JSON output path; read it instead when --validate-receipt is set")]
        #[arg(long)]
        receipt: PathBuf,
        #[arg(help = "Validate an existing receipt against the same current facts")]
        #[arg(long)]
        validate_receipt: bool,
        #[arg(help = "Isolated repository used for the same hosted verification")]
        #[arg(long)]
        hosted_verification_repository: Option<PathBuf>,
        #[arg(help = "Same-job hosted verification orchestration record")]
        #[arg(long)]
        hosted_verification_orchestration: Option<PathBuf>,
        #[arg(long, hide = true)]
        run_hosted_workspace_packages: bool,
    },
    #[command(about = "Plan and execute the repository's local Rust gate route")]
    LocalGates {
        #[arg(long, help = "Repository checkout to verify")]
        repo: PathBuf,
        #[arg(long, help = "Repository gate manifest JSON")]
        manifest: PathBuf,
        #[arg(long, help = "Base revision for impact selection")]
        base: Option<String>,
        #[arg(long, default_value = "pre_ci", value_parser = ["task", "pre_ci", "merge"], help = "Local route stage (merge requires an existing full source-only route receipt)")]
        stage: String,
        #[arg(long, default_value = "normal", help = "Declared risk classification")]
        risk: String,
        #[arg(
            long,
            help = "Requested gate profile",
            value_parser = public_help::AdvertisedStringValues(&cockpit_verification::gate_plan::PROFILES)
        )]
        profile: Option<String>,
        #[arg(long, help = "Contract JSON for a Contract-bound route")]
        contract: Option<PathBuf>,
        #[arg(long, help = "Existing route receipt to validate")]
        route_receipt: Option<PathBuf>,
        #[arg(
            long,
            requires = "route_receipt",
            help = "Existing impact receipt to validate"
        )]
        impact_receipt: Option<PathBuf>,
        #[arg(
            long,
            help = "Existing Contract gate report for a Contract-bound route"
        )]
        contract_gate_report: Option<PathBuf>,
        #[arg(long, help = "Require this exact current HEAD")]
        expected_head: Option<String>,
        #[arg(long, help = "Require every gate in the route")]
        final_candidate: bool,
        #[arg(
            long,
            default_value = "target/repository-gates/gates.json",
            help = "Bounded gate report path"
        )]
        report: PathBuf,
        #[arg(long, help = "Optional local summary JSON path")]
        result: Option<PathBuf>,
        #[arg(long, default_value = "300", value_parser = native_gate_execution::parse_local_gate_timeout, help = "Per-gate timeout in seconds")]
        timeout_seconds: std::time::Duration,
    },
    #[command(
        about = "Derive or validate a bounded development impact selection from a full gate route"
    )]
    ImpactPlan {
        #[arg(help = "Repository whose current checkout and committed diff are inspected")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Full gate manifest used for route and impact selection")]
        #[arg(long)]
        manifest: PathBuf,
        #[arg(help = "Exact full gate route receipt bound to the current checkout")]
        #[arg(long)]
        route_receipt: PathBuf,
        #[arg(help = "Impact receipt output path, or existing path when validating")]
        #[arg(long)]
        receipt: PathBuf,
        #[arg(help = "Check an existing impact receipt against current repository facts")]
        #[arg(long)]
        validate_receipt: bool,
        #[arg(help = "Require a clean final candidate and select every required gate")]
        #[arg(long)]
        final_candidate: bool,
    },
    #[command(
        about = "Resolve a typed, identity-bound release request into one canonical ReleasePlan envelope. This command performs no build, verification, or publication work"
    )]
    ReleasePlan {
        #[arg(help = "Path to the typed JSON input required by this operation")]
        #[arg(long)]
        input: PathBuf,
        #[arg(help = "Destination output file; stdout is used when this option is omitted")]
        #[arg(long)]
        output: Option<PathBuf>,
    },
    #[command(about = "Inspect and manage policy-bound delegated evidence")]
    Evidence {
        #[command(subcommand)]
        command: EvidenceCommand,
    },
    #[command(about = "Query, export or evaluate repository audit observations")]
    Audit {
        #[command(subcommand)]
        command: AuditCommand,
    },
    #[command(
        about = "Declare, inspect and advance Work Items through native lifecycle boundaries"
    )]
    WorkItem {
        #[command(subcommand)]
        command: WorkItemCommand,
    },
    #[command(about = "Inspect Runtime capabilities and supported interface descriptions")]
    Capability {
        #[command(subcommand)]
        command: CapabilityCommand,
    },
    #[command(about = "Diagnose observed repository or Work Item governance cost and performance")]
    Diagnose {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item to bind to this operation")]
        #[arg(long)]
        work_item: Option<String>,
    },
    #[command(about = "Query repository knowledge with explicit source and state filters")]
    Knowledge {
        #[command(subcommand)]
        command: KnowledgeCommand,
    },
    #[command(about = "Review and confirm explicit repository quality-command profiles")]
    Profile {
        #[command(subcommand)]
        command: ProfileCommand,
    },
    #[command(about = "Serve the repository-bound Model Context Protocol interface over stdio")]
    Mcp {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
    },
    #[command(about = "Diagnose repository integration and environment compatibility")]
    Doctor {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(
            help = "Emit the stable machine-readable JSON projection. This is also the default output for this read-only diagnostic"
        )]
        #[arg(long)]
        json: bool,
    },
    #[command(about = "Inspect, install, repair or detach repository agent adapters")]
    Agent {
        #[command(subcommand)]
        command: AgentCommand,
    },
}

#[derive(Debug, Subcommand)]
enum PortableEvidenceCommand {
    #[command(
        about = "Inspect a local portable bundle without execution or writes; source claims remain unverified"
    )]
    Plan {
        #[arg(help = "Repository checkout whose protocol compatibility is checked")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(
            help = "Local portable evidence JSON file; contents never authenticate their author"
        )]
        #[arg(long)]
        input: PathBuf,
        #[arg(help = "Optional consumer Work Item; not required merely to inspect evidence")]
        #[arg(long)]
        work_item: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum EvidenceCommand {
    #[command(
        about = "Inspect portable evidence as untrusted reference data without execution or writes"
    )]
    Bundle {
        #[command(subcommand)]
        command: PortableEvidenceCommand,
    },
    #[command(about = "Import delegated evidence metadata and raw bytes under repository policy")]
    Import {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item to bind to this operation")]
        #[arg(long)]
        work_item: String,
        #[arg(help = "Path to the delegated-evidence metadata JSON")]
        #[arg(long)]
        metadata: PathBuf,
        #[arg(help = "Path to the raw delegated-evidence payload file")]
        #[arg(long)]
        raw: PathBuf,
    },
    #[command(
        about = "Record a bounded observation of delegated evidence without promoting its authority"
    )]
    Observe {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item to bind to this operation")]
        #[arg(long)]
        work_item: String,
        #[arg(help = "Path to the delegated-evidence metadata JSON")]
        #[arg(long)]
        metadata: PathBuf,
        #[arg(help = "Path to the raw delegated-evidence payload file")]
        #[arg(long)]
        raw: PathBuf,
    },
    #[command(about = "List retained delegated evidence for a Work Item")]
    List {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item to bind to this operation")]
        #[arg(long)]
        work_item: String,
    },
    #[command(about = "List recorded delegated-evidence observations for a Work Item")]
    ListObservations {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item to bind to this operation")]
        #[arg(long)]
        work_item: String,
    },
    #[command(
        about = "Record classification, storage and retention policy for a Work Item evidence source"
    )]
    Policy {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item to bind to this operation")]
        #[arg(long)]
        work_item: String,
        #[arg(help = "Data classification to bind to the evidence retention policy")]
        #[arg(long)]
        classification: String,
        #[arg(help = "Evidence storage policy for retained metadata and raw bytes")]
        #[arg(long)]
        persistence: String,
        #[arg(help = "Maximum evidence retention duration in days")]
        #[arg(long)]
        retention_days: Option<u64>,
        #[arg(help = "Explicit evidence expiry timestamp in RFC 3339 format")]
        #[arg(long)]
        expires_at: Option<String>,
        #[arg(help = "Disposal action declared by the evidence retention policy")]
        #[arg(long)]
        disposal_action: String,
    },
    #[command(about = "Show evidence expiry and disposal actions without deleting evidence")]
    PurgePlan {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Explicit Unix timestamp for a deterministic purge plan")]
        #[arg(long)]
        now_epoch_seconds: Option<u64>,
    },
}

#[derive(Debug, Subcommand)]
enum AuditCommand {
    #[command(about = "Measure and optionally enforce the cognitive-benefit acceptance check")]
    CognitiveBenefit {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "AI Cockpit executable used by the cognitive-benefit probe")]
        #[arg(long)]
        binary: Option<PathBuf>,
        #[arg(help = "Fail when the cognitive-benefit acceptance check is not satisfied")]
        #[arg(long)]
        check: bool,
    },
    #[command(about = "Export audit events using explicit filters and pagination")]
    Export {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Destination output file; stdout is used when this option is omitted")]
        #[arg(long)]
        output: Option<PathBuf>,
        #[command(flatten)]
        filters: AuditQueryArgs,
    },
    #[command(about = "Query repository audit events without modifying their records")]
    Query {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[command(flatten)]
        filters: AuditQueryArgs,
    },
}

#[derive(Debug, Default, Args)]
struct AuditQueryArgs {
    #[arg(help = "Filter by Work Item identifier")]
    #[arg(long)]
    work_item_id: Option<String>,
    #[arg(help = "Inclusive lower timestamp bound for the audit query")]
    #[arg(long)]
    from: Option<String>,
    #[arg(help = "Inclusive upper timestamp bound for the audit query")]
    #[arg(long)]
    to: Option<String>,
    #[arg(help = "Filter by reported model label; the label remains a caller claim")]
    #[arg(long)]
    reported_model: Option<String>,
    #[arg(help = "Filter audit observations by their recorded actor")]
    #[arg(long)]
    actor: Option<String>,
    #[arg(help = "Filter by audit event type")]
    #[arg(long)]
    event_type: Option<String>,
    #[arg(help = "Maximum number of events to return in this page")]
    #[arg(long)]
    limit: Option<u16>,
    #[arg(help = "Pagination cursor returned by the previous query")]
    #[arg(long)]
    cursor: Option<String>,
    #[arg(help = "IANA time zone for human-readable timestamps")]
    #[arg(long)]
    display_timezone: Option<String>,
}

impl From<AuditQueryArgs> for cockpit_protocol::AuditQueryFilters {
    fn from(args: AuditQueryArgs) -> Self {
        Self {
            work_item_id: args.work_item_id,
            from: args.from,
            to: args.to,
            reported_model: args.reported_model,
            actor: args.actor,
            event_type: args.event_type,
            limit: args.limit,
            cursor: args.cursor,
            display_timezone: args.display_timezone,
        }
    }
}

#[derive(Debug, Subcommand)]
#[command(
    after_help = "Before repository operations, run `ai-cockpit agent first-start --repo <path>` and follow the canonical gate."
)]
enum AgentCommand {
    #[command(about = "Print the mandatory first-start procedure before any repository operation")]
    FirstStart {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
    },
    #[command(about = cockpit_agent::gitlab_observation::OBSERVE_ABOUT)]
    GitlabObserve {
        #[arg(long, help = "Repository checkout to inspect or operate on")]
        repo: PathBuf,
        #[arg(long, help = cockpit_agent::gitlab_observation::OBSERVE_IID_HELP)]
        merge_request_iid: std::num::NonZeroU64,
    },
    #[command(about = "List repository agent adapters and their recorded state")]
    List {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
    },
    #[command(about = "Install the selected agent adapter in this repository")]
    Install {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Agent adapter provider to install, inspect or remove")]
        #[arg(long, default_value = "auto")]
        provider: AgentProviderArg,
    },
    #[command(about = "Diagnose the repository agent adapter integration")]
    Doctor {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Emit machine-readable JSON")]
        #[arg(long)]
        json: bool,
    },
    #[command(about = "Repair the selected repository agent adapter integration")]
    Repair {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Agent adapter provider to install, inspect or remove")]
        #[arg(long)]
        provider: Option<AgentProviderArg>,
    },
    #[command(about = "Remove the selected repository agent adapter integration")]
    Detach {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Agent adapter provider to install, inspect or remove")]
        #[arg(long)]
        provider: AgentProviderArg,
    },
}

#[derive(Clone, Debug, clap::ValueEnum)]
enum AgentProviderArg {
    Auto,
    GenericAgentsMd,
    Codex,
    Claude,
    Gemini,
    Cursor,
}

impl AgentProviderArg {
    fn provider(&self) -> Option<AgentProvider> {
        match self {
            Self::Auto => None,
            Self::GenericAgentsMd => Some(AgentProvider::GenericAgentsMd),
            Self::Codex => Some(AgentProvider::Codex),
            Self::Claude => Some(AgentProvider::Claude),
            Self::Gemini => Some(AgentProvider::Gemini),
            Self::Cursor => Some(AgentProvider::Cursor),
        }
    }
}

#[derive(Debug, Subcommand)]
enum KnowledgeCommand {
    #[command(about = "Query knowledge by topic, component, state or Work Item")]
    Query {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Knowledge topic to query")]
        #[arg(long)]
        topic: Option<String>,
        #[arg(help = "Repository component to include in the knowledge query")]
        #[arg(long)]
        component: Option<String>,
        #[arg(help = "Knowledge evidence state to include in the query")]
        #[arg(long)]
        state: Option<String>,
        #[arg(help = "Filter by Work Item identifier")]
        #[arg(long)]
        work_item_id: Option<String>,
        #[arg(help = "Return the version 2 knowledge projection")]
        #[arg(long)]
        v2: bool,
    },
}

#[derive(Debug, Subcommand)]
enum WorkItemCommand {
    #[command(
        about = "Inspect an eligible historical activation gap or explicitly record a newly supplied present-baseline decision; never approves Contract C"
    )]
    ActivationRecovery {
        #[command(subcommand)]
        command: WorkItemActivationRecoveryCommand,
    },
    #[command(
        about = "Create a not-ready Work Item scaffold without claiming authorization or completion"
    )]
    New {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Work Item mode to scaffold; this does not authorize execution")]
        #[arg(long)]
        mode: String,
    },
    #[command(
        about = "Append a revalidation after a direct Contract change; it is not needed after a successful amend"
    )]
    RevalidateAmendment {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Reason supporting the explicit decision or recovery")]
        #[arg(long)]
        reason: String,
    },
    #[command(
        about = "Amend human-owned Contract fields and automatically record amendment revalidation; query status for the next admitted action"
    )]
    Amend {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(
            help = "Legacy JSON object with additive scopeAppend, outOfScopeAppend, sourcesAppend, verificationAppend, acceptanceAppend, requiredEvidenceClassesAppend, scenarioCoverageAppend, and/or scenarioCoveragePlanAppend arrays"
        )]
        #[arg(long, requires = "reason", conflicts_with = "request")]
        input: Option<PathBuf>,
        #[arg(help = "Rationale for the legacy additive input adapter")]
        #[arg(long, requires = "input", conflicts_with = "request")]
        reason: Option<String>,
        #[arg(
            help = "Strict ContractAmendmentRequest JSON; supports recorded set/clear/remove/replace/reorder operations"
        )]
        #[arg(long, conflicts_with_all = ["input", "reason"])]
        request: Option<PathBuf>,
    },
    #[command(about = "Read the append-only history of accepted Contract amendments")]
    Amendments {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(
        about = "Append a successor revalidation for an archived Contract that was legitimately amended after its historical verification.  The predecessor archive/evidence bytes remain immutable"
    )]
    RevalidateArchived {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Successor Work Item id that will verify the current Contract")]
        #[arg(long)]
        successor: String,
        #[arg(help = "Reason supporting the explicit decision or recovery")]
        #[arg(long)]
        reason: String,
        #[arg(help = "Actor identity explicitly supplied for the decision or observation")]
        #[arg(long)]
        actor: String,
        #[arg(help = "Concrete source of the actual decision authority")]
        #[arg(long)]
        authority_source: String,
        #[arg(help = "Explicit condition required before paused work may resume")]
        #[arg(long)]
        resume_condition: String,
        #[arg(help = "Evidence reference; repeat --evidence-ref for multiple references")]
        #[arg(long, action = ArgAction::Append)]
        evidence_ref: Vec<String>,
        #[arg(help = "Exact policy identifier; repeat --policy-ref for multiple identifiers")]
        #[arg(long, action = ArgAction::Append)]
        policy_ref: Vec<String>,
    },
    #[command(about = "Derive the implementation approach from current Work Item declarations")]
    Approach {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(about = "Show the recorded outcome, evidence and remaining actions for a Work Item")]
    Outcome {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[command(flatten)]
        query: cockpit_protocol::WorkItemOutcomeQueryArgs,
    },
    #[command(about = "Record an explicit repository-bound usage claim through Runtime admission")]
    Usage {
        #[command(subcommand)]
        command: WorkItemUsageCommand,
    },
    #[command(about = "Inspect the exact committed material considered by the review boundary")]
    MaterialReview {
        #[command(subcommand)]
        command: WorkItemMaterialReviewCommand,
    },
    #[command(
        about = "Prepare a deterministic read-only authorization manifest for explicit same-repository Work Items"
    )]
    AuthorizationManifest {
        #[command(subcommand)]
        command: WorkItemAuthorizationManifestCommand,
    },
    #[command(
        about = "Move failed-attempt artifacts left by an older/interrupted archive into the immutable archive and bind them with a reconciliation receipt"
    )]
    ReconcileArtifacts {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(
        about = "Retire an active Work Item as already integrated or explicitly replaced. The input is a strict ActiveWorkItemRetirementRequest JSON document"
    )]
    Retire {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Path to the typed JSON input required by this operation")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(
        about = "Show which superseded pull or merge request may be closed without deleting history"
    )]
    SupersededReviewPlan {
        #[arg(long, help = "Repository checkout to inspect")]
        repo: PathBuf,
        #[arg(long, help = "Archived predecessor Work Item identifier")]
        id: String,
        #[arg(
            long,
            conflicts_with = "close",
            help = "Read provider state without changing the review"
        )]
        observe: bool,
        #[arg(
            long,
            help = "Close only the superseded review covered by an owner-bound task grant"
        )]
        close: bool,
    },
    #[command(
        about = "Inspect an expressly withdrawn archived review and its hosted close options"
    )]
    WithdrawnReview {
        #[arg(long, help = "Repository checkout containing the verified archive")]
        repo: PathBuf,
        #[arg(long, help = "Archived Work Item identifier")]
        id: String,
        #[arg(long, requires_all = ["confirm_url", "expected_head", "reason"], help = "Check an explicitly withdrawn review; no request is sent if the host cannot enforce the exact head")]
        apply: bool,
        #[arg(
            long,
            requires = "apply",
            help = "Exact review URL shown by the read-only plan"
        )]
        confirm_url: Option<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Exact provider review head shown by the read-only plan"
        )]
        expected_head: Option<String>,
        #[arg(
            long,
            requires = "apply",
            help = "Reason for withdrawing this review without a replacement"
        )]
        reason: Option<String>,
    },
    #[command(about = "Bind branch/worktree/provider/PR context before archive")]
    FinalizePlan {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "JSON ResourceFinalizationContext file")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(about = "Record a strict provider-side finalization receipt after archive")]
    Finalize {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "JSON ResourceFinalizationReceipt file")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(about = "Revalidate the stored finalization receipt and local cleanup state")]
    FinalizeVerify {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(
        about = "Append an exact local branch/worktree cleanup observation for a closed ordinary Work Item. Provider-bound Work Items keep using finalize"
    )]
    OrdinaryCleanup {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(
        about = "Request bounded cleanup from a live owner of this Work Item's exact Child. Historical PIDs alone never authorize a signal"
    )]
    ProcessCleanup {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(
        about = "Classify an immutable legacy receipt, or record a first direct-merge finalization when no predecessor exists, without rewriting history"
    )]
    FinalizeRecovery {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "JSON historical recovery receipt or complete direct-merge receipt")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(
        about = "Inspect immutable legacy finalization facts and print a recovery skeleton without writing repository state"
    )]
    FinalizeRecoveryPlan {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Optional real merge commit for a historical direct merge without a PR")]
        #[arg(long)]
        merge_commit: Option<String>,
    },
    #[command(about = "Prepare an explicit present-day legacy source registration without writes")]
    LegacyCloseoutSourcePlan {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Source checkout containing the exact retained closeout evidence")]
        #[arg(long)]
        source_repo: Option<PathBuf>,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Path to the typed JSON input required by this operation")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(about = "Publish only the exact independently retained legacy source plan")]
    LegacyCloseoutSourceRecord {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Path to the typed JSON input required by this operation")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(
        about = "Inspect a verified closeout in another checkout without writing either checkout"
    )]
    CloseoutRecoveryPlan {
        #[arg(help = "Destination checkout whose missing local closeout is being inspected")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Independent source checkout containing the verified closed Work Item")]
        #[arg(long)]
        source_repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(
        about = "Import exact verified closeout evidence from another checkout of the same repository"
    )]
    CloseoutRecover {
        #[arg(help = "Destination checkout whose closeout evidence is incomplete")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Independent source checkout containing the verified closed Work Item")]
        #[arg(long)]
        source_repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(
        about = "Read Work Item lifecycle, authority, evidence and action admission",
        group(clap::ArgGroup::new("status_selection").args(["id", "all"]).required(true))
    )]
    Status {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: Option<String>,
        #[arg(help = "Aggregate every active and archived Work Item in stable ID order")]
        #[arg(long)]
        all: bool,
        #[arg(help = "Emit the stable machine-readable status snapshot")]
        #[arg(long)]
        json: bool,
        #[arg(
            help = "Read-only exact action/file/target question; never a reusable permission token"
        )]
        #[arg(long, conflicts_with = "all")]
        authorization_request: Option<PathBuf>,
    },
    #[command(about = "Inspect a Work Item and its declared governance context")]
    Inspect {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(about = "Declare dependencies, conflicts and parallel-work intent for a Work Item")]
    Declare {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Comma-separated Work Item dependencies")]
        #[arg(long, value_delimiter = ',')]
        depends_on: Vec<String>,
        #[arg(help = "Comma-separated Work Items that conflict with this work")]
        #[arg(long, value_delimiter = ',')]
        conflicts_with: Vec<String>,
        #[arg(
            help = "Declare parallel-work intent; native admission and a slot lease are still required"
        )]
        #[arg(long, default_value_t = false)]
        parallelizable: bool,
    },
    #[command(about = "Validate the Work Item declaration and current governance prerequisites")]
    Validate {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Emit the stable machine-readable validation report")]
        #[arg(long)]
        json: bool,
    },
    #[command(
        about = "Record typed controls or an actual identity-bound decision through native checks"
    )]
    Controls {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(
            help = "JSON object containing scenarioCoverage, acceptanceEvidence, evidenceClasses, intentAlignment, finalDimensions, or identity-bound decisionEvidence. evidenceClasses binds supplied custom classes to regular repository files, passed results and current digests. An explicit evidenceClassStages policy allows unavailable finish-only members to be omitted before finish; pending placeholders still fail"
        )]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(
        about = "Apply an explicit recovery decision while retaining prior evidence",
        after_help = "Use work-item outcome --repo <REPO> --id <ID> --json to recheck the same Work Item and its next action."
    )]
    Recover {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "JSON RecoveryDecisionReceipt with retry/successor predecessor bindings")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(
        about = "Reopen an archived Work Item that has no GitHub Release and is not on the default branch, so it can be corrected in place. History is preserved under archive-history and the retry boundary applies",
        group(clap::ArgGroup::new("reopen_decision").args(["input", "delegated"]).required(true))
    )]
    Reopen {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "JSON human reopen decision binding the archive manifest digest")]
        #[arg(long)]
        input: Option<PathBuf>,
        #[arg(
            help = "Decide under the standing human delegation: the Runtime derives the hosted CI failure, archive digest, tag and Runtime identity itself, so no decision file is written by hand"
        )]
        #[arg(long)]
        delegated: bool,
    },
    #[command(
        about = "Record the plan review for an ordinary additive scope amendment under the standing delegation. Anything beyond concrete paths inside the granted patterns stays human"
    )]
    ScopeReview {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(
        about = "Record the one-time human delegation that lets the Runtime reopen this Work Item after verified hosted CI failures. It never covers scope, tags or a Release"
    )]
    ReopenDelegate {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "JSON human delegation with a bounded count and expiry")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(
        about = "Record an append-only recovery for an already selected multi-hop successor lineage without creating another successor Work Item"
    )]
    RecoverSelectedSuccessorLineage {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "JSON SelectedSuccessorLineageRecoveryReceipt")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(about = "Record the declared concurrency boundary for a Work Item")]
    Boundary {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "JSON file containing a Contract concurrencyBoundary object")]
        #[arg(long)]
        file: PathBuf,
    },
    #[command(about = "Acquire, release or inspect bounded parallel-work slot leases")]
    Slot {
        #[command(subcommand)]
        command: WorkItemSlotCommand,
    },
    #[command(about = "Inspect or mutate the candidate-only cross-Work-Item coordination store")]
    Coordination {
        #[command(subcommand)]
        command: WorkItemCoordinationCommand,
    },
    #[command(
        about = "Execute an exact composition in an isolated temporary worktree after refreshing cross-Work-Item admission"
    )]
    Composition {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Exact Work Item coordination generation")]
        #[arg(long)]
        generation: u64,
        #[arg(
            help = "JSON CompositionInput. Repository and state paths are resolved by this command and are not trusted from the input document"
        )]
        #[arg(long)]
        input: PathBuf,
        #[arg(
            long,
            help = "Explicitly retry this exact stopped composition attempt when its effects are safe to repeat"
        )]
        retry_attempt: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum WorkItemUsageCommand {
    #[command(about = "Import exact counters from one explicitly supplied completed response")]
    Import {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(long, help = cockpit_protocol::WORK_ITEM_USAGE_IMPORT_INPUT_DESCRIPTION)]
        input: PathBuf,
    },
    #[command(about = "Append one strict UsageRecordRequest JSON claim")]
    Record {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(long, help = cockpit_protocol::WORK_ITEM_USAGE_RECORD_INPUT_DESCRIPTION)]
        input: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum WorkItemMaterialReviewCommand {
    #[command(
        about = "Build the canonical read-only material-review request for an active Work Item"
    )]
    Plan {
        #[arg(long, help = "Repository path for source identity.")]
        repo: PathBuf,
        #[arg(long, help = "Active Work Item identifier.")]
        id: String,
    },
    #[command(
        about = "Record a self-declared typed decision only when Contract opt-in and current Runtime admission allow it; this is not human, provider, or release approval"
    )]
    Record {
        #[arg(long, help = "Repository path for current Runtime admission.")]
        repo: PathBuf,
        #[arg(long, help = "Active Work Item identifier.")]
        id: String,
        #[arg(long, help = "Strict MaterialInspectionReviewDecisionInput JSON file.")]
        input: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum WorkItemAuthorizationManifestCommand {
    #[command(
        about = "Build the exact member manifest without recording a decision or issuing grants"
    )]
    Plan {
        #[arg(long, help = "Repository path for current native member bindings.")]
        repo: PathBuf,
        #[arg(long, help = "Strict TaskAuthorizationBatchRequest JSON file.")]
        input: PathBuf,
    },
    #[command(about = "Persist one exact owner decision and its independently bound child grants")]
    Review {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(long, help = "Strict TaskAuthorizationBatchManifest JSON file.")]
        manifest: PathBuf,
        #[arg(long, help = "Strict TaskAuthorizationBatchReview JSON file.")]
        review: PathBuf,
    },
    #[command(about = "Reserve one start against the selected member's finite quota")]
    Start {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(long, help = "Strict TaskAuthorizationBatchStartRequest JSON file.")]
        input: PathBuf,
    },
    #[command(about = "Reserve the initial attempt or a bounded retry of one exact declared check")]
    Check {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(long, help = "Strict TaskAuthorizationBatchCheckRequest JSON file.")]
        input: PathBuf,
    },
    #[command(about = "Append the result for one previously reserved check attempt")]
    Outcome {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(long, help = "Strict TaskAuthorizationBatchOutcomeRequest JSON file.")]
        input: PathBuf,
    },
    #[command(about = "Resolve one uncertain result after attaching inspection evidence")]
    Inspect {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(
            long,
            help = "Strict TaskAuthorizationBatchInspectionRequest JSON file."
        )]
        input: PathBuf,
    },
    #[command(about = "Terminate only the selected member's child grant")]
    Terminate {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(
            long,
            help = "Strict TaskAuthorizationBatchTerminationRequest JSON file."
        )]
        input: PathBuf,
    },
    #[command(about = "Read one member's current append-only execution ledger")]
    Ledger {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Exact digest of the reviewed authorization batch manifest")]
        #[arg(long)]
        manifest_digest: String,
        #[arg(help = "Work Item member whose append-only authorization ledger is read")]
        #[arg(long)]
        work_item_id: String,
    },
}

#[derive(Debug, Subcommand)]
enum WorkItemActivationRecoveryCommand {
    #[command(
        about = "Read-only exact request, including finite differences and retained unknowns"
    )]
    Plan {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(about = "Record an actual newly supplied response for this exact request only")]
    Record {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(
            long,
            help = "Strict ActivationRecoveryDecision JSON with exact response-source digest."
        )]
        input: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum WorkItemSlotCommand {
    #[command(about = "Acquire an admitted slot lease for this Work Item")]
    Acquire {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(about = "Release the exact slot lease using its recorded identity")]
    Release {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Exact identity of the slot lease to release")]
        #[arg(long)]
        lease_id: String,
    },
    #[command(about = "List current parallel-work slot leases")]
    List {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum WorkItemCoordinationCommand {
    #[command(about = "Inspect current coordination registrations, requests and events")]
    Inspect {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
    },
    #[command(about = "Register a Work Item and generation for coordinated work")]
    Register {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Path to the WorktreeRegistration JSON input")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(about = "Record an impact report for dependency and conflict checks")]
    ReportImpact {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Path to the CoordinationEvent JSON impact report")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(about = "Record a local coordination outcome reference for the specified generation")]
    PublishOutcome {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Exact Work Item coordination generation")]
        #[arg(long)]
        generation: u64,
        #[arg(help = "Identity of the local coordination outcome to publish")]
        #[arg(long)]
        outcome_id: String,
    },
    #[command(about = "Record a bounded coordination pause request")]
    RequestPause {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Path to the CoordinationRequest JSON input")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(
        about = "Preserve an unknown result and pause its Work Item after verifying the original composition stopped",
        after_help = "Use work-item outcome --repo <REPO> --id <ID> --json to recheck the same Work Item and its next action."
    )]
    PauseUnknownComposition {
        #[arg(long, help = "Repository checkout used for the Outcome read")]
        repo: PathBuf,
        #[arg(long, help = "Exact Work Item identifier used for the Outcome read")]
        id: String,
        #[arg(long, help = "Exact composition attempt ID reported by Outcome")]
        attempt: String,
    },
    #[command(
        about = "Leave a bound composition under review without claiming it has stopped",
        after_help = "Use work-item outcome --repo <REPO> --id <ID> --json to recheck the same Work Item and its next action."
    )]
    TrackUnknownComposition {
        #[arg(long, help = "Repository checkout used for the Outcome read")]
        repo: PathBuf,
        #[arg(long, help = "Exact Work Item identifier used for the Outcome read")]
        id: String,
        #[arg(long, help = "Exact composition attempt ID reported by Outcome")]
        attempt: String,
    },
    #[command(about = "Record the explicit acknowledgement state of a coordination request")]
    Acknowledge {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Identity of the coordination request to acknowledge")]
        #[arg(long)]
        request_id: String,
        #[arg(help = "Acknowledgement state to record for this coordination request")]
        #[arg(long)]
        state: String,
    },
    #[command(about = "Resume coordination for the specified Work Item generation")]
    Resume {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Exact Work Item coordination generation")]
        #[arg(long)]
        generation: u64,
    },
    #[command(about = "Recover coordination using an exact event and consumer generation")]
    Recover {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Exact coordination event identity to recover from")]
        #[arg(long)]
        event_id: String,
        #[arg(help = "Work Item that consumes the recovered coordination event")]
        #[arg(long)]
        consumer_work_item_id: String,
        #[arg(help = "Exact generation of the consuming Work Item")]
        #[arg(long)]
        consumer_generation: u64,
    },
    #[command(about = "Check for unrecorded Runtime-observed environment drift without writing")]
    CheckEnvironmentDrift {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Path to the EnvironmentDriftRequest JSON to inspect without writing")]
        #[arg(long)]
        input: PathBuf,
    },
    #[command(about = "Persist Runtime-observed environment drift before a dependent action")]
    RecordEnvironmentDrift {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Path to the EnvironmentDriftRequest JSON to record")]
        #[arg(long)]
        input: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum CapabilityCommand {
    #[command(about = "Show supported Runtime capabilities or one interface description")]
    Show {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(
            help = "Optionally return a deterministic description for one discoverable interface without observing repository state"
        )]
        #[arg(long)]
        surface: Option<String>,
        #[arg(help = "Description encoding; the existing no-surface registry remains JSON")]
        #[arg(
            long,
            value_parser = clap::builder::PossibleValuesParser::new(
                cockpit_protocol::CAPABILITY_SHOW_FORMAT_VALUES.iter().copied()
            ),
            default_value = cockpit_protocol::CAPABILITY_SHOW_DEFAULT_FORMAT
        )]
        format: String,
        #[arg(help = "Language for Markdown labels; structured JSON is language-neutral")]
        #[arg(
            long,
            value_parser = clap::builder::PossibleValuesParser::new(
                cockpit_protocol::CAPABILITY_SHOW_LANGUAGE_VALUES.iter().copied()
            ),
            default_value = cockpit_protocol::CAPABILITY_SHOW_DEFAULT_LANGUAGE
        )]
        language: String,
    },
}

#[derive(Debug, Subcommand)]
enum ProfileCommand {
    #[command(
        about = "Confirm an explicit program and arguments for the repository quality profile"
    )]
    Confirm {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Executable to record in the explicit repository quality profile")]
        #[arg(long)]
        program: String,
        #[arg(help = "Comma-separated program arguments, preserving their declared order")]
        #[arg(long, value_delimiter = ',')]
        args: Vec<String>,
    },
    #[command(about = "Generate a repository quality-profile proposal without confirming it")]
    Propose {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
enum MigrateCommand {
    #[command(about = "Show the repository protocol migration plan without applying it")]
    Plan {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
    },
    #[command(about = "Apply the reviewed repository migration only with explicit approval")]
    Apply {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(
            help = "Apply only after the repository migration plan has been explicitly approved"
        )]
        #[arg(long)]
        approved: bool,
    },
}

fn outcome_repository_view(value: &str) -> cockpit_repository::OutcomeRenderView {
    if value == cockpit_protocol::WORK_ITEM_OUTCOME_VIEW_FULL {
        cockpit_repository::OutcomeRenderView::Full
    } else {
        cockpit_repository::OutcomeRenderView::Summary
    }
}

struct GatePlanOptions<'a> {
    repo: &'a Path,
    manifest: &'a Path,
    base: &'a Option<String>,
    head: &'a Option<String>,
    stage: &'a Option<String>,
    risk: &'a Option<String>,
    contract: Option<&'a PathBuf>,
    profile: Option<&'a str>,
    receipt: &'a Path,
    validate_receipt: bool,
    hosted_verification_repository: Option<&'a Path>,
    hosted_verification_orchestration: Option<&'a Path>,
    run_hosted_workspace_packages: bool,
}

fn run_gate_plan(options: GatePlanOptions<'_>) -> Result<()> {
    let GatePlanOptions {
        repo,
        manifest,
        base,
        head,
        stage,
        risk,
        contract,
        profile,
        receipt,
        validate_receipt,
        hosted_verification_repository,
        hosted_verification_orchestration,
        run_hosted_workspace_packages,
    } = options;
    if run_hosted_workspace_packages
        && (!validate_receipt
            || hosted_verification_repository.is_none()
            || hosted_verification_orchestration.is_none())
    {
        anyhow::bail!(
            "hosted package execution requires route validation and both hosted bindings"
        );
    }
    let root = fs::canonicalize(repo).context("canonicalize repository")?;
    let manifest_path = resolve_repo_path(&root, manifest)?;
    let manifest_bytes = fs::read(&manifest_path).context("read gate manifest")?;
    let manifest_value = load_manifest(&manifest_bytes).map_err(|error| anyhow::anyhow!(error))?;
    let manifest_digest = format!("sha256:{}", hex::encode(sha256_bytes(&manifest_bytes)));
    let receipt_path = resolve_repo_path(&root, receipt)?;
    let existing = if validate_receipt {
        let bytes = fs::read(&receipt_path).context("read gate-plan receipt")?;
        Some(
            serde_json::from_slice::<GatePlan>(&bytes)
                .map_err(|error| anyhow::anyhow!("invalid gate-plan receipt: {error}"))?,
        )
    } else {
        None
    };
    let base = base
        .as_deref()
        .or_else(|| existing.as_ref().map(|plan| plan.base_revision.as_str()))
        .ok_or_else(|| {
            anyhow::anyhow!("gate-plan requires --base unless --validate-receipt is used")
        })?;
    let head = head
        .as_deref()
        .or_else(|| existing.as_ref().map(|plan| plan.head_revision.as_str()))
        .unwrap_or("HEAD");
    let stage = stage
        .as_ref()
        .cloned()
        .or_else(|| existing.as_ref().map(|plan| plan.stage.clone()))
        .ok_or_else(|| {
            anyhow::anyhow!("gate-plan requires --stage unless --validate-receipt is used")
        })?;
    let requested_risk = risk
        .clone()
        .or_else(|| existing.as_ref().map(|plan| plan.requested_risk.clone()))
        .unwrap_or_else(|| "normal".into());
    let requested_profile = profile.map(str::to_owned).or_else(|| {
        existing
            .as_ref()
            .and_then(|plan| plan.requested_profile.clone())
    });
    let contract_path = contract.cloned().or_else(|| {
        existing
            .as_ref()
            .and_then(|plan| plan.contract_path.clone())
            .map(PathBuf::from)
    });
    let contract = contract_path
        .as_ref()
        .map(|path| load_contract_fact(&root, path))
        .transpose()?;
    let base_revision = resolve_git_revision(&root, base)?;
    let head_revision = resolve_git_revision(&root, head)?;
    let observed_paths = git_changed_paths(&root, &base_revision, &head_revision)?;
    let mut changed_paths = observed_paths.clone();
    let mut hosted_path = None;
    match (
        hosted_verification_repository,
        hosted_verification_orchestration,
    ) {
        (None, None) => {}
        (Some(execution_root), Some(orchestration)) if validate_receipt => {
            let route = existing.as_ref().expect("validation reads the route");
            if changed_paths != route.changed_paths {
                let contract = contract.as_ref().ok_or_else(|| {
                    anyhow::anyhow!("hosted verification requires an active Contract")
                })?;
                if let Some(path) = validated_hosted_receipt_path(
                    &root,
                    execution_root,
                    orchestration,
                    contract,
                    route,
                    (&base_revision, &head_revision),
                    false,
                )? {
                    changed_paths.retain(|item| item != &path.path);
                    hosted_path = Some(path.path);
                }
            }
        }
        _ => anyhow::bail!(
            "hosted verification inputs require route validation and both exact bindings"
        ),
    }
    let input = GatePlanInput {
        base_revision,
        head_revision,
        stage,
        risk: requested_risk,
        requested_profile,
        changed_paths,
        manifest_digest,
        contract_path: contract.as_ref().map(|fact| fact.relative_path.clone()),
        contract_digest: contract.as_ref().map(|fact| fact.digest.clone()),
        contract_risk: contract.as_ref().map(|fact| fact.risk.clone()),
    };
    let plan = plan_gate_route(&manifest_value, &input)
        .map_err(|error| anyhow::anyhow!(format_gate_plan_error(error)))?;
    if let Some(existing) = existing.as_ref() {
        validate_gate_plan(&manifest_value, &input, existing)
            .map_err(|error| anyhow::anyhow!(format_gate_plan_error(error)))?;
        if git_changed_paths(&root, &input.base_revision, &input.head_revision)? != observed_paths {
            anyhow::bail!("repository paths changed during route validation");
        }
        if let Some(expected_path) = hosted_path {
            let contract = contract
                .as_ref()
                .expect("hosted validation requires Contract");
            let actual = validated_hosted_receipt_path(
                &root,
                hosted_verification_repository.expect("hosted verification repository"),
                hosted_verification_orchestration.expect("hosted verification orchestration"),
                contract,
                existing,
                (&input.base_revision, &input.head_revision),
                run_hosted_workspace_packages,
            )?;
            if actual.as_ref().map(|evidence| evidence.path.as_str())
                != Some(expected_path.as_str())
            {
                anyhow::bail!("hosted receipt changed during route validation");
            }
            if run_hosted_workspace_packages {
                if !matches!(existing.stage.as_str(), "merge" | "pull_request")
                    || !existing
                        .required_gate_ids
                        .iter()
                        .any(|id| id == "workspace_package_tests")
                    || std::env::var("AI_COCKPIT_GATE_ID").as_deref()
                        != Ok("workspace_package_tests")
                    || std::env::var("AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST").as_deref()
                        != Ok(&existing.receipt_digest)
                    || std::env::var("AI_COCKPIT_GATE_MANIFEST_DIGEST").as_deref()
                        != Ok(&existing.manifest_digest)
                    || !manifest_value.gates.iter().any(|gate| {
                        gate.id == "workspace_package_tests"
                            && gate
                                .command
                                .iter()
                                .map(String::as_str)
                                .eq(workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND)
                    })
                {
                    anyhow::bail!("hosted package execution does not bind the selected gate");
                }
                let coverage = actual
                    .and_then(|evidence| evidence.coverage)
                    .context("hosted workspace package coverage did not authenticate a receipt")?;
                return workspace_package_runner::run_authenticated(&root, coverage);
            }
        }
        if run_hosted_workspace_packages {
            anyhow::bail!("hosted package execution did not authenticate a same-job receipt");
        }
        if std::env::var("AI_COCKPIT_RETURN_VALIDATED_GATE_PLAN").as_deref() == Ok("1") {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({"validatedGatePlan": existing}))?
            );
        } else {
            println!("{}", serde_json::to_string_pretty(existing)?);
        }
    } else {
        if let Some(parent) = receipt_path.parent() {
            fs::create_dir_all(parent).context("create gate-plan receipt parent")?;
        }
        fs::write(
            &receipt_path,
            format!("{}\n", serde_json::to_string_pretty(&plan)?),
        )
        .context("write gate-plan receipt")?;
        println!("{}", serde_json::to_string_pretty(&plan)?);
    }
    Ok(())
}

fn git_impact_changes(
    root: &Path,
    base: &str,
    head: &str,
    paths: &[String],
) -> Result<Vec<ChangedPath>> {
    let dirty = run_git_bytes(
        root,
        &[
            "status".into(),
            "--porcelain=v1".into(),
            "-z".into(),
            "--untracked-files=all".into(),
        ],
    )?;
    if !dirty.is_empty() {
        return Ok(paths
            .iter()
            .map(|path| ChangedPath {
                path: path.clone(),
                kind: ChangeKind::Unknown,
            })
            .collect());
    }
    let bytes = run_git_bytes(
        root,
        &[
            "diff".into(),
            "--name-status".into(),
            "-z".into(),
            format!("{base}...{head}"),
            "--".into(),
        ],
    )?;
    let fields = bytes
        .split(|byte| *byte == 0)
        .filter(|field| !field.is_empty())
        .collect::<Vec<_>>();
    let mut kinds = std::collections::BTreeMap::new();
    let mut index = 0;
    while index < fields.len() {
        let status = std::str::from_utf8(fields[index]).context("Git status is not UTF-8")?;
        index += 1;
        let kind = match status.as_bytes().first().copied() {
            Some(b'A') => ChangeKind::Added,
            Some(b'M') => ChangeKind::Modified,
            Some(b'D') => ChangeKind::Deleted,
            Some(b'R' | b'C') => ChangeKind::Renamed,
            _ => ChangeKind::Unknown,
        };
        if matches!(kind, ChangeKind::Renamed) {
            index += 1;
        }
        let path = fields
            .get(index)
            .context("incomplete Git name-status output")?;
        let path = std::str::from_utf8(path)
            .context("Git path is not UTF-8")?
            .to_owned();
        index += 1;
        if kinds.insert(path.clone(), kind).is_some() {
            kinds.insert(path, ChangeKind::Unknown);
        }
    }
    Ok(paths
        .iter()
        .map(|path| ChangedPath {
            path: path.clone(),
            kind: kinds.get(path).copied().unwrap_or(ChangeKind::Unknown),
        })
        .collect())
}

fn run_impact_plan(
    repo: &Path,
    manifest: &Path,
    route_receipt: &Path,
    receipt: &Path,
    validate_receipt: bool,
    final_candidate: bool,
) -> Result<()> {
    let root = fs::canonicalize(repo).context("canonicalize repository")?;
    if final_candidate
        && !run_git_bytes(
            &root,
            &[
                "status".into(),
                "--porcelain=v1".into(),
                "-z".into(),
                "--untracked-files=all".into(),
            ],
        )?
        .is_empty()
    {
        anyhow::bail!("final candidate requires a clean repository snapshot");
    }
    let manifest_bytes =
        fs::read(resolve_repo_path(&root, manifest)?).context("read gate manifest")?;
    let manifest_value = load_manifest(&manifest_bytes).map_err(anyhow::Error::msg)?;
    let route_bytes =
        fs::read(resolve_repo_path(&root, route_receipt)?).context("read full route receipt")?;
    let route: GatePlan =
        serde_json::from_slice(&route_bytes).context("parse full route receipt")?;
    if !matches!(route.stage.as_str(), "task" | "pre_ci") {
        anyhow::bail!("development impact requires a task or pre_ci route");
    }
    let base_revision = resolve_git_revision(&root, &route.base_revision)?;
    let head_revision = resolve_git_revision(&root, &route.head_revision)?;
    run_git_bytes(
        &root,
        &[
            "merge-base".into(),
            "--is-ancestor".into(),
            base_revision.clone(),
            head_revision.clone(),
        ],
    )
    .context("development impact base must be an ancestor of the route head")?;
    if resolve_git_revision(&root, "HEAD")? != head_revision {
        anyhow::bail!("development impact route head does not match checked-out HEAD");
    }
    let changed_paths = git_changed_paths(&root, &base_revision, &head_revision)?;
    let contract = route
        .contract_path
        .as_ref()
        .map(|path| load_contract_fact(&root, Path::new(path)))
        .transpose()?;
    let input = GatePlanInput {
        base_revision: base_revision.clone(),
        head_revision: head_revision.clone(),
        stage: route.stage.clone(),
        risk: route.requested_risk.clone(),
        requested_profile: route.requested_profile.clone(),
        changed_paths: changed_paths.clone(),
        manifest_digest: format!("sha256:{}", hex::encode(sha256_bytes(&manifest_bytes))),
        contract_path: contract.as_ref().map(|fact| fact.relative_path.clone()),
        contract_digest: contract.as_ref().map(|fact| fact.digest.clone()),
        contract_risk: contract.as_ref().map(|fact| fact.risk.clone()),
    };
    validate_gate_plan(&manifest_value, &input, &route)
        .map_err(|error| anyhow::anyhow!(format_gate_plan_error(error)))?;
    let facts = git_impact_changes(&root, &base_revision, &head_revision, &changed_paths)?;
    let expected =
        DevelopmentImpactReceipt::derive(&manifest_value, &route, facts.clone(), final_candidate)?;
    if validate_receipt {
        let bytes = fs::read(resolve_repo_path(&root, receipt)?).context("read impact receipt")?;
        let actual: DevelopmentImpactReceipt =
            serde_json::from_slice(&bytes).context("parse impact receipt")?;
        if actual != expected
            || git_impact_changes(&root, &base_revision, &head_revision, &changed_paths)? != facts
        {
            anyhow::bail!("impact receipt does not match current repository facts");
        }
        if std::env::var("AI_COCKPIT_RETURN_VALIDATED_IMPACT_EXECUTION").as_deref() == Ok("1") {
            anyhow::ensure!(
                !actual.selected_gate_ids.is_empty(),
                "impact selection is not a valid subset of the full route"
            );
            let gates = actual
                .execution_order
                .iter()
                .map(|id| {
                    let index = manifest_value
                        .gates
                        .binary_search_by(|gate| gate.id.cmp(id))
                        .map_err(|_| {
                            anyhow::anyhow!(
                                "impact execution gate {id} is absent from the manifest"
                            )
                        })?;
                    Ok(repository_gate_inventory::gate_entry(
                        &manifest_value.gates[index],
                    ))
                })
                .collect::<Result<Vec<_>>>()?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "validatedImpactReceipt": actual,
                    "impactReceiptFileDigest": cockpit_core::Digest::sha256_bytes(&bytes),
                    "executionGates": gates,
                }))?
            );
        } else {
            println!("{}", serde_json::to_string_pretty(&actual)?);
        }
    } else {
        let path = resolve_repo_path(&root, receipt)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).context("create impact receipt parent")?;
        }
        fs::write(
            &path,
            format!("{}\n", serde_json::to_string_pretty(&expected)?),
        )
        .context("write impact receipt")?;
        println!("{}", serde_json::to_string_pretty(&expected)?);
    }
    Ok(())
}

fn run_release_plan(input: &Path, output: Option<&Path>) -> Result<()> {
    let request_bytes = fs::read(input).context("read ReleaseRequest")?;
    let request: ReleaseRequestInput =
        serde_json::from_slice(&request_bytes).context("parse ReleaseRequestInput JSON")?;
    write_release_plan(request, output)
}

#[derive(Parser)]
struct ReleasePlanFields {
    #[arg(long, allow_hyphen_values = true)]
    repository_id: String,
    #[arg(long, allow_hyphen_values = true)]
    event: String,
    #[arg(long, allow_hyphen_values = true)]
    head_revision: String,
    #[arg(long, allow_hyphen_values = true)]
    base_revision: String,
    #[arg(long, allow_hyphen_values = true)]
    source_revision: String,
    #[arg(long, allow_hyphen_values = true)]
    from_tag: String,
    #[arg(long, allow_hyphen_values = true)]
    to_tag: String,
    #[arg(long, allow_hyphen_values = true)]
    work_item_id: String,
    #[arg(long, allow_hyphen_values = true)]
    source_work_item_id: String,
    #[arg(long, allow_hyphen_values = true)]
    contract_path: String,
    #[arg(long, allow_hyphen_values = true)]
    contract_digest: String,
    #[arg(long, allow_hyphen_values = true)]
    source_contract_path: String,
    #[arg(long, allow_hyphen_values = true)]
    source_contract_digest: String,
    #[arg(long, allow_hyphen_values = true)]
    handoff_run_id: String,
    #[arg(long, allow_hyphen_values = true)]
    reuse_run_id: String,
    #[arg(long, allow_hyphen_values = true)]
    reuse_acceptance_run_id: String,
    #[arg(long, action = clap::ArgAction::Set)]
    publish_existing_tag: bool,
    #[arg(long, action = clap::ArgAction::Set)]
    publish_candidate: bool,
    #[arg(long)]
    publish_target: Option<ReleasePublishTarget>,
    #[arg(long, action = clap::ArgAction::Set, default_value_t = false)]
    publish_selected_platform: bool,
    #[arg(long, action = clap::ArgAction::Set)]
    post_release_acceptance: bool,
    #[arg(long, action = clap::ArgAction::Set)]
    close_only: bool,
    #[arg(long, requires = "archive_finish_parent")]
    archive_repository: Option<PathBuf>,
    #[arg(long, requires = "archive_repository")]
    archive_finish_parent: Option<String>,
    #[arg(long = "recovery-evidence", num_args = 2, value_names = ["PATH", "DIGEST"], allow_hyphen_values = true)]
    recovery_evidence_fields: Vec<String>,
    #[arg(long)]
    output: PathBuf,
}

impl ReleasePlanFields {
    fn resolve(self) -> Result<()> {
        let archived_candidate = self.publish_candidate
            && self.contract_path
                == format!(".ai/work-items/archive/{}.contract.json", self.work_item_id);
        match (
            archived_candidate,
            self.archive_repository.as_deref(),
            self.archive_finish_parent.as_deref(),
        ) {
            (true, Some(repo), Some(parent)) => {
                if self.source_work_item_id != self.work_item_id
                    || self.source_contract_path
                        != format!(".ai/work-items/active/{}.contract.json", self.work_item_id)
                {
                    anyhow::bail!("source and archive must identify the same Work Item");
                }
                cockpit_repository::validate_release_archive_git_binding(
                    repo,
                    &self.work_item_id,
                    &self.source_revision,
                    &self.head_revision,
                    parent,
                )
                .with_context(|| {
                    format!(
                        "archive Git binding for finish {}, parent {}, archive {}",
                        self.source_revision, parent, self.head_revision
                    )
                })?;
            }
            (true, _, _) => anyhow::bail!("archive release requires a local Git binding"),
            (false, None, None) => {}
            (false, _, _) => {
                anyhow::bail!("archive Git binding is only valid for an archived candidate")
            }
        }
        let nonempty = |value: String| (!value.is_empty()).then_some(value);
        let version = self
            .to_tag
            .strip_prefix('v')
            .unwrap_or(&self.to_tag)
            .to_owned();
        let (evidence_pairs, []) = self.recovery_evidence_fields.as_chunks::<2>() else {
            anyhow::bail!("release recovery evidence requires a path and digest");
        };
        let recovery_evidence = evidence_pairs
            .iter()
            .map(|[path, digest]| {
                Ok(ReleaseEvidenceBinding {
                    class: "archived_recovery".into(),
                    path: path.clone(),
                    digest: digest.parse()?,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        write_release_plan(
            ReleaseRequestInput {
                source_release_evidence: None,
                schema_version: 1,
                version: Some(version),
                repository_id: self.repository_id,
                event: self.event,
                head_revision: self.head_revision,
                base_revision: self.base_revision,
                source_revision: self.source_revision,
                from_tag: Some(self.from_tag),
                to_tag: Some(self.to_tag),
                publish_existing_tag: self.publish_existing_tag,
                publish_candidate: self.publish_candidate,
                publish_target: self.publish_target,
                publish_selected_platform: self.publish_selected_platform,
                post_release_acceptance: self.post_release_acceptance,
                close_only: self.close_only,
                work_item_id: nonempty(self.work_item_id),
                source_work_item_id: nonempty(self.source_work_item_id),
                contract_path: nonempty(self.contract_path),
                contract_digest: nonempty(self.contract_digest)
                    .map(|value| value.parse())
                    .transpose()?,
                source_contract_path: nonempty(self.source_contract_path),
                source_contract_digest: nonempty(self.source_contract_digest)
                    .map(|value| value.parse())
                    .transpose()?,
                handoff_run_id: nonempty(self.handoff_run_id),
                reuse_run_id: nonempty(self.reuse_run_id),
                reuse_acceptance_run_id: nonempty(self.reuse_acceptance_run_id),
                recovery_evidence,
                requested_mode: None,
            },
            Some(&self.output),
        )
    }
}

fn write_release_plan(request: ReleaseRequestInput, output: Option<&Path>) -> Result<()> {
    let plan = ReleasePlan::resolve_input(request).map_err(|error| anyhow::anyhow!(error))?;
    let envelope = ReleasePlanEnvelope::new(plan).map_err(|error| anyhow::anyhow!(error))?;
    let serialized = serde_json::to_string_pretty(&envelope)?;
    if let Some(output) = output {
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent).context("create ReleasePlan output parent")?;
        }
        fs::write(output, format!("{serialized}\n")).context("write ReleasePlan envelope")?;
    }
    println!("{serialized}");
    Ok(())
}

struct ContractFact {
    relative_path: String,
    digest: String,
    risk: String,
}

fn load_contract_fact(root: &Path, path: &Path) -> Result<ContractFact> {
    let fact = read_route_contract(root, path)?;
    if let Some(summary) = read_active_route_summary(root, &fact.relative_path)? {
        validate_lifecycle_summary(&summary)
            .map_err(|error| anyhow::anyhow!(format_gate_plan_error(error)))?;
    }
    Ok(fact)
}

fn read_route_contract(root: &Path, path: &Path) -> Result<ContractFact> {
    let candidate = resolve_repo_path(root, path)?;
    let metadata = fs::symlink_metadata(&candidate).context("inspect route Contract")?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        anyhow::bail!("Contract path must be a regular file");
    }
    let canonical = fs::canonicalize(&candidate).context("canonicalize route Contract")?;
    let relative = canonical
        .strip_prefix(root)
        .map_err(|_| anyhow::anyhow!("Contract path escapes repository"))?
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/");
    let bytes = fs::read(&canonical).context("read route Contract")?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).context("parse route Contract")?;
    let risk = value
        .get("risk")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| anyhow::anyhow!("Contract risk is missing"))?
        .to_owned();
    Ok(ContractFact {
        relative_path: relative,
        digest: format!("sha256:{}", hex::encode(sha256_bytes(&bytes))),
        risk,
    })
}

fn read_active_route_summary(root: &Path, relative: &str) -> Result<Option<serde_json::Value>> {
    let summary = root.join(".ai/work-items/active").join(
        Path::new(relative)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .strip_suffix(".contract.json")
            .map(|id| format!("{id}.summary.json"))
            .unwrap_or_default(),
    );
    let metadata = match fs::symlink_metadata(&summary) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => anyhow::bail!(
            "lifecycle_transition_invalid: unable to inspect active lifecycle Summary: {error}"
        ),
    };
    if !metadata.is_file() {
        anyhow::bail!(
            "lifecycle_transition_invalid: active lifecycle Summary is not a regular file"
        );
    }
    let summary_bytes = fs::read(&summary).map_err(|error| {
        anyhow::anyhow!(
            "lifecycle_transition_invalid: unable to read active lifecycle Summary: {error}"
        )
    })?;
    serde_json::from_slice(&summary_bytes)
        .map(Some)
        .map_err(|error| {
            anyhow::anyhow!(
                "lifecycle_transition_invalid: active lifecycle Summary is malformed: {error}"
            )
        })
}

fn resolve_repo_path(root: &Path, path: &Path) -> Result<PathBuf> {
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else {
        root.join(path)
    };
    if candidate.exists() {
        let canonical = fs::canonicalize(&candidate).context("canonicalize repository path")?;
        if !canonical.starts_with(root) {
            anyhow::bail!("path escapes repository");
        }
    }
    Ok(candidate)
}

fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).into()
}

fn run_git_bytes(root: &Path, args: &[String]) -> Result<Vec<u8>> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .context("launch git fact query")?;
    if !output.status.success() {
        anyhow::bail!(
            "git fact query failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

fn resolve_git_revision(root: &Path, revision: &str) -> Result<String> {
    let selector = format!("{revision}^{{commit}}");
    let output = run_git_bytes(root, &["rev-parse".into(), "--verify".into(), selector])?;
    let value = String::from_utf8(output).context("git revision is not UTF-8")?;
    let value = value.trim();
    if value.len() != 40 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        anyhow::bail!("invalid Git commit: {revision}");
    }
    Ok(value.to_owned())
}

struct DuplicateKeySeed;

struct DuplicateKeyVisitor;

impl<'de> serde::de::DeserializeSeed<'de> for DuplicateKeySeed {
    type Value = ();

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(DuplicateKeyVisitor)
    }
}

impl<'de> serde::de::Visitor<'de> for DuplicateKeyVisitor {
    type Value = ();

    fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a JSON value without duplicate object keys")
    }

    fn visit_bool<E>(self, _value: bool) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_i64<E>(self, _value: i64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_u64<E>(self, _value: u64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_f64<E>(self, _value: f64) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_str<E>(self, _value: &str) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_none<E>(self) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E>
    where
        E: serde::de::Error,
    {
        Ok(())
    }

    fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_any(DuplicateKeyVisitor)
    }

    fn visit_seq<A>(self, mut sequence: A) -> Result<Self::Value, A::Error>
    where
        A: serde::de::SeqAccess<'de>,
    {
        while sequence.next_element_seed(DuplicateKeySeed)?.is_some() {}
        Ok(())
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: serde::de::MapAccess<'de>,
    {
        let mut keys = std::collections::BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !keys.insert(key.clone()) {
                return Err(serde::de::Error::custom(format!(
                    "duplicate JSON object key: {key}"
                )));
            }
            map.next_value_seed(DuplicateKeySeed)?;
        }
        Ok(())
    }
}

pub(crate) fn reject_duplicate_json_keys(bytes: &[u8]) -> Result<(), String> {
    use serde::Deserializer as _;
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    deserializer
        .deserialize_any(DuplicateKeyVisitor)
        .map_err(|error| error.to_string())?;
    deserializer.end().map_err(|error| error.to_string())
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HostedRouteEvidence {
    schema_version: u32,
    work_item_id: String,
    runtime_digest: String,
    execution_repository: String,
    formal_receipt_digest: String,
    verification_state: String,
    failure_reason: Option<String>,
    execution_output: Option<HostedRouteOutput>,
    initial_actions: Vec<String>,
    refreshed_actions: Vec<String>,
    preflight_state: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HostedRouteOutput {
    schema_version: u32,
    source: String,
    file: String,
    sha256: String,
    provider_context: Option<HostedRouteProvider>,
    environment_digest: String,
    cargo_context: Option<serde_json::Value>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HostedRouteProvider {
    repository: String,
    run_id: String,
    run_attempt: String,
    job: String,
    head_sha: String,
    runner_os: String,
}

fn read_bounded_regular(root: &Path, path: &Path) -> Result<Vec<u8>> {
    let relative = path
        .strip_prefix(root)
        .context("hosted evidence escapes its repository")?;
    read_hosted_evidence(root, relative).context("read pinned hosted evidence")
}

struct ValidatedHostedReceipt {
    path: String,
    sha256: String,
    coverage: Option<workspace_package_runner::AuthenticatedCoverage>,
}

fn validated_hosted_receipt_path(
    root: &Path,
    execution_root: &Path,
    orchestration_path: &Path,
    contract: &ContractFact,
    route: &GatePlan,
    (base, head): (&str, &str),
    plan_packages: bool,
) -> Result<Option<ValidatedHostedReceipt>> {
    let active_prefix = ".ai/work-items/active/";
    let name = contract
        .relative_path
        .strip_prefix(active_prefix)
        .and_then(|value| value.strip_suffix(".contract.json"))
        .filter(|value| {
            !value.is_empty()
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
        })
        .ok_or_else(|| {
            anyhow::anyhow!("hosted verification requires an exact active Work Item Contract")
        })?;
    let target = format!(".ai/evidence/{name}.verification.json");
    if route.contract_path.as_deref() != Some(contract.relative_path.as_str())
        || route.changed_paths.contains(&target)
    {
        anyhow::bail!("hosted receipt is already part of the original route or Contract differs");
    }
    for args in [
        vec![
            "diff".into(),
            "--name-only".into(),
            "-z".into(),
            format!("{base}...{head}"),
            "--".into(),
        ],
        vec![
            "diff".into(),
            "--name-only".into(),
            "-z".into(),
            head.into(),
            "--".into(),
        ],
        vec!["ls-files".into(), "-z".into(), "--".into(), target.clone()],
    ] {
        if run_git_bytes(root, &args)?
            .split(|byte| *byte == 0)
            .any(|path| path == target.as_bytes())
        {
            anyhow::bail!("tracked or committed receipt changes cannot be excluded");
        }
    }
    let workspace_evidence = root.join(&target);
    if !workspace_evidence.exists() {
        return Ok(None);
    }
    for directory in [
        root.join(".ai"),
        root.join(".ai/evidence"),
        root.join("target"),
    ] {
        let metadata = fs::symlink_metadata(&directory)?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            anyhow::bail!("hosted evidence directory is unsafe");
        }
    }
    let expected_orchestration = root.join("target/hosted-runtime-orchestration.json");
    if fs::canonicalize(orchestration_path)? != expected_orchestration
        || fs::symlink_metadata(orchestration_path)?
            .file_type()
            .is_symlink()
    {
        anyhow::bail!("hosted orchestration path is not the canonical same-job artifact");
    }
    let orchestration_bytes = read_bounded_regular(root, orchestration_path)?;
    reject_duplicate_json_keys(&orchestration_bytes).map_err(|error| anyhow::anyhow!(error))?;
    let orchestration: HostedRouteEvidence = serde_json::from_slice(&orchestration_bytes)?;
    let input_metadata = fs::symlink_metadata(execution_root)?;
    if input_metadata.file_type().is_symlink() || !input_metadata.is_dir() {
        anyhow::bail!("hosted execution root is unsafe");
    }
    let execution_root = fs::canonicalize(execution_root)?;
    if fs::canonicalize(&orchestration.execution_repository)? != execution_root
        || execution_root == root
    {
        anyhow::bail!("hosted verification repository identity is invalid");
    }
    for directory in [
        execution_root.join(".ai"),
        execution_root.join(".ai/evidence"),
    ] {
        let metadata = fs::symlink_metadata(directory)?;
        if metadata.file_type().is_symlink() || !metadata.is_dir() {
            anyhow::bail!("isolated evidence directory is unsafe");
        }
    }
    let runtime = runtime_identity::load_current().context("load hosted Runtime identity")?;
    let bytes = read_bounded_regular(root, &workspace_evidence)?;
    let hosted_artifact = root.join("target/hosted-runtime-verification.json");
    if read_bounded_regular(root, &hosted_artifact)? != bytes {
        anyhow::bail!("hosted artifact and workspace receipt differ");
    }
    let isolated_evidence = execution_root.join(&target);
    if read_bounded_regular(&execution_root, &isolated_evidence)? != bytes {
        anyhow::bail!("hosted receipt bytes differ across worktrees");
    }
    let digest = format!("sha256:{}", hex::encode(sha256_bytes(&bytes)));
    if orchestration.schema_version != 1
        || orchestration.work_item_id != name
        || orchestration.runtime_digest != runtime.runtime_digest.to_string()
        || orchestration.formal_receipt_digest != digest
        || orchestration.verification_state != "passed"
        || !matches!(
            orchestration.preflight_state.as_str(),
            "passed" | "not_admitted_and_not_required"
        )
        || orchestration.failure_reason.is_some()
    {
        anyhow::bail!("hosted orchestration does not bind the current passed receipt");
    }
    let output = orchestration
        .execution_output
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("hosted Runtime output seal is missing"))?;
    let provider = output
        .provider_context
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("hosted provider context is missing"))?;
    let variables = [
        ("GITHUB_REPOSITORY", &provider.repository),
        ("GITHUB_RUN_ID", &provider.run_id),
        ("GITHUB_RUN_ATTEMPT", &provider.run_attempt),
        ("GITHUB_JOB", &provider.job),
        ("GITHUB_SHA", &provider.head_sha),
        ("RUNNER_OS", &provider.runner_os),
    ];
    if std::env::var("GITHUB_ACTIONS").ok().as_deref() != Some("true")
        || provider.runner_os != "Linux"
        || variables.iter().any(|(key, value)| {
            value.is_empty() || std::env::var(key).ok().as_deref() != Some(value.as_str())
        })
        || output.schema_version != 1
        || output.source != "runtime_stdout"
        || output.file != "hosted-runtime-execution.json"
        || !output
            .environment_digest
            .strip_prefix("sha256:")
            .is_some_and(|value| {
                value.len() == 64
                    && value
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
            })
    {
        anyhow::bail!("hosted output is not bound to the current Linux CI job");
    }
    let source_head = resolve_git_revision(root, "HEAD")?;
    let execution_head = resolve_git_revision(&execution_root, "HEAD")?;
    if source_head != provider.head_sha || execution_head != source_head {
        anyhow::bail!("hosted job and worktree HEAD identities differ");
    }
    if route.stage == "pull_request" {
        let parents = run_git_bytes(
            root,
            &[
                "show".into(),
                "-s".into(),
                "--format=%P".into(),
                source_head.clone(),
            ],
        )?;
        let parent_text = std::str::from_utf8(&parents)?;
        let parents: Vec<_> = parent_text.split_whitespace().collect();
        if parents.len() != 2 || parents[1] != head {
            anyhow::bail!("hosted PR merge does not bind the route head");
        }
        let ancestor = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(["merge-base", "--is-ancestor", base, parents[0]])
            .status()?;
        if !ancestor.success() {
            anyhow::bail!("route base is not an ancestor of the tested PR base");
        }
    } else if source_head != head {
        anyhow::bail!("hosted source HEAD does not bind the route head");
    }
    let stdout_path = root.join("target/hosted-runtime-execution.json");
    let stdout = read_bounded_regular(root, &stdout_path)?;
    if output.sha256 != format!("sha256:{}", hex::encode(sha256_bytes(&stdout))) {
        anyhow::bail!("hosted output seal differs");
    }
    reject_duplicate_json_keys(&bytes).map_err(|error| anyhow::anyhow!(error))?;
    reject_duplicate_json_keys(&stdout).map_err(|error| anyhow::anyhow!(error))?;
    let formal: serde_json::Value = serde_json::from_slice(&bytes)?;
    let output_value: serde_json::Value = serde_json::from_slice(&stdout)?;
    for key in [
        "passed",
        "runtimeDigest",
        "runtimeVersion",
        "repositoryId",
        "planReceipt",
        "results",
        "executionRecords",
    ] {
        let expected =
            if ["passed", "runtimeDigest", "runtimeVersion", "repositoryId"].contains(&key) {
                &formal[key]
            } else {
                &formal["receipt"][key]
            };
        if expected.is_null() || output_value[key] != *expected {
            anyhow::bail!("hosted output and formal receipt disagree on {key}");
        }
    }
    let source = cockpit_repository::work_item_status_snapshot_with_runtime(root, name, &runtime)?;
    let execution = cockpit_repository::work_item_status_snapshot_with_runtime(
        &execution_root,
        name,
        &runtime,
    )?;
    let formal_digest = cockpit_protocol::digest_json(&formal)?;
    for status in [&source, &execution] {
        if status.work_item_id != name
            || status.verification != "verified"
            || status.evidence_freshness.state != "fresh"
            || status.historical
            || status.repository_id != source.repository_id
            || status.source_digests.get("contract") != source.source_digests.get("contract")
            || status.source_digests.get("repositorySnapshot")
                != source.source_digests.get("repositorySnapshot")
            || status.source_digests.get("verificationEvidence")
                != source.source_digests.get("verificationEvidence")
            || status.source_digests.get("verificationEvidence") != Some(&formal_digest)
        {
            anyhow::bail!("hosted Runtime status is not fresh and identically bound");
        }
    }
    if source
        .source_digests
        .get("contract")
        .map(ToString::to_string)
        .as_deref()
        != formal["contractDigest"].as_str()
        || source
            .source_digests
            .get("repositorySnapshot")
            .map(ToString::to_string)
            .as_deref()
            != formal["repositorySnapshotDigest"].as_str()
        || source.repository_id != formal["repositoryId"].as_str().unwrap_or_default()
        || formal["workItemId"].as_str() != Some(name)
        || read_bounded_regular(root, &workspace_evidence)? != bytes
        || read_bounded_regular(root, &hosted_artifact)? != bytes
        || read_bounded_regular(&execution_root, &isolated_evidence)? != bytes
        || read_bounded_regular(root, orchestration_path)? != orchestration_bytes
        || read_bounded_regular(root, &stdout_path)? != stdout
        || runtime_identity::load_current()?.runtime_digest != runtime.runtime_digest
    {
        anyhow::bail!("hosted evidence changed or current identity differs during validation");
    }
    if plan_packages
        && std::env::var_os("AI_COCKPIT_VERIFICATION_RECEIPT")
            .map(PathBuf::from)
            .map(|path| root.join(path))
            != Some(hosted_artifact)
    {
        anyhow::bail!("hosted workspace package receipt must use the canonical same-job artifact");
    }
    let manifest = &formal["receipt"]["planReceipt"]["coverageManifest"];
    if plan_packages && !manifest.is_null() && !manifest.is_object() {
        anyhow::bail!("hosted workspace coverage manifest has an invalid format");
    }
    let mut package_coverage = None;
    if formal["receipt"]["planReceipt"]["coverageManifest"].is_object() {
        let declared = cockpit_repository::resolve_declared_verification_commands(
            &execution_root,
            name,
            false,
        )?;
        if declared.contract_digest.to_string() != formal["contractDigest"] {
            anyhow::bail!("hosted package Contract digest differs from the current declaration");
        }
        let cargo_lock_present = execution_root.join("Cargo.lock").is_file();
        let mut cargo = Command::new("cargo");
        cargo
            .args(["metadata", "--no-deps", "--format-version", "1"])
            .current_dir(&execution_root)
            .env("CARGO_NET_OFFLINE", "true");
        if cargo_lock_present {
            cargo.arg("--locked");
        }
        let metadata = cargo
            .output()
            .context("read current hosted Cargo package and target inventory")?;
        if !metadata.status.success() {
            anyhow::bail!(
                "current hosted Cargo inventory query failed: {}",
                String::from_utf8_lossy(&metadata.stderr)
            );
        }
        let coverage = workspace_package_runner::validate_hosted_package_coverage(
            &formal,
            workspace_package_runner::HostedPackageCoverageContext {
                metadata_bytes: &metadata.stdout,
                declarations: &declared.commands,
                work_item_id: name,
                runtime_digest: formal["runtimeDigest"]
                    .as_str()
                    .context("hosted receipt Runtime digest is missing")?,
                repository_id: formal["repositoryId"]
                    .as_str()
                    .context("hosted receipt repository identity is missing")?,
                snapshot_digest: formal["repositorySnapshotDigest"]
                    .as_str()
                    .context("hosted receipt snapshot digest is missing")?,
                contract_digest: formal["contractDigest"]
                    .as_str()
                    .context("hosted receipt Contract digest is missing")?,
                cargo_lock_present,
                verification_state: &orchestration.verification_state,
            },
        )?;
        if plan_packages {
            package_coverage = Some(workspace_package_runner::AuthenticatedCoverage {
                hosted_packages: coverage.hosted_runtime_executed,
                required_packages: coverage.coverage_required,
                verification_state: orchestration.verification_state.clone(),
                execution_repository: execution_root.clone(),
                cargo_seal: serde_json::json!({"cargoContext": output.cargo_context}),
                target_evidence: None,
            });
        }
    }
    if plan_packages && package_coverage.is_none() {
        let declared = cockpit_repository::resolve_declared_verification_commands(
            &execution_root,
            name,
            false,
        )?;
        if declared.contract_digest.to_string() != formal["contractDigest"] {
            anyhow::bail!(
                "hosted target coverage Contract digest differs from the current declaration"
            );
        }
        package_coverage = Some(workspace_package_runner::AuthenticatedCoverage {
            hosted_packages: Vec::new(),
            required_packages: Vec::new(),
            verification_state: orchestration.verification_state.clone(),
            execution_repository: execution_root,
            cargo_seal: serde_json::json!({
                "cargoContext": output.cargo_context,
                "environmentDigest": output.environment_digest,
            }),
            target_evidence: Some(workspace_package_runner::AuthenticatedTargetEvidence {
                formal,
                stdout: output_value,
                declarations: declared.commands,
            }),
        });
    }
    let _ = (
        &orchestration.initial_actions,
        &orchestration.refreshed_actions,
        &orchestration.preflight_state,
        &output.environment_digest,
        &output.cargo_context,
    );
    Ok(Some(ValidatedHostedReceipt {
        path: target,
        sha256: digest,
        coverage: package_coverage,
    }))
}

fn git_changed_paths(root: &Path, base: &str, head: &str) -> Result<Vec<String>> {
    let queries = [
        vec![
            "diff".into(),
            "--name-only".into(),
            "-z".into(),
            format!("{base}...{head}"),
            "--".into(),
        ],
        vec![
            "diff".into(),
            "--name-only".into(),
            "-z".into(),
            head.into(),
            "--".into(),
        ],
        vec![
            "ls-files".into(),
            "--others".into(),
            "--exclude-standard".into(),
            "-z".into(),
        ],
    ];
    let mut paths = Vec::new();
    for query in queries {
        let output = run_git_bytes(root, &query)?;
        for path in output
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
        {
            paths.push(String::from_utf8(path.to_vec()).context("Git path is not UTF-8")?);
        }
    }
    cockpit_verification::gate_plan::normalize_paths(&paths)
        .map_err(|error| anyhow::anyhow!(format_gate_plan_error(error)))
}

fn format_gate_plan_error(error: GatePlanError) -> String {
    match error {
        GatePlanError::LifecycleInvalid(detail) => {
            format!("lifecycle_transition_invalid: {detail}")
        }
        GatePlanError::LifecycleStale(detail) => format!("lifecycle_transition_stale: {detail}"),
        other => other.to_string(),
    }
}

fn output_language(explicit: Option<&str>) -> &'static str {
    let value = explicit
        .map(str::to_owned)
        .or_else(|| std::env::var("AI_COCKPIT_LANGUAGE").ok())
        .or_else(|| std::env::var("LC_ALL").ok())
        .or_else(|| std::env::var("LANGUAGE").ok())
        .or_else(|| std::env::var("LANG").ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    cockpit_protocol::normalize_work_item_outcome_language(&value)
}

fn collaboration_runtime(runtime: &RuntimeContext) -> RuntimeCapabilityBinding {
    RuntimeCapabilityBinding {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
    }
}

fn collaboration_store(
    repo: &Path,
    runtime: &RuntimeContext,
    write: bool,
) -> Result<cockpit_repository::CoordinationStore> {
    let git = GitRepository::discover(repo).context("discover repository topology")?;
    let binding = collaboration_runtime(runtime);
    let store = if write {
        cockpit_repository::CoordinationStore::open(&git, binding)
    } else {
        cockpit_repository::CoordinationStore::open_read_only(&git, binding)
    }
    .context("open candidate collaboration store")?;
    Ok(store)
}

fn read_json_file<T: DeserializeOwned>(path: &Path, description: &str) -> Result<T> {
    serde_json::from_slice(&fs::read(path).with_context(|| format!("read {description}"))?)
        .with_context(|| format!("parse {description}"))
}

fn coordination_output(
    store: &cockpit_repository::CoordinationStore,
    result: serde_json::Value,
) -> Result<()> {
    let projection = cockpit_repository::collaboration_projection(store)
        .context("refresh collaboration projection")?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "result": result,
            "projection": projection,
        }))?
    );
    Ok(())
}

fn run_coordination_command(
    command: WorkItemCoordinationCommand,
    runtime: &RuntimeContext,
) -> Result<()> {
    match command {
        WorkItemCoordinationCommand::Inspect { repo } => {
            let store = collaboration_store(&repo, runtime, false)?;
            let projection = cockpit_repository::collaboration_projection(&store)
                .context("inspect collaboration projection")?;
            println!("{}", serde_json::to_string_pretty(&projection)?);
        }
        WorkItemCoordinationCommand::Register { repo, input } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let registration: WorktreeRegistration = read_json_file(&input, "registration")?;
            let result = store.register(registration).context("register Work Item")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::ReportImpact { repo, input } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let event: CoordinationEvent = read_json_file(&input, "impact event")?;
            let result = cockpit_repository::report_impact(&store, event)
                .context("report collaboration impact")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::PublishOutcome {
            repo,
            id,
            generation,
            outcome_id,
        } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let result = cockpit_repository::publish_outcome(&store, &id, generation, &outcome_id)
                .context("publish current Work Item outcome")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::RequestPause { repo, input } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let request: CoordinationRequest = read_json_file(&input, "coordination request")?;
            let result = cockpit_repository::request_safe_pause(&store, request)
                .context("request safe pause")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::PauseUnknownComposition { repo, id, attempt } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let result = cockpit_repository::pause_unknown_composition(&store, &id, &attempt)
                .context("pause Work Item and preserve the unknown composition result")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::TrackUnknownComposition { repo, id, attempt } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let result = cockpit_repository::track_unknown_composition(&store, &id, &attempt)
                .context("track unresolved composition without claiming a stop")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::Acknowledge {
            repo,
            request_id,
            state,
        } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let state: CoordinationRequestState =
                serde_json::from_value(serde_json::Value::String(state))
                    .context("parse coordination request state")?;
            let result = cockpit_repository::acknowledge_pause(&store, &request_id, state)
                .context("acknowledge safe pause")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::Resume {
            repo,
            id,
            generation,
        } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let result = cockpit_repository::resume_and_re_evaluate(&store, &id, generation)
                .context("resume and re-evaluate Work Item")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::Recover {
            repo,
            event_id,
            consumer_work_item_id,
            consumer_generation,
        } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let result = cockpit_repository::recover_impact(
                &store,
                &event_id,
                &consumer_work_item_id,
                consumer_generation,
            )
            .context("consume recovered impact")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::CheckEnvironmentDrift { repo, input } => {
            let request: cockpit_protocol::EnvironmentDriftRequest =
                read_json_file(&input, "environment drift request")?;
            let git = GitRepository::discover(&repo).context("discover repository topology")?;
            let store = cockpit_repository::CoordinationStore::open_read_only(
                &git,
                collaboration_runtime(runtime),
            )
            .context("open candidate environment drift store read-only")?;
            let pending = store
                .environment_drift_pending(&request)
                .context("check Runtime-observed environment drift")?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({"pending": pending}))?
            );
        }
        WorkItemCoordinationCommand::RecordEnvironmentDrift { repo, input } => {
            let request: cockpit_protocol::EnvironmentDriftRequest =
                read_json_file(&input, "environment drift request")?;
            let git = GitRepository::discover(&repo).context("discover repository topology")?;
            let store =
                cockpit_repository::CoordinationStore::open(&git, collaboration_runtime(runtime))
                    .context("open candidate environment drift store for writing")?;
            let result = store
                .record_environment_drift(&request)
                .context("persist Runtime-observed environment drift")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
    }
    Ok(())
}

fn run_composition_command(
    repo: PathBuf,
    work_item_id: String,
    generation: u64,
    input_path: PathBuf,
    retry_attempt: Option<&str>,
    runtime: &RuntimeContext,
) -> Result<()> {
    let mut input: cockpit_verification::CompositionInput =
        read_json_file(&input_path, "composition input")?;
    let candidate = collaboration_runtime(runtime);
    if !input.binding.verifier.same_identity(&candidate) {
        anyhow::bail!(
            "unsupported_runtime_capability: composition verifier identity differs from current candidate"
        )
    }
    input.repository_root = repo.clone();
    let store = collaboration_store(&repo, runtime, true)?;
    let attempt = cockpit_repository::run_admitted_composition_with_retry(
        &store,
        &work_item_id,
        generation,
        input,
        retry_attempt,
    )
    .context("run admitted composition")?;
    coordination_output(&store, serde_json::to_value(attempt)?)
}

#[cfg(test)]
fn record_ordinary_cleanup_command(
    repo: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value> {
    let receipt =
        cockpit_repository::record_ordinary_cleanup_with_runtime(repo, work_item_id, runtime)
            .context("record ordinary cleanup")?;
    serde_json::to_value(receipt).context("encode ordinary cleanup receipt")
}

fn main() {
    run_entry(None, None);
}

pub fn run_entry(
    gitlab_host: Option<&cockpit_agent::gitlab_observation::GitlabObservationHost<'_>>,
    audit_host: Option<&dyn dependency_audit::AuditRecoveryHost>,
) {
    dispatch_entry(std::env::args_os().skip(1), gitlab_host, audit_host, None);
}

pub fn run_entry_with_gitlab_finalization(
    gitlab_host: &cockpit_agent::gitlab_observation::GitlabFinalizationHost<'_>,
    audit_host: Option<&dyn dependency_audit::AuditRecoveryHost>,
) {
    dispatch_entry(
        std::env::args_os().skip(1),
        Some(gitlab_host.observation),
        audit_host,
        Some(gitlab_host),
    );
}

fn dispatch_entry(
    mut arguments: impl ExactSizeIterator<Item = std::ffi::OsString>,
    gitlab_host: Option<&cockpit_agent::gitlab_observation::GitlabObservationHost<'_>>,
    audit_host: Option<&dyn dependency_audit::AuditRecoveryHost>,
    finalization: Option<&dyn cockpit_protocol::gitlab_finalization::GitlabFinalizationObserver>,
) {
    let first = arguments.next();
    if first.as_deref() == Some(std::ffi::OsStr::new("__no-warnings")) {
        std::process::exit(no_warnings::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__workspace-package-selection")) {
        std::process::exit(workspace_package_runner::run_package_selection(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__workspace-package-tests")) {
        std::process::exit(workspace_package_runner::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__windows-suite-aggregate")) {
        std::process::exit(windows_suite_aggregation::run(arguments));
    }
    if first.as_deref()
        == Some(std::ffi::OsStr::new(
            parity_fixture_documents::RUN_FIXED_REGRESSION,
        ))
    {
        std::process::exit(parity_fixture_documents::run_fixed_regression(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new(pending_parity_registry::COMMAND)) {
        std::process::exit(pending_parity_registry::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__pending-parity-fixture-rows")) {
        std::process::exit(parity_fixture_documents::run_pending_rows(arguments));
    }
    if first.as_deref()
        == Some(std::ffi::OsStr::new(
            historical_applicability::COGNITIVE_COMMAND,
        ))
    {
        std::process::exit(historical_applicability::run_cognitive(arguments));
    }
    if first.as_deref()
        == Some(std::ffi::OsStr::new(
            historical_gate_receipt::VERIFY_COMMAND,
        ))
    {
        std::process::exit(historical_gate_receipt::verify_from_stdin(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new(reference_inventory_gate::COMMAND)) {
        std::process::exit(reference_inventory_gate::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__hosted-worktree-cleanup")) {
        std::process::exit(hosted_worktree_cleanup::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__hosted-worktree-prepare")) {
        std::process::exit(hosted_worktree_cleanup::run_prepare(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new(hosted_runtime_command::COMMAND)) {
        std::process::exit(hosted_runtime_command::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new(hosted_runtime_artifacts::COMMAND)) {
        std::process::exit(hosted_runtime_artifacts::run(arguments));
    }
    if first.as_deref()
        == Some(std::ffi::OsStr::new(
            hosted_runtime_orchestrator::BOOTSTRAP_COMMAND,
        ))
    {
        std::process::exit(hosted_runtime_orchestrator::run_blocked_bootstrap(
            arguments,
        ));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new(hosted_runtime_orchestrator::COMMAND)) {
        std::process::exit(hosted_runtime_orchestrator::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__repository-gate-execute")) {
        std::process::exit(native_gate_execution::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__governance-integrity-source-only")) {
        std::process::exit(native_governance_integrity::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__development-impact")) {
        std::process::exit(development_impact::dispatch(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__preview-selected-release-binding")) {
        std::process::exit(scoped_release_stage::run_binding(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__stage-platform-release")) {
        std::process::exit(scoped_release_stage::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__resolve-work-item")) {
        std::process::exit(work_item_selection::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__release-source-quality-preflight")) {
        match release_plan_resolution::run_source_quality_preflight(arguments) {
            Ok(code) => std::process::exit(code),
            Err(error) => {
                eprintln!("release source quality preflight: {error:#}");
                std::process::exit(1);
            }
        }
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__export-workflow-release-plan")) {
        if arguments.next().is_some() {
            eprintln!("unexpected workflow ReleasePlan arguments");
            std::process::exit(64);
        }
        if let Err(error) = release_plan_resolution::export_workflow_release_plan() {
            eprintln!("export workflow ReleasePlan: {error:#}");
            std::process::exit(1);
        }
        return;
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__write-release-lifecycle-handoff")) {
        if arguments.next().is_some() {
            eprintln!("unexpected release lifecycle handoff arguments");
            std::process::exit(64);
        }
        if let Err(error) = release_plan_resolution::write_lifecycle_handoff() {
            eprintln!("write release lifecycle handoff: {error:#}");
            std::process::exit(1);
        }
        return;
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__select-historical-gate-runner")) {
        if let Err(error) = release_plan_resolution::select_historical_gate_runner(arguments) {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        return;
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__release-source-provider-preflight")) {
        std::process::exit(release_plan_resolution::source_provider::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__resolve-release-plan")) {
        std::process::exit(release_plan_resolution::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new(release_transition::COMMAND)) {
        std::process::exit(release_transition::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__release-plan-from-fields")) {
        let fields = ReleasePlanFields::parse_from(
            std::iter::once(std::ffi::OsString::from(
                "ai-cockpit __release-plan-from-fields",
            ))
            .chain(arguments),
        );
        if let Err(error) = fields.resolve() {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        return;
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__provision-dependency-audit")) {
        if arguments.next().is_some() {
            eprintln!("usage: ai-cockpit __provision-dependency-audit");
            std::process::exit(2);
        }
        std::process::exit(dependency_audit::provision_and_run());
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__dependency-audit")) {
        std::process::exit(dependency_audit::run(arguments, audit_host));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__candidate-archive-transition")) {
        std::process::exit(repository_gate_inventory::preflight::run_archive_transition(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__runtime-shadow-policy-command")) {
        if let Err(error) = repository_gate_inventory::resolve_shadow_command(arguments) {
            eprintln!("{error:#}");
            std::process::exit(1);
        }
        return;
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__candidate-preflight")) {
        std::process::exit(repository_gate_inventory::preflight::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__repository-gate-inventory")) {
        std::process::exit(repository_gate_inventory::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__repository-gate-report")) {
        std::process::exit(repository_gate_report::run(
            native_governance_integrity::adapter_integrity::findings,
        ));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__repository-prechecks")) {
        std::process::exit(repository_precheck::run_repository_prechecks(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__source-repository-prechecks")) {
        std::process::exit(repository_precheck::run_source_repository_prechecks_cli(
            arguments,
        ));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("help"))
        && arguments.len() == 1
        && arguments.next().as_deref()
            == Some(std::ffi::OsStr::new(managed_verification::COMMAND_NAME))
    {
        std::process::exit(managed_verification::print_help());
    }
    if first.as_deref() == Some(std::ffi::OsStr::new(managed_verification::COMMAND_NAME)) {
        std::process::exit(managed_verification::run_with_source_prechecks(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__managed-work-item-verification")) {
        std::process::exit(managed_verification::run(arguments));
    }
    if first.as_deref()
        == Some(std::ffi::OsStr::new(
            "__repository-precheck-version-consistency",
        ))
    {
        std::process::exit(repository_precheck::run_local_version_consistency(
            arguments,
        ));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__ci-quality-route")) {
        std::process::exit(ci_quality_route::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__first-party-script-policy")) {
        std::process::exit(first_party_script_policy::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__reference-source-policy")) {
        std::process::exit(reference_source_policy::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__reference-source-policy-regression")) {
        std::process::exit(reference_source_policy::run_regression());
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__documentation-status")) {
        std::process::exit(documentation_acceptance::run_status(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__documentation-acceptance")) {
        std::process::exit(documentation_acceptance::run(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__documentation-acceptance-runtime")) {
        std::process::exit(documentation_acceptance::run_preloaded_runtime(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__documentation-reader")) {
        std::process::exit(documentation_reader::run(arguments));
    }
    if first.as_deref()
        == Some(std::ffi::OsStr::new(
            public_help::COORDINATION_ACCEPTANCE_COMMAND,
        ))
    {
        std::process::exit(public_help::run_coordination_acceptance(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__getting-started-semantic")) {
        std::process::exit(repository_precheck::run_getting_started_semantic(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__reference-example-commands")) {
        std::process::exit(repository_precheck::run_reference_example_commands(
            arguments,
        ));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__repository-precheck-doc-budget")) {
        std::process::exit(repository_precheck::run_documentation_budget(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__repository-precheck-action-runtime")) {
        std::process::exit(repository_precheck::run_action_runtime_policy(arguments));
    }
    if first.as_deref()
        == Some(std::ffi::OsStr::new(
            "__repository-precheck-action-runtime-regression",
        ))
    {
        std::process::exit(repository_precheck::run_action_runtime_policy_regression(
            arguments,
        ));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__workflow-source-facts")) {
        std::process::exit(repository_precheck::run_workflow_source_facts(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__workflow-static-policy")) {
        std::process::exit(repository_precheck::run_workflow_static_policy(arguments));
    }
    if first.as_deref() == Some(std::ffi::OsStr::new("__process-observer-test-runner")) {
        std::process::exit(process_observer_test_runner::run(arguments));
    }
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("__verification-supervisor"))
    {
        if let Err(error) = cockpit_verification::run_verification_supervisor_stdio() {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    let verification_admission =
        cockpit_repository::verification_admission::verification_admission_host();
    let result = if gitlab_host.is_some() || finalization.is_some() {
        run_with_gitlab_host(gitlab_host, finalization)
    } else {
        std::thread::Builder::new()
            .name("ai-cockpit-cli".into())
            .stack_size(4 * 1024 * 1024)
            .spawn(move || match verification_admission {
                Some(host) => {
                    cockpit_repository::verification_admission::with_verification_admission_host(
                        host, run,
                    )
                }
                None => run(),
            })
            .map_err(|error| anyhow::anyhow!("start CLI worker: {error}"))
            .and_then(|worker| match worker.join() {
                Ok(result) => result,
                Err(payload) => std::panic::resume_unwind(payload),
            })
    };

    if let Err(error) = result {
        std::process::exit(print_cli_error(&error));
    }
}

fn print_cli_error(error: &anyhow::Error) -> i32 {
    if let Some(failure) = error.downcast_ref::<GatePlanCliFailure>() {
        eprintln!(
            "{}",
            serde_json::to_string(&failure.payload).expect("gate-plan failure serializes")
        );
        eprintln!("{}", failure.detail);
        return GATE_PLAN_FAILURE_EXIT_CODE;
    }
    eprintln!("{error:#}");
    1
}

fn run() -> Result<()> {
    run_with_gitlab_host(None, None)
}

fn run_with_gitlab_host(
    gitlab_host: Option<&cockpit_agent::gitlab_observation::GitlabObservationHost<'_>>,
    finalization: Option<&dyn cockpit_protocol::gitlab_finalization::GitlabFinalizationObserver>,
) -> Result<()> {
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("__verification-supervisor"))
    {
        return cockpit_verification::run_verification_supervisor_stdio()
            .map_err(anyhow::Error::msg);
    }
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("__composition-supervisor"))
    {
        return cockpit_repository::run_composition_supervisor_stdio().map_err(anyhow::Error::msg);
    }
    let mut arguments = std::env::args_os().skip(1);
    if arguments.next().as_deref() == Some(std::ffi::OsStr::new("help")) {
        let help_arguments = arguments.collect::<Vec<_>>();
        if public_help::is_json_request(&help_arguments) {
            std::process::exit(public_help::print_json(&help_arguments));
        }
    }
    if std::env::args_os().skip(1).eq(["-h"]) {
        public_help::root().print_help()?;
        return Ok(());
    }
    if std::env::args_os().skip(1).eq(["help"]) || std::env::args_os().skip(1).eq(["--help"]) {
        let command = public_help::root();
        let index = public_help::render_index(&command);
        command.after_long_help(index).print_long_help()?;
        return Ok(());
    }
    let cli = Cli::parse();
    let task_caller: Option<cockpit_protocol::TaskAuthorizationCaller> = cli
        .task_caller
        .as_ref()
        .map(|path| read_json_file(path, "explicit task caller"))
        .transpose()?;

    if let CommandKind::IsolationManifest {
        root,
        output,
        paths_file,
        mask_ancestors_of,
        source_checkout_output,
        check_containment_of,
    } = &cli.command
    {
        if let Some(manifest) = check_containment_of {
            let records: Vec<cockpit_isolation::ManifestRecord> = fs::read_to_string(manifest)?
                .lines()
                .map(serde_json::from_str)
                .collect::<std::result::Result<_, _>>()?;
            cockpit_isolation::validate_symlink_containment(root, &records)?;
            return Ok(());
        }
        return run_isolation_manifest(
            root,
            output.as_ref(),
            paths_file.as_ref(),
            mask_ancestors_of.as_deref(),
            source_checkout_output.as_deref(),
        );
    }
    if let CommandKind::GatePlan {
        repo,
        manifest,
        base,
        head,
        stage,
        risk,
        contract,
        profile,
        receipt,
        validate_receipt,
        hosted_verification_repository,
        hosted_verification_orchestration,
        run_hosted_workspace_packages,
    } = &cli.command
    {
        return run_gate_plan(GatePlanOptions {
            repo,
            manifest,
            base,
            head,
            stage,
            risk,
            contract: contract.as_ref(),
            profile: profile.as_deref(),
            receipt,
            validate_receipt: *validate_receipt,
            hosted_verification_repository: hosted_verification_repository.as_deref(),
            hosted_verification_orchestration: hosted_verification_orchestration.as_deref(),
            run_hosted_workspace_packages: *run_hosted_workspace_packages,
        })
        .map_err(|error| anyhow::Error::new(GatePlanCliFailure::from_error(error)));
    }
    if let CommandKind::ImpactPlan {
        repo,
        manifest,
        route_receipt,
        receipt,
        validate_receipt,
        final_candidate,
    } = &cli.command
    {
        return run_impact_plan(
            repo,
            manifest,
            route_receipt,
            receipt,
            *validate_receipt,
            *final_candidate,
        );
    }
    if let CommandKind::LocalGates {
        repo,
        manifest,
        base,
        stage,
        risk,
        profile,
        contract,
        route_receipt,
        impact_receipt,
        contract_gate_report,
        expected_head,
        final_candidate,
        report,
        result,
        timeout_seconds,
    } = &cli.command
    {
        if stage != "merge" && route_receipt.is_some() && impact_receipt.is_none() {
            <Cli as clap::CommandFactory>::command()
                .error(
                    clap::error::ErrorKind::MissingRequiredArgument,
                    "--impact-receipt is required with --route-receipt for task and pre_ci",
                )
                .exit();
        }
        let code = local_repository_gates::run(local_repository_gates::Options {
            repository: repo.clone(),
            manifest: manifest.clone(),
            base: base.clone(),
            stage: stage.clone(),
            risk: risk.clone(),
            profile: profile.clone(),
            contract: contract.clone(),
            route_receipt: route_receipt.clone(),
            impact_receipt: impact_receipt.clone(),
            contract_gate_report: contract_gate_report.clone(),
            expected_head: expected_head.clone(),
            final_candidate: *final_candidate,
            report: report.clone(),
            result: result.clone(),
            timeout: *timeout_seconds,
        })?;
        std::process::exit(code);
    }
    if let CommandKind::ReleasePlan { input, output } = &cli.command {
        return run_release_plan(input, output.as_deref());
    }
    let runtime_context = runtime_identity::load_current().context("load runtime identity")?;
    match cli.command {
        CommandKind::Inspect { repo, json: _ } => {
            let git = GitRepository::discover(&repo).context("discover repository")?;
            let snapshot = git.snapshot().context("create repository snapshot")?;
            let output = json!({
                "runtimeVersion": &runtime_context.runtime_version,
                "runtimeDigest": &runtime_context.runtime_digest,
                "protocolVersion": runtime_context.protocol_version,
                "repositoryRoot": snapshot.root,
                "gitRoot": snapshot.git_root,
                "head": snapshot.head,
                "changedPaths": snapshot.changed_paths,
                "gitCalls": snapshot.git_calls,
                "treeDigest": snapshot.tree_digest,
                "diffDigest": snapshot.diff_digest,
                "dependencyFingerprint": snapshot.dependency_fingerprint,
                "filesRead": snapshot.files_read,
                "filesHashed": snapshot.files_hashed,
            });
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        CommandKind::Preflight { repo, contract, id } => {
            require_compatible(&repo, &runtime_context)?;
            let result = if let Some(id) = id {
                cockpit_repository::preflight_activation_recovery_with_caller(
                    &repo,
                    &id,
                    &runtime_context,
                    task_caller.as_ref(),
                )
            } else {
                let contract = contract.context("preflight requires --contract or --id")?;
                preflight_work_item_with_caller(
                    &repo,
                    &contract,
                    &runtime_context,
                    task_caller.as_ref(),
                )
            }
            .context("evaluate and record preflight decision")?;
            if result
                .decision
                .safe_actions
                .iter()
                .any(|action| action == "collect_required_evidence")
            {
                eprintln!(
                    "Collect the required evidence listed by preflight, then repeat the same preflight invocation to recheck admission."
                );
            }
            println!("{}", serde_json::to_string_pretty(&result)?);
        }
        CommandKind::Observe { repo } => {
            let git = GitRepository::discover(&repo).context("discover repository")?;
            let snapshot = git.snapshot().context("create repository snapshot")?;
            let observation = cockpit_repository::observe(&snapshot.root, &snapshot)
                .context("observe repository")?;
            let (evolution, profile_update_proposal) =
                std::fs::read(snapshot.root.join(".ai/project.json"))
                    .ok()
                    .and_then(|bytes| {
                        serde_json::from_slice::<cockpit_repository::AttachedProfile>(&bytes)
                            .ok()
                            .map(|profile| cockpit_protocol::ProjectProfile {
                                profile_version: profile.profile_version,
                                repository_id: profile.repository_id,
                                tests: profile.tests,
                                build_systems: profile.build_systems,
                            })
                    })
                    .map(|profile| {
                        let evolution = cockpit_repository::classify_evolution(
                            &profile,
                            &observation,
                            &snapshot,
                        );
                        let proposal =
                            cockpit_repository::profile_update_proposal(&profile, &evolution);
                        (evolution, proposal)
                    })
                    .unwrap_or_default();
            let mut output = serde_json::to_value(observation)?;
            output["evolution"] = serde_json::to_value(evolution)?;
            output["profileUpdateProposal"] = serde_json::to_value(profile_update_proposal)?;
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        CommandKind::IsolationManifest { .. } => {
            unreachable!("handled before runtime identity load")
        }
        CommandKind::GatePlan { .. } => {
            unreachable!("handled before runtime identity load")
        }
        CommandKind::ImpactPlan { .. } => {
            unreachable!("handled before runtime identity load")
        }
        CommandKind::LocalGates { .. } => {
            unreachable!("handled before runtime identity load")
        }
        CommandKind::ReleasePlan { .. } => {
            unreachable!("handled before runtime identity load")
        }
        CommandKind::Attach {
            repo,
            development_base,
            list_development_bases,
            non_interactive,
        } => {
            repository_setup::attach(
                &repo,
                development_base.as_deref(),
                list_development_bases,
                non_interactive,
            )?;
        }
        CommandKind::Status { repo, json: _ } => {
            let repository_status =
                cockpit_repository::status_with_runtime(&repo, Some(&runtime_context))
                    .context("read repository status")?;
            let compatibility = cockpit_repository::compatibility_report(&repo, &runtime_context)
                .context("read repository compatibility")?;
            let mut output = serde_json::to_value(repository_status)?;
            output["compatibility"] = serde_json::to_value(compatibility)?;
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        CommandKind::Compatibility { repo } => {
            let compatibility = cockpit_repository::compatibility_report(&repo, &runtime_context)
                .context("read repository compatibility")?;
            println!("{}", serde_json::to_string_pretty(&compatibility)?);
        }
        CommandKind::Migrate { command } => match command {
            MigrateCommand::Plan { repo } => {
                let plan =
                    cockpit_repository::migration_plan_with_runtime(&repo, Some(&runtime_context))
                        .context("plan repository migration")?;
                println!("{}", serde_json::to_string_pretty(&plan)?);
            }
            MigrateCommand::Apply { repo, approved } => {
                if !approved {
                    anyhow::bail!(
                        "migration changes repository state; rerun with --approved after reviewing migrate plan"
                    )
                }
                let receipt = cockpit_repository::apply_migration(&repo, &runtime_context)
                    .context("apply repository migration")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
        },
        CommandKind::Start {
            repo,
            id,
            intent,
            goal,
            scope,
            out_of_scope,
            risk,
            authority,
            acceptance,
            required_evidence,
            verification,
            scenario_coverage,
            development_review,
            task_authorization,
            prepare,
            source,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let options = WorkItemStartOptions {
                task_authorization: task_authorization
                    .map(|path| -> anyhow::Result<_> {
                        Ok(serde_json::from_slice(&fs::read(&path)?)?)
                    })
                    .transpose()?,
                out_of_scope,
                risk,
                authority,
                acceptance_criteria: acceptance,
                required_evidence_classes: required_evidence,
                verification_commands: verification,
                development_review: development_review
                    .map(|path| -> anyhow::Result<_> {
                        Ok(serde_json::from_slice(
                            &std::fs::read(&path).with_context(|| {
                                format!("read development review policy {}", path.display())
                            })?,
                        )?)
                    })
                    .transpose()?,
                scenario_coverage: scenario_coverage
                    .map(|path| -> anyhow::Result<_> {
                        Ok(serde_json::from_slice(
                            &std::fs::read(&path).with_context(|| {
                                format!("read initial scenario plan {}", path.display())
                            })?,
                        )?)
                    })
                    .transpose()?
                    .unwrap_or_default(),
            };
            let report = cockpit_repository::start_work_item_with_preparation(
                &repo,
                &cockpit_repository::WorkItemStartDeclaration {
                    work_item_id: &id,
                    intent: &intent,
                    goal: &goal,
                    scope: &scope,
                    options: &options,
                    sources: &source,
                    prepare,
                },
                &runtime_context,
            )
            .context("start work item with complete declaration")?;
            let mut output = if prepare {
                report.clone()
            } else {
                report["start"].clone()
            };
            if !prepare && !source.is_empty() {
                output["sourceAmendment"] = report["sourceAmendment"].clone();
            }
            println!("{}", serde_json::to_string_pretty(&output)?);
        }
        CommandKind::Checkpoint { repo, id } => {
            require_compatible(&repo, &runtime_context)?;
            let receipt = cockpit_repository::checkpoint_work_item_with_caller(
                &repo,
                &id,
                &runtime_context,
                task_caller.as_ref(),
            )
            .context("checkpoint work item")?;
            println!("{}", serde_json::to_string_pretty(&receipt)?);
        }
        CommandKind::Finish {
            repo,
            id,
            json,
            language,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let receipt = match cockpit_repository::finish_work_item_with_caller(
                &repo,
                &id,
                &runtime_context,
                task_caller.as_ref(),
            ) {
                Ok(receipt) => receipt,
                Err(error) => {
                    if !json {
                        emit_blocked_lifecycle_handoff(
                            &repo,
                            &id,
                            &runtime_context,
                            language.as_deref(),
                        );
                    }
                    return Err(error).context("finish work item; recheck the same Work Item with work-item status --repo <REPO> --id <ID> --json and follow its admitted action");
                }
            };
            print_lifecycle_result(
                &repo,
                &id,
                &receipt,
                &runtime_context,
                json,
                false,
                language.as_deref(),
            )?;
        }
        CommandKind::Archive {
            repo,
            id,
            json,
            language,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let receipt = cockpit_repository::archive_work_item_with_caller(
                &repo,
                &id,
                &runtime_context,
                task_caller.as_ref(),
            )
            .context("archive work item")?;
            print_lifecycle_result(
                &repo,
                &id,
                &receipt,
                &runtime_context,
                json,
                true,
                language.as_deref(),
            )?;
        }
        CommandKind::ArchiveHistorical {
            repo,
            id,
            json,
            language,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let receipt = archive_historical_work_item_with_runtime(&repo, &id, &runtime_context)
                .context("archive historical Work Item")?;
            print_lifecycle_result(
                &repo,
                &id,
                &receipt,
                &runtime_context,
                json,
                true,
                language.as_deref(),
            )?;
        }
        CommandKind::Close {
            repo,
            id,
            human_decision,
            actor,
            authority_source,
            reason,
            evidence_ref,
            policy_ref,
            decided_at,
            resume_condition,
            json,
            language,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let receipt = if actor.is_some()
                || authority_source.is_some()
                || reason.is_some()
                || !evidence_ref.is_empty()
                || !policy_ref.is_empty()
                || decided_at.is_some()
                || resume_condition.is_some()
            {
                let decision = HumanDecision {
                    decision: human_decision,
                    actor: actor.ok_or_else(|| {
                        anyhow::anyhow!("--actor is required with structured close fields")
                    })?,
                    authority_source: authority_source.ok_or_else(|| {
                        anyhow::anyhow!(
                            "--authority-source is required with structured close fields"
                        )
                    })?,
                    reason: reason.ok_or_else(|| {
                        anyhow::anyhow!("--reason is required with structured close fields")
                    })?,
                    evidence_refs: evidence_ref,
                    policy_refs: policy_ref,
                    decided_at: decided_at.ok_or_else(|| {
                        anyhow::anyhow!("--decided-at is required with structured close fields")
                    })?,
                    resume_condition,
                };
                close_work_item_with_structured_decision_and_runtime(
                    &repo,
                    &id,
                    &decision,
                    &runtime_context,
                )
                .context("close work item with structured decision")?
            } else {
                close_work_item_with_decision_and_runtime(
                    &repo,
                    &id,
                    &human_decision,
                    &runtime_context,
                )
                .context("close work item")?
            };
            print_lifecycle_result(
                &repo,
                &id,
                &receipt,
                &runtime_context,
                json,
                false,
                language.as_deref(),
            )?;
        }
        command @ CommandKind::Verify { .. } => {
            run_verification_command(command, runtime_context, task_caller)?;
        }
        CommandKind::Gate {
            repo,
            contract,
            stage,
            runner,
            base_revision,
            report,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let stage = match stage.as_str() {
                "pull_request" => VerificationStage::PullRequest,
                other => VerificationStage::parse(other).map_err(|error| anyhow::anyhow!(error))?,
            };
            let quality = cockpit_repository::evaluate_contract_quality_gate(
                &repo,
                &contract,
                stage,
                &runner,
                base_revision.as_deref(),
                &runtime_context,
            )
            .context("evaluate read-only Contract quality gate")?;
            let serialized = serde_json::to_string_pretty(&quality)?;
            if let Some(report) = report {
                let report = if report.is_absolute() {
                    report
                } else {
                    repo.join(report)
                };
                if report
                    .components()
                    .any(|component| component == std::path::Component::Normal(".ai".as_ref()))
                {
                    anyhow::bail!("CI gate report must not be written under .ai");
                }
                if let Some(parent) = report.parent() {
                    std::fs::create_dir_all(parent).context("create CI gate report parent")?;
                }
                std::fs::write(&report, format!("{serialized}\n"))
                    .context("write CI gate report")?;
            }
            println!("{serialized}");
            if quality.state != "passed" {
                anyhow::bail!(
                    "read-only Contract quality gate is {} (decisionState={})",
                    quality.state,
                    quality.decision_state
                );
            }
        }
        CommandKind::GateReport {
            repo,
            report,
            route_receipt,
        } => {
            require_compatible(&repo, &runtime_context)?;
            let (report, digest) =
                cockpit_repository::validate_contract_quality_gate_report_with_digest(
                    &repo,
                    &report,
                    &route_receipt,
                )
                .context("validate Contract quality-gate report")?;
            if std::env::var("AI_COCKPIT_RETURN_CONTRACT_GATE_REPORT_DIGEST").as_deref() == Ok("1")
            {
                println!(
                    "{}",
                    serde_json::to_string_pretty(
                        &json!({"report": report, "reportFileDigest": digest})
                    )?
                );
            } else {
                println!("{}", serde_json::to_string_pretty(&report)?);
            }
        }
        CommandKind::Evidence { command } => match command {
            EvidenceCommand::Bundle {
                command:
                    PortableEvidenceCommand::Plan {
                        repo,
                        input,
                        work_item,
                    },
            } => {
                require_compatible(&repo, &runtime_context)?;
                let plan = cockpit_repository::plan_portable_evidence(
                    &repo,
                    work_item.as_deref(),
                    &input,
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("inspect portable evidence without execution or writes")?;
                println!("{}", serde_json::to_string_pretty(&plan)?);
            }
            EvidenceCommand::Import {
                repo,
                work_item,
                metadata,
                raw,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let evidence: DelegatedEvidence = serde_json::from_slice(
                    &std::fs::read(&metadata).context("read delegated evidence metadata")?,
                )
                .context("parse delegated evidence metadata")?;
                let raw_bytes = std::fs::read(&raw).context("read delegated raw evidence")?;
                let receipt = cockpit_repository::import_delegated_evidence(
                    &repo,
                    &work_item,
                    &evidence,
                    &raw_bytes,
                    &runtime_context,
                )
                .context("import delegated evidence")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            EvidenceCommand::Observe {
                repo,
                work_item,
                metadata,
                raw,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let evidence: DelegatedEvidence = serde_json::from_slice(
                    &std::fs::read(&metadata).context("read delegated evidence metadata")?,
                )
                .context("parse delegated evidence metadata")?;
                let raw_bytes = std::fs::read(&raw).context("read delegated raw evidence")?;
                let observation = cockpit_repository::import_delegated_evidence_observation(
                    &repo,
                    &work_item,
                    &evidence,
                    &raw_bytes,
                    &runtime_context,
                )
                .context("record delegated evidence observation")?;
                println!("{}", serde_json::to_string_pretty(&observation)?);
            }
            EvidenceCommand::List { repo, work_item } => {
                require_compatible(&repo, &runtime_context)?;
                let receipts = cockpit_repository::list_delegated_evidence(&repo, &work_item)
                    .context("list delegated evidence")?;
                println!("{}", serde_json::to_string_pretty(&receipts)?);
            }
            EvidenceCommand::ListObservations { repo, work_item } => {
                require_compatible(&repo, &runtime_context)?;
                let observations =
                    cockpit_repository::list_delegated_evidence_observations(&repo, &work_item)
                        .context("list delegated evidence observations")?;
                println!("{}", serde_json::to_string_pretty(&observations)?);
            }
            EvidenceCommand::Policy {
                repo,
                work_item,
                classification,
                persistence,
                retention_days,
                expires_at,
                disposal_action,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let retention = EvidenceRetention {
                    classification: parse_classification(&classification)?,
                    persistence: parse_persistence(&persistence)?,
                    retention_days,
                    expires_at,
                    disposal_action,
                };
                let policy = cockpit_repository::set_evidence_retention_policy(
                    &repo,
                    &work_item,
                    retention,
                    &runtime_context,
                )
                .context("set evidence retention policy")?;
                println!("{}", serde_json::to_string_pretty(&policy)?);
            }
            EvidenceCommand::PurgePlan {
                repo,
                now_epoch_seconds,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let now_epoch_seconds = now_epoch_seconds.unwrap_or_else(|| {
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|duration| duration.as_secs())
                        .unwrap_or_default()
                });
                let plan = cockpit_repository::evidence_purge_plan(&repo, now_epoch_seconds)
                    .context("create deterministic evidence purge plan")?;
                println!("{}", serde_json::to_string_pretty(&plan)?);
            }
        },
        CommandKind::Audit { command } => match command {
            AuditCommand::CognitiveBenefit {
                repo,
                binary,
                check,
            } => cognitive_benefit::run(&repo, binary.as_deref(), check)?,
            AuditCommand::Query { repo, filters } => {
                require_compatible(&repo, &runtime_context)?;
                let page = cockpit_repository::query_audit_events(
                    &repo,
                    &runtime_context,
                    &filters.into(),
                )
                .context("query audit events")?;
                println!("{}", serde_json::to_string_pretty(&page)?);
            }
            AuditCommand::Export {
                repo,
                output,
                filters,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let filters: cockpit_protocol::AuditQueryFilters = filters.into();
                let bytes = if filters == cockpit_protocol::AuditQueryFilters::default() {
                    serde_json::to_vec_pretty(
                        &cockpit_repository::export_audit_events(&repo, &runtime_context)
                            .context("export audit events")?,
                    )?
                } else {
                    serde_json::to_vec_pretty(
                        &cockpit_repository::export_audit_events_filtered(
                            &repo,
                            &runtime_context,
                            &filters,
                        )
                        .context("export filtered audit events")?,
                    )?
                };
                if let Some(output) = output {
                    if let Some(parent) = output.parent() {
                        std::fs::create_dir_all(parent).context("create audit export parent")?;
                    }
                    match std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(&output)
                    {
                        Ok(mut file) => {
                            use std::io::Write;
                            file.write_all(&bytes).context("write audit export")?;
                        }
                        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                            let existing =
                                std::fs::read(&output).context("read existing audit export")?;
                            let same_page = serde_json::from_slice::<
                                cockpit_protocol::AuditQueryPage,
                            >(&existing)
                            .ok()
                            .zip(
                                serde_json::from_slice::<cockpit_protocol::AuditQueryPage>(&bytes)
                                    .ok(),
                            )
                            .is_some_and(|(mut old, current)| {
                                old.as_of = current.as_of.clone();
                                old == current
                            });
                            if existing != bytes && !same_page {
                                anyhow::bail!(
                                    "audit export target already exists with different bytes"
                                )
                            }
                        }
                        Err(error) => return Err(error).context("create audit export"),
                    }
                }
                println!("{}", String::from_utf8(bytes)?);
            }
        },
        CommandKind::WorkItem { command } => match command {
            WorkItemCommand::New { repo, id, mode } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt =
                    scaffold_work_item(&repo, &id, &mode).context("create Work Item scaffold")?;
                println!("Work Item scaffold created.");
                println!("\nKnown facts:");
                println!(
                    "  repositoryId              resolved\n  baseRevision              resolved\n  projectProfileDigest      resolved\n  repositorySnapshotDigest resolved"
                );
                println!("\nHuman input required:");
                for field in &receipt.human_input_required {
                    println!("  {field}");
                }
                if let Some(advisory) = receipt.start_advisory.as_ref() {
                    println!("\nStart cleanup advisory: {}", advisory.classification);
                    for warning in &advisory.warnings {
                        println!("  warning: {warning}");
                    }
                    for conflict in &advisory.conflicts {
                        println!("  conflict: {conflict}");
                    }
                    for branch in &advisory.remote_branches {
                        println!("  remote branch: {} ({})", branch.name, branch.head);
                    }
                    for unknown in &advisory.unknowns {
                        println!("  unknown: {unknown}");
                    }
                    println!("\nNext actions:");
                    for action in &advisory.next_actions {
                        println!("  {action}");
                    }
                }
                println!("\nState: {}", receipt.state);
                println!("\n{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::ActivationRecovery { command } => match command {
                WorkItemActivationRecoveryCommand::Plan { repo, id } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request =
                        cockpit_repository::plan_activation_recovery(&repo, &id, &runtime_context)
                            .context("plan activation present-baseline recovery")?;
                    eprintln!(
                        "{}",
                        cockpit_repository::render_activation_recovery_prompt(
                            &request,
                            output_language(None),
                        )
                    );
                    println!("{}", serde_json::to_string_pretty(&request)?);
                }
                WorkItemActivationRecoveryCommand::Record { repo, id, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let input =
                        serde_json::from_slice(&fs::read(&input).with_context(|| {
                            format!("read recovery decision {}", input.display())
                        })?)
                        .context("decode strict activation recovery decision")?;
                    let record = cockpit_repository::record_activation_recovery_from_input(
                        &repo,
                        &id,
                        input,
                        &runtime_context,
                    )
                    .context("record activation present-baseline recovery")?;
                    println!("{}", serde_json::to_string_pretty(&record)?);
                }
            },
            WorkItemCommand::RevalidateAmendment { repo, id, reason } => {
                require_compatible(&repo, &runtime_context)?;
                let mut record =
                    cockpit_repository::revalidate_contract_amendment(&repo, &id, &reason)
                        .context("revalidate amended Contract")?;
                record["nextAction"] =
                    next_admitted_work_item_action(&repo, &id, &runtime_context)?;
                println!("{}", serde_json::to_string_pretty(&record)?);
            }
            WorkItemCommand::Amend {
                repo,
                id,
                input,
                reason,
                request,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let mut record = match (input, reason, request) {
                    (Some(input), Some(reason), None) => {
                        let input: serde_json::Value = serde_json::from_slice(
                            &std::fs::read(&input).context("read Contract amendment input")?,
                        )
                        .context("parse Contract amendment input")?;
                        cockpit_repository::amend_work_item_contract_with_runtime(
                            &repo,
                            &id,
                            &input,
                            &reason,
                            &runtime_context,
                        )
                        .context("apply legacy additive Contract amendment")?
                    }
                    (None, None, Some(request)) => {
                        let request: cockpit_protocol::ContractAmendmentRequest =
                            read_json_file(&request, "typed Contract amendment request")?;
                        serde_json::to_value(
                            cockpit_repository::apply_work_item_contract_amendment(
                                &repo,
                                &id,
                                &request,
                                &runtime_context,
                            )
                            .context("apply typed Contract amendment")?,
                        )?
                    }
                    _ => anyhow::bail!(
                        "select exactly one amendment form: --request, or both --input and --reason"
                    ),
                };
                record["nextAction"] =
                    next_admitted_work_item_action(&repo, &id, &runtime_context)?;
                println!("{}", serde_json::to_string_pretty(&record)?);
            }
            WorkItemCommand::Amendments { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let history = cockpit_repository::read_work_item_contract_amendments(&repo, &id)
                    .context("read Contract amendment history")?;
                println!("{}", serde_json::to_string_pretty(&history)?);
            }
            WorkItemCommand::RevalidateArchived {
                repo,
                id,
                successor,
                reason,
                actor,
                authority_source,
                resume_condition,
                evidence_ref,
                policy_ref,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let request = cockpit_repository::ArchivedContractRevalidationRequest {
                    successor_work_item_id: successor,
                    reason,
                    actor,
                    authority_source,
                    resume_condition,
                    evidence_refs: evidence_ref,
                    policy_refs: policy_ref,
                };
                let record = cockpit_repository::revalidate_archived_work_item_with_runtime(
                    &repo,
                    &id,
                    &request,
                    &runtime_context,
                )
                .context("record archived Contract revalidation")?;
                println!("{}", serde_json::to_string_pretty(&record)?);
            }
            WorkItemCommand::Approach { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let approach = cockpit_repository::implementation_approach(&repo, &id)
                    .context("derive implementation approach")?;
                println!("{}", serde_json::to_string_pretty(&approach)?);
            }
            WorkItemCommand::Outcome { repo, query } => {
                require_compatible(&repo, &runtime_context)?;
                if query.delivery && query.display_timezone.is_some() {
                    anyhow::bail!("displayTimezone is unavailable for immutable archive delivery");
                }
                let language = query.language.map(|language| language.as_str().to_owned());
                if query.delivery {
                    let prepared = prepare_archive_outcome_delivery(
                        &repo,
                        &query.id,
                        &runtime_context,
                        output_language(language.as_deref()),
                    )
                    .context("prepare archived Outcome delivery")?;
                    let result = cockpit_agent::deliver_prepared_outcome(
                        cockpit_agent::OutcomeDeliveryApplicationRequest {
                            repository: &repo,
                            work_item_id: &query.id,
                            delivery: prepared,
                            supplied_progress: None,
                        },
                    )
                    .map_err(|error| anyhow::anyhow!(error))?;
                    let collaboration = cockpit_repository::collaboration_outcome_projection(
                        &repo,
                        &query.id,
                        &runtime_context,
                    );
                    let mut output = serde_json::to_value(&result.delivery)?;
                    output["collaboration"] = serde_json::to_value(&collaboration)?;
                    output["assistantMessageEvents"] = serde_json::to_value(
                        cockpit_agent::assistant_message_events(&result.delivery),
                    )?;
                    output["deliveryReport"] = result.delivery_report_json()?;
                    output["hostDeliveryMode"] = json!(result.host_delivery_mode);
                    output["hostDisplayConfirmation"] = json!(result.host_display_confirmation);
                    if let Some(count) = result.returned_segment_events {
                        output["returnedSegmentEvents"] = json!(count);
                    }
                    if query.json {
                        println!("{}", serde_json::to_string_pretty(&output)?);
                    } else {
                        println!("{}", result.handoff);
                    }
                } else {
                    let language = output_language(language.as_deref());
                    let snapshot = cockpit_repository::read_work_item_outcome(
                        &repo,
                        &query.id,
                        &runtime_context,
                        language,
                        outcome_repository_view(query.view.as_str()),
                        query.display_timezone.as_deref(),
                    )
                    .context("read Work Item outcome")?;
                    if query.json {
                        let mut output = serde_json::to_value(&snapshot.input.outcome)?;
                        output["collaboration"] = serde_json::to_value(&snapshot.collaboration)?;
                        if let Some(zone) = query.display_timezone.as_deref() {
                            output["humanHandoff"] = snapshot.human_handoff.into();
                            output["displayTimezone"] = zone.into();
                        }
                        println!("{}", serde_json::to_string_pretty(&output)?);
                    } else {
                        println!(
                            "{}\n{}",
                            snapshot.human_handoff,
                            cockpit_repository::render_collaboration_outcome(
                                &snapshot.collaboration,
                                language
                            )
                        );
                    }
                }
            }
            WorkItemCommand::Usage { command } => match command {
                WorkItemUsageCommand::Import { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::UsageImportRequest = serde_json::from_slice(
                        &std::fs::read(&input)
                            .with_context(|| format!("read usage import {}", input.display()))?,
                    )
                    .context("parse strict UsageImportRequest")?;
                    let receipt = cockpit_repository::import_work_item_usage(
                        &repo,
                        &request,
                        &runtime_context,
                    )?;
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                }
                WorkItemUsageCommand::Record { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::UsageRecordRequest = serde_json::from_slice(
                        &std::fs::read(&input).context("read usage request")?,
                    )
                    .context("parse strict UsageRecordRequest")?;
                    let receipt = cockpit_repository::record_work_item_usage(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("record Work Item usage")?;
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                }
            },
            WorkItemCommand::MaterialReview { command } => match command {
                WorkItemMaterialReviewCommand::Plan { repo, id } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request = cockpit_repository::plan_work_item_material_review(&repo, &id)
                        .context("plan Work Item material review")?;
                    println!("{}", serde_json::to_string_pretty(&request)?);
                }
                WorkItemMaterialReviewCommand::Record { repo, id, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::MaterialInspectionReviewDecisionInput =
                        serde_json::from_slice(
                            &fs::read(&input).context("read material review decision input")?,
                        )
                        .context("parse strict MaterialInspectionReviewDecisionInput")?;
                    let receipt = cockpit_repository::record_work_item_material_review_with_caller(
                        &repo,
                        &id,
                        &request,
                        &runtime_context,
                        task_caller.as_ref(),
                    )
                    .context("record Work Item material review decision")?;
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                }
            },
            WorkItemCommand::AuthorizationManifest { command } => match command {
                WorkItemAuthorizationManifestCommand::Plan { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::TaskAuthorizationBatchRequest =
                        read_json_file(&input, "authorization batch request")?;
                    request
                        .validate()
                        .map_err(anyhow::Error::msg)
                        .context("validate authorization batch request")?;
                    let manifest = cockpit_repository::prepare_task_authorization_batch_manifest(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("prepare read-only authorization batch manifest")?;
                    println!("{}", serde_json::to_string_pretty(&manifest)?);
                }
                WorkItemAuthorizationManifestCommand::Review {
                    repo,
                    manifest,
                    review,
                } => {
                    require_compatible(&repo, &runtime_context)?;
                    let manifest: cockpit_protocol::TaskAuthorizationBatchManifest =
                        read_json_file(&manifest, "authorization batch manifest")?;
                    manifest
                        .validate()
                        .map_err(anyhow::Error::msg)
                        .context("validate authorization batch manifest")?;
                    let review: cockpit_protocol::TaskAuthorizationBatchReview =
                        read_json_file(&review, "authorization batch review")?;
                    let receipt = cockpit_repository::record_task_authorization_batch_review(
                        &repo,
                        &manifest,
                        &review,
                        &runtime_context,
                    )
                    .context("record exact authorization batch review")?;
                    println!("{}", serde_json::to_string_pretty(&receipt)?);
                }
                WorkItemAuthorizationManifestCommand::Start { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::TaskAuthorizationBatchStartRequest =
                        read_json_file(&input, "authorization batch start request")?;
                    let event = cockpit_repository::reserve_task_authorization_batch_start(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("reserve authorization batch member start")?;
                    println!("{}", serde_json::to_string_pretty(&event)?);
                }
                WorkItemAuthorizationManifestCommand::Check { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::TaskAuthorizationBatchCheckRequest =
                        read_json_file(&input, "authorization batch check request")?;
                    let event = cockpit_repository::reserve_task_authorization_batch_check_attempt(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("reserve authorization batch check attempt")?;
                    println!("{}", serde_json::to_string_pretty(&event)?);
                }
                WorkItemAuthorizationManifestCommand::Outcome { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::TaskAuthorizationBatchOutcomeRequest =
                        read_json_file(&input, "authorization batch outcome request")?;
                    let event = cockpit_repository::record_task_authorization_batch_check_outcome(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("record authorization batch check outcome")?;
                    println!("{}", serde_json::to_string_pretty(&event)?);
                }
                WorkItemAuthorizationManifestCommand::Inspect { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::TaskAuthorizationBatchInspectionRequest =
                        read_json_file(&input, "authorization batch inspection request")?;
                    let event = cockpit_repository::inspect_task_authorization_batch_check_outcome(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("inspect authorization batch check outcome")?;
                    println!("{}", serde_json::to_string_pretty(&event)?);
                }
                WorkItemAuthorizationManifestCommand::Terminate { repo, input } => {
                    require_compatible(&repo, &runtime_context)?;
                    let request: cockpit_protocol::TaskAuthorizationBatchTerminationRequest =
                        read_json_file(&input, "authorization batch termination request")?;
                    let event = cockpit_repository::terminate_task_authorization_batch_member(
                        &repo,
                        &request,
                        &runtime_context,
                    )
                    .context("terminate authorization batch member")?;
                    println!("{}", serde_json::to_string_pretty(&event)?);
                }
                WorkItemAuthorizationManifestCommand::Ledger {
                    repo,
                    manifest_digest,
                    work_item_id,
                } => {
                    require_compatible(&repo, &runtime_context)?;
                    let manifest_digest: cockpit_core::Digest =
                        serde_json::from_value(json!(manifest_digest))
                            .context("parse authorization batch manifest digest")?;
                    let ledger = cockpit_repository::inspect_task_authorization_batch_member(
                        &repo,
                        &manifest_digest,
                        &work_item_id,
                        &runtime_context,
                    )
                    .context("inspect authorization batch member ledger")?;
                    println!("{}", serde_json::to_string_pretty(&ledger)?);
                }
            },
            WorkItemCommand::ReconcileArtifacts { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt = cockpit_repository::reconcile_active_artifacts(&repo, &id)
                    .context("reconcile active Work Item artifacts")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::FinalizePlan { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let bytes = std::fs::read(&input).context("read resource finalization context")?;
                let context: cockpit_protocol::ResourceFinalizationContext =
                    serde_json::from_slice(&bytes)
                        .context("parse resource finalization context")?;
                let plan = cockpit_repository::plan_resource_finalization_with_caller(
                    &repo,
                    &id,
                    &context,
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("plan resource finalization")?;
                println!("{}", serde_json::to_string_pretty(&plan)?);
            }
            WorkItemCommand::Finalize { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt =
                    cockpit_repository::record_resource_finalization_with_gitlab_observer(
                        &repo,
                        &id,
                        &input,
                        &runtime_context,
                        task_caller.as_ref(),
                        finalization,
                    )
                    .context("record resource finalization")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::FinalizeVerify { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let result = cockpit_repository::verify_resource_finalization_with_caller(
                    &repo,
                    &id,
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("verify resource finalization")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::OrdinaryCleanup { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let result = serde_json::to_value(
                    cockpit_repository::record_ordinary_cleanup_with_caller(
                        &repo,
                        &id,
                        &runtime_context,
                        task_caller.as_ref(),
                    )
                    .context("record ordinary cleanup")?,
                )?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::ProcessCleanup { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let report = cockpit_repository::work_item_process_cleanup_with_caller(
                    &repo,
                    &id,
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("request Work Item process cleanup")?;
                println!("{}", serde_json::to_string_pretty(&report)?);
            }
            WorkItemCommand::FinalizeRecovery { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let result =
                    cockpit_repository::record_historical_finalization_recovery_with_caller(
                        &repo,
                        &id,
                        &input,
                        &runtime_context,
                        task_caller.as_ref(),
                    )
                    .context("record historical finalization recovery")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::FinalizeRecoveryPlan {
                repo,
                id,
                merge_commit,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let result = cockpit_repository::historical_finalization_recovery_plan(
                    &repo,
                    &id,
                    &runtime_context,
                    merge_commit.as_deref(),
                )
                .context("plan historical finalization recovery")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::LegacyCloseoutSourcePlan {
                repo,
                source_repo,
                id,
                input,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let value = cockpit_repository::read_legacy_closeout_source_input(&input)
                    .context("read bounded legacy source request")?;
                let request: cockpit_protocol::LegacyCloseoutSourceRequest =
                    serde_json::from_value(value).context("parse strict legacy source request")?;
                let result = cockpit_repository::plan_legacy_closeout_source(
                    &repo,
                    source_repo.as_deref(),
                    &id,
                    &request,
                    &runtime_context,
                )
                .context("plan legacy closeout source")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::LegacyCloseoutSourceRecord { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let value = cockpit_repository::read_legacy_closeout_source_input(&input)
                    .context("read bounded original legacy source plan")?;
                let plan: cockpit_protocol::LegacyCloseoutSourcePlan =
                    serde_json::from_value(value).context("parse strict legacy source plan")?;
                let result = cockpit_repository::record_legacy_closeout_source(
                    &repo,
                    &id,
                    &plan,
                    &runtime_context,
                )
                .context("record legacy closeout source")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::CloseoutRecoveryPlan {
                repo,
                source_repo,
                id,
            } => {
                require_compatible(&repo, &runtime_context)?;
                require_compatible(&source_repo, &runtime_context)?;
                let result = cockpit_repository::plan_cross_checkout_closeout_recovery(
                    &repo,
                    &source_repo,
                    &id,
                    &runtime_context,
                )
                .context("plan cross-checkout Work Item closeout recovery")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::CloseoutRecover {
                repo,
                source_repo,
                id,
            } => {
                require_compatible(&repo, &runtime_context)?;
                require_compatible(&source_repo, &runtime_context)?;
                let result = cockpit_repository::recover_cross_checkout_closeout(
                    &repo,
                    &source_repo,
                    &id,
                    &runtime_context,
                )
                .context("recover cross-checkout Work Item closeout")?;
                println!("{}", serde_json::to_string_pretty(&result)?);
            }
            WorkItemCommand::Status {
                repo,
                id,
                all,
                json,
                authorization_request,
            } => {
                require_compatible(&repo, &runtime_context)?;
                if all {
                    let index = cockpit_repository::work_item_status_index_with_runtime(
                        &repo,
                        &runtime_context,
                    )
                    .context("read all Work Item statuses")?;
                    if json {
                        println!("{}", serde_json::to_string_pretty(&index)?);
                    } else {
                        println!("Status: all Work Items");
                        println!("Repository: {}", index.repository_id);
                        println!("Snapshot: {}", index.snapshot_digest);
                        println!("Index digest: {}", index.index_digest);
                        println!("Items: {}", index.items.len());
                        println!(
                            "Counts: green={}, yellow={}, red={}, unknown={}",
                            index.counts["green"],
                            index.counts["yellow"],
                            index.counts["red"],
                            index.counts["unknown"]
                        );
                    }
                    return Ok(());
                }
                let id = id.context("--id is required unless --all is present")?;
                let snapshot = cockpit_repository::work_item_status_snapshot_with_runtime(
                    &repo,
                    &id,
                    &runtime_context,
                )
                .context("read Work Item status")?;
                let closeout =
                    cockpit_repository::superseded_review::visible_superseded_review_plan(
                        &repo, &id,
                    )?;
                let mut status = serde_json::to_value(&snapshot)?;
                if let Some(plan) = &closeout {
                    status["supersededReviewCloseout"] = serde_json::to_value(plan)?;
                }
                if let Some(path) = authorization_request {
                    let request: cockpit_protocol::TaskAuthorizationRequest =
                        read_json_file(&path, "task authorization request")?;
                    let assessment = cockpit_repository::assess_task_authorization(
                        &repo,
                        &id,
                        &request,
                        &runtime_context,
                    )?;
                    println!(
                        "{}",
                        serde_json::to_string_pretty(
                            &json!({"status":status, "authorizationAssessment":assessment})
                        )?
                    );
                    return Ok(());
                }
                if json {
                    println!("{}", serde_json::to_string_pretty(&status)?);
                } else {
                    if closeout.is_some() {
                        println!(
                            "Hosted review closeout: work-item superseded-review-plan --id {}",
                            id
                        );
                    }
                    let language = output_language(None);
                    let (label, phase, governance, activity, unknowns, next) = match language {
                        "zh" => ("状态", "生命周期", "治理", "活动健康", "未知项", "下一步"),
                        "ja" => (
                            "Status",
                            "Lifecycle",
                            "Governance",
                            "Activity health",
                            "不明点",
                            "次のアクション",
                        ),
                        _ => (
                            "Status",
                            "Lifecycle",
                            "Governance",
                            "Activity health",
                            "Unknowns",
                            "Next action",
                        ),
                    };
                    println!("{label}: {}", snapshot.work_item_id);
                    println!("{phase}: {}", snapshot.lifecycle_phase);
                    println!("{governance}: {}", snapshot.governance_state);
                    println!("{activity}: {}", snapshot.activity_health);
                    println!(
                        "{unknowns}: {}",
                        if snapshot.unknowns.is_empty() {
                            "None".into()
                        } else {
                            snapshot.unknowns.join(", ")
                        }
                    );
                    println!(
                        "{next}: read `work-item outcome --repo <path> --id {}`",
                        snapshot.work_item_id
                    );
                }
            }
            WorkItemCommand::Inspect { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let compatibility = cockpit_repository::work_item_compatibility(&repo, &id)
                    .context("inspect Work Item compatibility")?;
                let approach = cockpit_repository::implementation_approach_read_only(&repo, &id)
                    .context("derive Work Item implementation approach")?;
                let parallel_slots = cockpit_repository::list_parallel_slots(&repo)
                    .context("inspect repository-local parallel slots")?;
                let output = json!({
                    "repositoryId": compatibility.repository_id,
                    "workItemId": id,
                    "compatibility": compatibility,
                    "implementationApproach": approach,
                    "parallelSlots": parallel_slots,
                });
                println!("{}", serde_json::to_string_pretty(&output)?);
            }
            WorkItemCommand::Declare {
                repo,
                id,
                depends_on,
                conflicts_with,
                parallelizable,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let intelligence = cockpit_repository::set_work_item_intelligence(
                    &repo,
                    &id,
                    depends_on,
                    conflicts_with,
                    parallelizable,
                )
                .context("declare Work Item intelligence")?;
                println!("{}", serde_json::to_string_pretty(&intelligence)?);
            }
            WorkItemCommand::Validate { repo, id, json } => {
                require_compatible(&repo, &runtime_context)?;
                let report =
                    cockpit_repository::validate_work_item_governance_controls_with_runtime(
                        &repo,
                        &id,
                        &runtime_context,
                    )
                    .context("validate Work Item Contract/Summary controls")?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    println!("Governance controls: {}", report.state);
                    println!("  scenario coverage: {}", report.scenario_coverage);
                    println!("  acceptance evidence: {}", report.acceptance_evidence);
                    println!("  intent alignment: {}", report.intent_alignment);
                    println!("  final dimensions: {}", report.final_dimensions);
                    if !report.unknowns.is_empty() {
                        println!("  unknowns: {}", report.unknowns.join(", "));
                    }
                    for item in report.findings {
                        println!("  [{}] {}: {}", item.severity, item.code, item.message);
                    }
                }
            }
            WorkItemCommand::Controls { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let controls: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(&input).context("read governance controls input")?,
                )
                .context("parse governance controls input")?;
                let summary = cockpit_repository::record_work_item_governance_controls_with_caller(
                    &repo,
                    &id,
                    &controls,
                    &runtime_context,
                    task_caller.as_ref(),
                )
                .context("record Work Item governance controls")?;
                println!("{}", serde_json::to_string_pretty(&summary)?);
            }
            WorkItemCommand::Retire { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let request: cockpit_protocol::ActiveWorkItemRetirementRequest =
                    serde_json::from_slice(
                        &std::fs::read(&input).context("read Work Item retirement input")?,
                    )
                    .context("parse Work Item retirement input")?;
                let receipt =
                    retire_active_work_item_with_runtime(&repo, &id, &request, &runtime_context)
                        .context("retire active Work Item")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::WithdrawnReview {
                repo,
                id,
                apply,
                confirm_url,
                expected_head,
                reason,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let output = superseded_review::withdraw(
                    &repo,
                    &id,
                    apply,
                    confirm_url.as_deref(),
                    expected_head.as_deref(),
                    reason.as_deref(),
                )?;
                println!("{}", serde_json::to_string_pretty(&output)?);
            }
            WorkItemCommand::SupersededReviewPlan {
                repo,
                id,
                observe,
                close,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let output = superseded_review::run(
                    &repo,
                    &id,
                    observe,
                    close,
                    &runtime_context,
                    task_caller.as_ref(),
                )?;
                println!("{}", serde_json::to_string_pretty(&output)?);
            }
            WorkItemCommand::Recover { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(&input).context("read recovery decision receipt")?,
                )
                .context("parse recovery decision receipt")?;
                let receipt = cockpit_repository::record_recovery_decision(
                    &repo,
                    &id,
                    &receipt,
                    &runtime_context,
                )
                .context("record Work Item recovery decision; recheck the same Work Item with work-item outcome --repo <REPO> --id <ID> --json")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::ScopeReview { repo, id } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt = cockpit_repository::review_scope_amendment_delegated(
                    &repo,
                    &id,
                    &runtime_context,
                )
                .context("record delegated scope review")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::ReopenDelegate { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(&input).context("read reopen delegation")?,
                )
                .context("parse reopen delegation")?;
                let receipt = cockpit_repository::record_reopen_delegation(
                    &repo,
                    &id,
                    &receipt,
                    &runtime_context,
                )
                .context("record reopen delegation")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::Reopen {
                repo,
                id,
                input,
                delegated,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt = if delegated {
                    cockpit_repository::reopen_archived_work_item_delegated(
                        &repo,
                        &id,
                        &runtime_context,
                    )
                } else {
                    let path = input.context("a reopen decision file is required")?;
                    let decision: serde_json::Value = serde_json::from_slice(
                        &std::fs::read(&path).context("read reopen decision")?,
                    )
                    .context("parse reopen decision")?;
                    cockpit_repository::reopen_archived_work_item(
                        &repo,
                        &id,
                        &decision,
                        &runtime_context,
                    )
                }
                .context("reopen archived Work Item")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
                if receipt["lifecycle"] != "checkpointed" {
                    anyhow::bail!(
                        "Work Item reopened but not yet checkpointed; see retryError and nextAction"
                    );
                }
            }
            WorkItemCommand::RecoverSelectedSuccessorLineage { repo, id, input } => {
                require_compatible(&repo, &runtime_context)?;
                let receipt: serde_json::Value = serde_json::from_slice(
                    &std::fs::read(&input).context("read selected successor lineage receipt")?,
                )
                .context("parse selected successor lineage receipt")?;
                let receipt = cockpit_repository::record_selected_successor_lineage_recovery(
                    &repo,
                    &id,
                    &receipt,
                    &runtime_context,
                )
                .context("record selected successor lineage recovery")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            WorkItemCommand::Boundary { repo, id, file } => {
                require_compatible(&repo, &runtime_context)?;
                let bytes = std::fs::read(&file).context("read concurrency boundary JSON")?;
                let boundary: ConcurrencyBoundary =
                    serde_json::from_slice(&bytes).context("parse concurrency boundary JSON")?;
                let boundary =
                    cockpit_repository::set_work_item_concurrency_boundary(&repo, &id, boundary)
                        .context("bind Contract concurrency boundary")?;
                println!("{}", serde_json::to_string_pretty(&boundary)?);
            }
            WorkItemCommand::Coordination { command } => {
                run_coordination_command(command, &runtime_context)?;
            }
            WorkItemCommand::Composition {
                repo,
                id,
                generation,
                input,
                retry_attempt,
            } => {
                run_composition_command(
                    repo,
                    id,
                    generation,
                    input,
                    retry_attempt.as_deref(),
                    &runtime_context,
                )?;
            }
            WorkItemCommand::Slot { command } => match command {
                WorkItemSlotCommand::Acquire { repo, id } => {
                    require_compatible(&repo, &runtime_context)?;
                    let lease = cockpit_repository::acquire_parallel_slot(&repo, &id)
                        .context("acquire repository-local parallel slot")?;
                    println!("{}", serde_json::to_string_pretty(&lease)?);
                }
                WorkItemSlotCommand::Release { repo, id, lease_id } => {
                    require_compatible(&repo, &runtime_context)?;
                    let lease = cockpit_repository::release_parallel_slot(&repo, &id, &lease_id)
                        .context("release repository-local parallel slot")?;
                    println!("{}", serde_json::to_string_pretty(&lease)?);
                }
                WorkItemSlotCommand::List { repo } => {
                    require_compatible(&repo, &runtime_context)?;
                    let leases = cockpit_repository::list_parallel_slots(&repo)
                        .context("list repository-local parallel slots")?;
                    println!("{}", serde_json::to_string_pretty(&leases)?);
                }
            },
        },
        CommandKind::Capability { command } => match command {
            CapabilityCommand::Show {
                repo,
                surface,
                format,
                language,
            } => {
                if let Some(surface) = surface {
                    let description = cockpit_protocol::interface_description_for_surface(&surface)
                        .ok_or_else(|| anyhow::anyhow!(
                            "unknown capability description surface `{surface}`; supported surfaces: {}",
                            cockpit_protocol::CAPABILITY_SHOW_SURFACE_VALUES.join(", ")
                        ))?;
                    match format.as_str() {
                        cockpit_protocol::CAPABILITY_SHOW_FORMAT_JSON => {
                            println!("{}", serde_json::to_string_pretty(&description)?);
                        }
                        cockpit_protocol::CAPABILITY_SHOW_FORMAT_MARKDOWN => {
                            print!(
                                "{}",
                                cockpit_protocol::render_interface_description_markdown(
                                    &description,
                                    &language,
                                )
                            );
                        }
                        _ => unreachable!("capability format is validated by clap"),
                    }
                } else {
                    require_compatible(&repo, &runtime_context)?;
                    let registry = cockpit_repository::capability_truth_registry_with_runtime(
                        &repo,
                        &runtime_context,
                    )
                    .context("derive capability truth registry")?;
                    println!("{}", serde_json::to_string_pretty(&registry)?);
                }
            }
        },
        CommandKind::Diagnose { repo, work_item } => {
            require_compatible(&repo, &runtime_context)?;
            let diagnosis = cockpit_repository::performance_diagnosis(&repo, work_item.as_deref())
                .context("diagnose governance cost and performance")?;
            println!("{}", serde_json::to_string_pretty(&diagnosis)?);
        }
        CommandKind::Knowledge { command } => match command {
            KnowledgeCommand::Query {
                repo,
                topic,
                component,
                state,
                work_item_id,
                v2,
            } => {
                require_compatible(&repo, &runtime_context)?;
                if v2 {
                    let projection_path = repo.join(".ai/knowledge/index.v2.json");
                    let before = fs::read(&projection_path).ok();
                    let records = cockpit_repository::generate_knowledge_v2(&repo)
                        .context("project knowledge v2")?;
                    let after = fs::read(&projection_path).ok();
                    let materialization = if before.is_none() {
                        "created"
                    } else if before != after {
                        "rebuilt"
                    } else {
                        "reused"
                    };
                    let records = records
                        .into_iter()
                        .filter(|record| {
                            topic.as_ref().is_none_or(|value| &record.topic == value)
                                && component
                                    .as_ref()
                                    .is_none_or(|value| &record.component == value)
                                && state.as_ref().is_none_or(|value| &record.state == value)
                                && work_item_id
                                    .as_ref()
                                    .is_none_or(|value| &record.work_item_id == value)
                        })
                        .collect::<Vec<_>>();
                    let output = json!({
                        "schemaVersion": 2,
                        "projection": {
                            "path": ".ai/knowledge/index.v2.json",
                            "materialization": materialization,
                            "writeBoundary": "repository-local-derived",
                            "authority": "none"
                        },
                        "matchCount": records.len(),
                        "results": records
                    });
                    println!("{}", serde_json::to_string_pretty(&output)?);
                    return Ok(());
                }
                let projection_path = repo.join(".ai/knowledge/index.json");
                let before = fs::read(&projection_path).ok();
                let projection_started = std::time::Instant::now();
                let index = generate_knowledge(&repo).context("project knowledge")?;
                let projection_ms = projection_started.elapsed().as_secs_f64() * 1_000.0;
                let after = fs::read(&projection_path).ok();
                let materialization = if before.is_none() {
                    "created"
                } else if before != after {
                    "rebuilt"
                } else {
                    "reused"
                };
                let query_started = std::time::Instant::now();
                let (results, candidate_record_access_count) = query_with_metrics(
                    &index,
                    &Query {
                        topic,
                        component,
                        state,
                        work_item_id,
                    },
                );
                let query_ms = query_started.elapsed().as_secs_f64() * 1_000.0;
                let output = json!({
                    "schemaVersion": 1,
                    "projection": {
                        "path": ".ai/knowledge/index.json",
                        "materialization": materialization,
                        "writeBoundary": "repository-local-derived",
                        "authority": "none",
                        "sourceDigest": index.source_digest
                    },
                    "metrics": {
                        "knowledgeQuery": {
                            "projectionMs": projection_ms,
                            "queryMs": query_ms,
                            "candidateRecordAccessCount": candidate_record_access_count
                        }
                    },
                    "matchCount": results.len(),
                    "results": results,
                });
                println!("{}", serde_json::to_string_pretty(&output)?);
            }
        },
        CommandKind::Profile { command } => match command {
            ProfileCommand::Confirm {
                repo,
                program,
                args,
            } => {
                require_compatible(&repo, &runtime_context)?;
                let profile = cockpit_repository::confirm_profile_update(&repo, &program, &args)
                    .context("confirm project profile update")?;
                println!("{}", serde_json::to_string_pretty(&profile)?);
            }
            ProfileCommand::Propose { repo } => {
                require_compatible(&repo, &runtime_context)?;
                let git = GitRepository::discover(&repo).context("discover repository")?;
                let snapshot = git.snapshot().context("create repository snapshot")?;
                let observation = cockpit_repository::observe(&snapshot.root, &snapshot)
                    .context("observe repository")?;
                let profile_path = snapshot.root.join(".ai/project.json");
                let profile: cockpit_repository::AttachedProfile = serde_json::from_slice(
                    &std::fs::read(&profile_path).context("read attached profile")?,
                )
                .context("parse attached profile")?;
                let projected = cockpit_protocol::ProjectProfile {
                    profile_version: profile.profile_version,
                    repository_id: profile.repository_id.clone(),
                    tests: profile.tests.clone(),
                    build_systems: profile.build_systems.clone(),
                };
                let evolution =
                    cockpit_repository::classify_evolution(&projected, &observation, &snapshot);
                let proposal = cockpit_repository::profile_update_proposal(&projected, &evolution);
                let output = json!({
                    "kind": "project_profile_amendment",
                    "state": "candidate",
                    "status": "proposed",
                    "repositoryId": profile.repository_id,
                    "baseProfileDigest": profile.profile_digest,
                    "repositorySnapshotDigest": cockpit_repository::snapshot_digest(&snapshot)?,
                    "evolution": evolution,
                    "proposal": proposal,
                    "formalBaselineChanged": false,
                });
                println!("{}", serde_json::to_string_pretty(&output)?);
            }
        },
        CommandKind::Mcp { repo } => {
            require_compatible(&repo, &runtime_context)?;
            let stdin = std::io::stdin();
            let stdout = std::io::stdout();
            cockpit_mcp::serve_with_repo_and_gitlab(
                std::io::BufReader::new(stdin.lock()),
                stdout.lock(),
                &repo,
                &runtime_context,
                gitlab_host,
            )
            .context("serve MCP")?;
        }
        CommandKind::Agent { command } => match command {
            AgentCommand::FirstStart { repo: _ } => {
                println!("{}", cockpit_agent::first_start_procedure());
            }
            AgentCommand::GitlabObserve {
                repo,
                merge_request_iid,
            } => {
                let observation = cli_gitlab_observation(
                    &repo,
                    merge_request_iid,
                    &runtime_context,
                    gitlab_host,
                )?;
                println!("{}", serde_json::to_string_pretty(&observation)?);
            }
            AgentCommand::List { repo } => {
                require_compatible(&repo, &runtime_context)?;
                let detected =
                    cockpit_agent::detect_providers(&repo).context("list agent surfaces")?;
                println!("{}", serde_json::to_string_pretty(&detected)?);
            }
            AgentCommand::Install { repo, provider } => {
                require_compatible(&repo, &runtime_context)?;
                let provider = match provider.provider() {
                    Some(provider) => provider,
                    None => select_auto_provider(&repo)?,
                };
                let receipt = cockpit_agent::install_adapter(&repo, provider)
                    .context("install repository-owned agent adapter")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            AgentCommand::Doctor { repo, json } => {
                require_compatible(&repo, &runtime_context)?;
                let report = cockpit_agent::doctor(&repo).context("inspect agent state")?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&report)?);
                } else {
                    println!("State: {}", report.state);
                    if let Some(repository_id) = &report.repository_id {
                        println!("Repository: {repository_id}");
                    }
                    println!("CLI: {}", report.interfaces.cli);
                    println!("MCP: {}", report.interfaces.mcp);
                    for problem in &report.problems {
                        println!("Problem: {problem}");
                    }
                    for action in &report.safe_actions {
                        println!("Safe action: {action}");
                    }
                }
                let code = agent_exit_code(&report.state);
                if code != AgentExitCode::Ready.code() {
                    std::process::exit(code);
                }
            }
            AgentCommand::Repair { repo, provider } => {
                require_compatible(&repo, &runtime_context)?;
                let provider = select_single_provider(&repo, provider)?;
                let receipt = cockpit_agent::repair_adapter(&repo, provider)
                    .context("repair repository-owned agent adapter")?;
                println!("{}", serde_json::to_string_pretty(&receipt)?);
            }
            AgentCommand::Detach { repo, provider } => {
                require_compatible(&repo, &runtime_context)?;
                let provider = provider
                    .provider()
                    .ok_or_else(|| anyhow::anyhow!("detach requires an explicit provider"))?;
                cockpit_agent::detach_adapter(&repo, provider)
                    .context("detach repository-owned agent adapter")?;
                println!("Agent adapter detached.");
            }
        },
        CommandKind::Doctor { repo, json: _ } => {
            let root = std::fs::canonicalize(&repo).context("canonicalize repository")?;
            let config_path = root.join(".ai/cockpit.toml");
            if !config_path.is_file() {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "state": "unattached",
                        "protocolVersion": null,
                        "repositoryId": null,
                        "runtimeCodeInRepository": false,
                        "runtimeVersion": &runtime_context.runtime_version,
                        "runtimeDigest": &runtime_context.runtime_digest,
                    }))?
                );
                return Ok(());
            }
            let config_text =
                std::fs::read_to_string(&config_path).context("read protocol configuration")?;
            let runtime_code_in_repository = contains_runtime_code(&root.join(".ai"));
            let config: RepositoryConfig = match toml::from_str(&config_text) {
                Ok(config) => config,
                Err(error) => {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "state": "red",
                            "protocolVersion": null,
                            "repositorySchemaVersion": null,
                            "repositoryId": null,
                            "runtimeCodeInRepository": runtime_code_in_repository,
                            "runtimeVersion": &runtime_context.runtime_version,
                            "runtimeDigest": &runtime_context.runtime_digest,
                            "error": error.to_string(),
                        }))?
                    );
                    return Ok(());
                }
            };
            let runtime_code_in_repository = contains_runtime_code(&root.join(".ai"));
            let compatibility =
                cockpit_repository::compatibility_report(&root, &runtime_context).ok();
            let state = if validate_protocol_version(config.protocol_version).is_ok()
                && !runtime_code_in_repository
                && config.repository_id == cockpit_repository::repository_id(&root).to_string()
                && compatibility
                    .as_ref()
                    .is_some_and(|value| value.state == "COMPATIBLE")
            {
                "ok"
            } else {
                "red"
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "state": state,
                    "protocolVersion": config.protocol_version,
                    "repositorySchemaVersion": config.repository_schema_version,
                    "repositoryId": config.repository_id,
                    "runtimeCodeInRepository": runtime_code_in_repository,
                    "runtimeVersion": &runtime_context.runtime_version,
                    "runtimeDigest": &runtime_context.runtime_digest,
                    "compatibility": compatibility,
                }))?
            );
        }
    }
    Ok(())
}

fn run_verification_command(
    command: CommandKind,
    runtime_context: RuntimeContext,
    task_caller: Option<cockpit_protocol::TaskAuthorizationCaller>,
) -> Result<()> {
    let CommandKind::Verify {
        repo,
        work_item,
        command,
        node,
        args,
        workers,
        stage,
        timeout_seconds,
        fresh,
        plan_only,
        base_revision,
        archived_recovery,
    } = command
    else {
        anyhow::bail!("internal error: verification dispatch received another command");
    };

    require_compatible(&repo, &runtime_context)?;
    let stage = match stage.as_str() {
        "pull_request" => VerificationStage::PullRequest,
        other => VerificationStage::parse(other).map_err(|error| anyhow::anyhow!(error))?,
    };
    let root = std::fs::canonicalize(&repo).context("canonicalize repository")?;
    if plan_only
        && stage == VerificationStage::Task
        && !archived_recovery
        && !fresh
        && command.is_empty()
        && args.is_empty()
        && workers == 1
        && timeout_seconds.is_none()
        && base_revision.is_none()
        && let (Some(work_item_id), [node_id]) = (work_item.as_deref(), node.as_slice())
        && let Some(plan) = cockpit_repository::try_plan_current_declared_local_node(
            &root,
            work_item_id,
            node_id,
            &runtime_context,
            task_caller.as_ref(),
        )?
    {
        println!("{}", serde_json::to_string_pretty(&plan)?);
        return Ok(());
    }
    let initial_snapshot =
        cockpit_repository::verification_input_snapshot(&root, work_item.as_deref())
            .context("capture verification route snapshot")?;
    let route = if let Some(work_item_id) = work_item.as_deref() {
        Some(
            cockpit_repository::resolve_verification_route_for_execution(
                cockpit_repository::VerificationRouteResolutionInput {
                    root: &root,
                    work_item_id,
                    stage,
                    runner: "local",
                    snapshot: &initial_snapshot,
                    archived_recovery,
                },
            )
            .context(if archived_recovery {
                "resolve archived verification recovery route"
            } else {
                "resolve policy-bound verification route"
            })?,
        )
    } else {
        if archived_recovery {
            anyhow::bail!("--archived-recovery requires --work-item")
        }
        if stage.requires_base_revision()
            && base_revision
                .as_deref()
                .is_none_or(|value| !valid_cli_git_object_id(value))
        {
            anyhow::bail!(
                "verification stage {} requires --base-revision when no Work Item Contract is supplied",
                stage.as_str()
            );
        }
        None
    };
    let explicit = !command.is_empty();
    let commands = if explicit {
        command
            .into_iter()
            .map(
                |program| cockpit_repository::ResolvedDeclaredVerificationCommand {
                    node_id: None,
                    program,
                    args: args.clone(),
                },
            )
            .collect::<Vec<_>>()
    } else if let Some(work_item_id) = work_item.as_deref() {
        let declared = cockpit_repository::resolve_declared_verification_commands(
            &root,
            work_item_id,
            archived_recovery,
        )?
        .commands;
        if declared.is_empty() {
            if !node.is_empty() {
                anyhow::bail!("--node requires an explicit current Contract declaration inventory");
            }
            let detected = cockpit_repository::detect_default_verification_commands(&root);
            if detected.is_empty() {
                anyhow::bail!("no verified project command detected; provide --command");
            }
            detected
        } else {
            declared
        }
    } else {
        let detected = cockpit_repository::detect_default_verification_commands(&root);
        if detected.is_empty() {
            anyhow::bail!("no verified project command detected; provide --command");
        }
        detected
    };
    let policy = if explicit || fresh {
        RepositoryVerificationPolicy::NeverReuse
    } else {
        RepositoryVerificationPolicy::ProfileAuthorized
    };
    let base_commit = route
        .as_ref()
        .and_then(|route| route.base_revision.clone())
        .or_else(|| base_revision.clone());
    let runtime_digest = runtime_context.runtime_digest.to_string();
    let request_schedule = cockpit_repository::LocalVerificationRequestSchedule {
        stage: Some(stage),
        runtime_digest: &runtime_digest,
        base_commit: base_commit.as_deref(),
        workers,
        work_item_id: work_item.as_deref(),
        timeout_seconds,
        policy: &policy,
    };
    let requests = commands
        .into_iter()
        .enumerate()
        .map(|(index, command)| {
            cockpit_repository::schedule_local_verification_request(
                command,
                index,
                request_schedule,
            )
        })
        .collect::<Vec<_>>();
    let declared_inventory = requests
        .iter()
        .map(|r| r.node_id.clone())
        .collect::<Vec<_>>();
    if let Some(work_item_id) = work_item.as_deref()
        && !archived_recovery
        && let Err(rejection) = cockpit_repository::check_declared_verification_preconditions(
            cockpit_repository::DeclaredVerificationPreflightInput {
                root: &root,
                work_item_id,
                runtime: &runtime_context,
                snapshot: &initial_snapshot,
                caller: task_caller.as_ref(),
            },
            &requests,
        )
    {
        let error = rejection.error;
        let attempt = rejection.attempt;
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "state": "blocked",
                "workItemId": work_item_id,
                "gate": "verification_preconditions",
                "diagnostic": error.to_string(),
                "attempt": match attempt {
                    Ok(value) => value,
                    Err(persist_error) => json!({
                        "state": "persistence_failed",
                        "diagnostic": persist_error.to_string(),
                    }),
                },
            }))?
        );
        anyhow::bail!("verification preconditions rejected: {error}");
    } else if let Some(work_item_id) = work_item.as_deref()
        && archived_recovery
    {
        cockpit_repository::require_archived_verification_recovery_preconditions(
            &root,
            work_item_id,
            &initial_snapshot,
            &runtime_context,
        )
        .context("check archived verification recovery preconditions")?;
    }
    if let Some(work_item_id) = work_item.as_deref()
        && workers > 1
        && let Err(error) =
            cockpit_repository::require_serial_work_item_verification(&root, work_item_id, workers)
    {
        let attempt = cockpit_repository::persist_verification_attempt(
            &root,
            work_item_id,
            &requests,
            &initial_snapshot,
            &runtime_context,
            "precondition_rejected",
            Some(("verification_parallelism", &error.to_string())),
            None,
        );
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "state": "blocked",
                "workItemId": work_item_id,
                "gate": "verification_parallelism",
                "diagnostic": error.to_string(),
                "processesSpawned": 0,
                "attempt": match attempt {
                    Ok(value) => value,
                    Err(persist_error) => json!({
                        "state": "persistence_failed",
                        "diagnostic": persist_error.to_string(),
                    }),
                },
            }))?
        );
        anyhow::bail!("verification parallelism rejected: {error}");
    }
    let mut planned_requests = Vec::new();
    let mut declaration_nodes = std::collections::BTreeMap::new();
    let mut coverage_manifest = None;
    let mut workspace_test_manifests = Vec::new();
    for request in requests {
        let is_cargo_workspace = !explicit
            && request.program == "cargo"
            && request
                .args
                .iter()
                .any(|argument| argument == "--workspace");
        if !is_cargo_workspace {
            declaration_nodes.insert(request.node_id.clone(), vec![request.node_id.clone()]);
            planned_requests.push(request);
            continue;
        }
        let plan = match cockpit_repository::plan_repository_verification(&root, &request) {
            Ok(plan) => plan,
            Err(error) => {
                if let Some(work_item_id) = work_item.as_deref() {
                    let _ = cockpit_repository::persist_verification_attempt(
                        &root,
                        work_item_id,
                        &planned_requests,
                        &initial_snapshot,
                        &runtime_context,
                        "precondition_rejected",
                        Some(("verification_plan", &error.to_string())),
                        None,
                    );
                }
                return Err(anyhow::anyhow!(
                    "plan repository verification coverage: {error}"
                ));
            }
        };
        if let Some(manifest) = plan.coverage_manifest {
            if manifest.source_program == "cargo"
                && manifest
                    .source_args
                    .first()
                    .is_some_and(|arg| arg == "test")
                && manifest.source_args.iter().any(|arg| arg == "--workspace")
                && manifest.source_args[1..].iter().all(|arg| {
                    matches!(
                        arg.as_str(),
                        "--workspace" | "--locked" | "--all-features" | "--all-targets" | "--quiet"
                    )
                })
            {
                workspace_test_manifests.push(manifest.clone());
            }
            if coverage_manifest.is_none() {
                coverage_manifest = Some(manifest);
            }
        }
        declaration_nodes.insert(
            request.node_id.clone(),
            plan.requests
                .iter()
                .map(|r| r.node_id.clone())
                .collect::<Vec<_>>(),
        );
        planned_requests.extend(plan.requests);
    }
    if workspace_test_manifests.len() == 1 {
        coverage_manifest = workspace_test_manifests.pop();
    }
    let execution_inventory = planned_requests
        .iter()
        .map(|r| r.node_id.clone())
        .collect::<Vec<_>>();
    let selected_nodes =
        resolve_execution_node_selection(&execution_inventory, &declaration_nodes, &node)?;
    let requests = select_declared_nodes(planned_requests, &selected_nodes)?;
    let selected_inventory = requests
        .iter()
        .map(|r| r.node_id.clone())
        .collect::<Vec<_>>();
    let omitted_inventory = execution_inventory
        .iter()
        .filter(|id| !selected_inventory.contains(id))
        .cloned()
        .collect::<Vec<_>>();
    let partial_declaration_selection = !omitted_inventory.is_empty();
    let declared_coverage = json!({"level":"canonical_execution_nodes","declaredInventory":declared_inventory,
        "inventory":execution_inventory,"selected":selected_inventory,"omitted":omitted_inventory,
        "complete":!partial_declaration_selection});
    let local_node_plan = if !explicit && !archived_recovery && work_item.is_some() {
        cockpit_repository::plan_local_node_reuse(
            &root,
            &requests,
            &initial_snapshot,
            &runtime_context,
        )?
    } else {
        Vec::new()
    };
    let now_epoch_seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let mut planned_nodes = Vec::with_capacity(requests.len());
    for request in &requests {
        match cockpit_repository::plan_repository_verification_action(
            &root,
            request,
            &initial_snapshot,
            now_epoch_seconds,
        ) {
            Ok(node) => planned_nodes.push(node),
            Err(error) => {
                let attempt = if let Some(work_item_id) = work_item.as_deref() {
                    cockpit_repository::persist_verification_attempt(
                        &root,
                        work_item_id,
                        &requests,
                        &initial_snapshot,
                        &runtime_context,
                        "precondition_rejected",
                        Some(("verification_plan", &error.to_string())),
                        None,
                    )
                } else {
                    Ok(json!({"state": "not_applicable"}))
                };
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "state": "blocked",
                        "workItemId": work_item,
                        "gate": "verification_plan",
                        "diagnostic": error.to_string(),
                        "plannedNodes": planned_nodes,
                        "attempt": match attempt {
                            Ok(value) => value,
                            Err(persist_error) => json!({
                                "state": "persistence_failed",
                                "diagnostic": persist_error.to_string(),
                            }),
                        },
                        "processesSpawned": 0,
                    }))?
                );
                anyhow::bail!("verification planning rejected: {error}");
            }
        }
    }
    for node in &mut planned_nodes {
        if let Some(decision) = local_node_plan.iter().find(|d| node["nodeId"] == d.node_id) {
            node["localNodeReuseReason"] = json!(decision.reason);
            if decision.fresh_required {
                node["action"] = json!("execute");
                node["state"] = json!("unknown");
                node["reason"] = json!(decision.reason);
                node["satisfiedBy"] = json!("execution");
                node["receiptId"] = serde_json::Value::Null;
                node["reuseAuthorization"] = json!("fresh_required_by_native_observation");
            }
            if let Some(candidate) = &decision.candidate {
                node["action"] = json!("reuse");
                node["state"] = json!("fresh");
                node["reason"] = json!("fresh_local_node_exact_binding");
                node["satisfiedBy"] = json!("reused_receipt");
                node["reuseAuthorization"] = json!("identity_bound_local_node");
                node["localNodeEvidence"] = candidate.projection();
                node["localNodeCostCompleteness"] = json!("partial_source_counters_only");
            }
        }
    }
    if plan_only {
        let nodes_reused = planned_nodes
            .iter()
            .filter(|node| node["action"] == "reuse")
            .count();
        let plan = ::serde_json::json!({
            "coverageManifest": coverage_manifest,
            "declaredCoverage": declared_coverage,
            "requests": requests.iter().zip(&planned_nodes).map(|(request, node)| ::serde_json::json!({
                "nodeId": request.node_id,
                "program": request.program,
                "args": request.args,
                "dependencies": [],
                "timeoutSeconds": node["timeoutSeconds"],
            })).collect::<Vec<_>>(),
            "state": "planned",
            "workItemId": work_item,
            "repositoryId": cockpit_repository::repository_id(&root).to_string(),
            "repositorySnapshotDigest": cockpit_repository::snapshot_digest(&initial_snapshot)?.to_string(),
            "runtimeVersion": runtime_context.runtime_version,
            "runtimeDigest": runtime_context.runtime_digest.to_string(),
            "nodesPlanned": planned_nodes.len(),
            "nodesToExecute": planned_nodes.len().saturating_sub(nodes_reused),
            "nodesReused": nodes_reused,
            "processesSpawned": 0,
            "timeoutSeconds": planned_nodes
                .iter()
                .filter_map(|node| node["timeoutSeconds"].as_u64())
                .max()
                .unwrap_or(cockpit_verification::DEFAULT_EXECUTION_SECONDS),
            "plannedNodes": planned_nodes,
        });
        println!("{}", serde_json::to_string_pretty(&plan)?);
        return Ok(());
    }
    let interruption_checkpoint = if work_item.is_some() {
        Some(
            cockpit_repository::VerificationRunCheckpoint::prepare(
                &root,
                &requests,
                &planned_nodes,
                &initial_snapshot,
                &runtime_context,
            )
            .context("prepare verification interruption checkpoint")?,
        )
    } else {
        None
    };
    let local_run_identity = interruption_checkpoint
        .as_ref()
        .map(|checkpoint| checkpoint.local_run_identity());
    let attempt_work_item = work_item.clone();
    let persist_for_run = |snapshot: &cockpit_git::RepositorySnapshot,
                           state: &str,
                           diagnostic: Option<(&str, &str)>,
                           receipt: Option<&serde_json::Value>,
                           supersedes: Option<&str>| {
        let wi = attempt_work_item
            .as_deref()
            .expect("native attempt requires WI");
        if let Some(checkpoint) = interruption_checkpoint.as_ref() {
            checkpoint.persist_local_run_attempt(
                &requests,
                snapshot,
                &runtime_context,
                cockpit_repository::LocalRunAttemptWrite {
                    state,
                    diagnostic,
                    receipt,
                    supersedes,
                },
            )
        } else if let Some(prior) = supersedes {
            cockpit_repository::persist_verification_attempt_superseding(
                &root,
                wi,
                &requests,
                snapshot,
                &runtime_context,
                state,
                diagnostic,
                receipt,
                prior,
            )
        } else {
            cockpit_repository::persist_verification_attempt(
                &root,
                wi,
                &requests,
                snapshot,
                &runtime_context,
                state,
                diagnostic,
                receipt,
            )
        }
    };
    let requires_aggregate_snapshot = requests.len() > 1;
    let service_started = std::time::Instant::now();
    let supervisor_executable =
        std::env::current_exe().context("resolve governing Runtime executable")?;
    let execution_requests = requests.iter().collect::<Vec<_>>();
    let process_concurrency = Arc::new(ProcessConcurrencyObservation::default());
    let mut runs = Vec::with_capacity(requests.len());
    let mut planning_elapsed_ms = 0_u128;
    let mut execution_elapsed_ms = 0_u128;
    {
        let total_requests = requests.len();
        let mut completed_requests = 0_usize;
        for (batch_index, batch) in execution_requests.chunks(workers.max(1)).enumerate() {
            let batch_runs = std::thread::scope(|scope| {
                let (progress_sender, progress_receiver) =
                    std::sync::mpsc::channel::<(String, Option<bool>)>();
                let workers = batch
                            .iter().copied()
                            .map(|request| {
                                let progress_sender = progress_sender.clone();
                                let repository_root = &root;
                                let process_concurrency = Arc::clone(&process_concurrency);
                                let caller = task_caller.as_ref();
                                let runtime = &runtime_context;
                                let supervisor_executable = supervisor_executable.clone();
                                let local_node_plan = &local_node_plan;
                                let local_run_identity=local_run_identity.as_ref();
                                scope.spawn(move || {
                                    let node_id = request.node_id.clone();
                                    let _ = progress_sender.send((node_id.clone(), None));
                                    let decision=local_node_plan.iter().find(|d|d.node_id==request.node_id);
                                    let candidate = decision.and_then(|d|d.candidate.as_ref());
                                    let force_fresh = candidate.is_some()
                                        || decision.is_some_and(|d|d.fresh_required);
                                    let reused=match candidate {
                                        Some(candidate)=>cockpit_repository::reuse_local_node_in_run_with_task_authorization(repository_root,request,runtime,caller,candidate,local_run_identity),
                                        None=>Ok(None),
                                    };
                                    let run = reused.and_then(|reused| match reused {
                                        Some(run)=>Ok(run),
                                        None=>cockpit_repository::execute_verification_command(
                                            cockpit_repository::VerificationCommandExecutionInput {
                                                root: repository_root,
                                                request,
                                                runtime,
                                                caller,
                                                mode: cockpit_repository::VerificationCommandExecutionMode::LocalNodeGuard {
                                                    supervisor: Some(cockpit_verification::VerificationSupervisorLaunch::new(
                                                        supervisor_executable,
                                                        vec!["__verification-supervisor".into()],
                                                    )),
                                                    context: cockpit_repository::LocalNodeExecutionContext {
                                                        own_run: local_run_identity,
                                                        force_fresh,
                                                    },
                                                },
                                                process_observer: move |_node_id: &str, _process_id: u32, started: bool| {
                                                    process_concurrency.observe(started)
                                                },
                                            },
                                        ).into_result(),
                                    });
                                    let passed = run.as_ref().is_ok_and(|run| run.receipt.passed);
                                    let _ = progress_sender.send((node_id, Some(passed)));
                                    run
                                })
                            })
                            .collect::<Vec<_>>();
                drop(progress_sender);
                for (node_id, passed) in progress_receiver {
                    if let Some(passed) = passed {
                        completed_requests = completed_requests.saturating_add(1);
                        let percent =
                            completed_requests.saturating_mul(100) / total_requests.max(1);
                        let result = if passed { "passed" } else { "failed" };
                        eprintln!(
                            "Verification progress: completed node {node_id:?}: {result} ({completed_requests}/{total_requests} complete, {percent}%)"
                        );
                    } else {
                        let percent =
                            completed_requests.saturating_mul(100) / total_requests.max(1);
                        eprintln!(
                            "Verification progress: started node {node_id:?} ({completed_requests}/{total_requests} complete, {percent}%)"
                        );
                    }
                }
                workers
                    .into_iter()
                    .map(|worker| worker.join())
                    .collect::<Vec<_>>()
            });
            let mut completed_batch = Vec::with_capacity(batch_runs.len());
            let mut unavailable = Vec::new();
            let mut unvalidated_observations = Vec::new();
            for (request, run) in batch.iter().copied().zip(batch_runs) {
                match run {
                    Ok(Ok(run)) => completed_batch.push(run),
                    Ok(Err(error)) => {
                        unavailable.push((request.node_id.clone(), error.to_string()));
                        if let cockpit_repository::ObserverError::VerificationCheckpointPublication {
                                    observation, ..
                                } = error {
                                    unvalidated_observations.push(*observation);
                                }
                    }
                    Err(_) => unavailable.push((
                        request.node_id.clone(),
                        "repository verification worker panicked".into(),
                    )),
                }
            }
            planning_elapsed_ms = planning_elapsed_ms.saturating_add(concurrent_phase_elapsed(
                completed_batch
                    .iter()
                    .map(|run| run.receipt.planning_elapsed_ms),
            ));
            execution_elapsed_ms = execution_elapsed_ms.saturating_add(concurrent_phase_elapsed(
                completed_batch
                    .iter()
                    .map(|run| run.receipt.execution_elapsed_ms),
            ));
            runs.extend(completed_batch);
            if !unavailable.is_empty() {
                let next = batch_index * workers.max(1) + batch.len();
                let unstarted = execution_requests[next..]
                    .iter()
                    .map(|request| request.node_id.clone())
                    .collect::<Vec<_>>();
                let message = unavailable
                    .iter()
                    .map(|(node, error)| format!("{node}: {error}"))
                    .collect::<Vec<_>>()
                    .join("; ");
                return Err(interrupted_verification_error(
                    interruption_checkpoint.as_ref(),
                    runs.iter(),
                    &unavailable,
                    &unstarted,
                    &unvalidated_observations,
                    "worker",
                    &message,
                )
                .context("execute repository verification"));
            }
        }
    }
    let aggregate_snapshot = if requires_aggregate_snapshot {
        match cockpit_git::GitRepository::discover(&root).and_then(|git| git.snapshot()) {
            Ok(snapshot) => Some(snapshot),
            Err(error) => {
                return Err(interrupted_verification_error(
                    interruption_checkpoint.as_ref(),
                    runs.iter(),
                    &[],
                    &[],
                    &[],
                    "aggregate_snapshot",
                    &error.to_string(),
                )
                .context("capture aggregate verification snapshot"));
            }
        }
    } else {
        None
    };
    let mut run = match merge_verification_runs(runs) {
        Some(run) => run,
        None => {
            return Err(interrupted_verification_error(
                interruption_checkpoint.as_ref(),
                std::iter::empty(),
                &[],
                &[],
                &[],
                "aggregate_merge",
                "no verification runs available to merge",
            )
            .context("merge verification runs"));
        }
    };
    run.receipt.max_concurrent_processes = process_concurrency.peak();
    run.receipt.planning_elapsed_ms = planning_elapsed_ms;
    run.receipt.execution_elapsed_ms = execution_elapsed_ms;
    if let Some(final_snapshot) = aggregate_snapshot {
        run.receipt.git_calls = run
            .receipt
            .git_calls
            .saturating_add(final_snapshot.git_calls);
        run.receipt.files_read = run
            .receipt
            .files_read
            .saturating_add(final_snapshot.files_read);
        run.receipt.files_hashed = run
            .receipt
            .files_hashed
            .saturating_add(final_snapshot.files_hashed);
        run.final_snapshot = final_snapshot;
    }
    run.receipt.elapsed_ms = service_started.elapsed().as_millis();
    run.receipt.repository_id = Some(cockpit_repository::repository_id(&root).to_string());
    run.receipt.runtime_version = Some(runtime_context.runtime_version.clone());
    run.receipt.runtime_digest = Some(runtime_context.runtime_digest.to_string());
    let (initial_tier, final_tier, assurance, selection_reasons, escalations) = route
        .as_ref()
        .map(|route| {
            (
                route.actual_tier,
                route.actual_tier,
                route.actual_assurance,
                route
                    .policy_plan
                    .as_ref()
                    .map(|plan| plan.escalation_reasons.clone())
                    .unwrap_or_else(|| vec!["cli_route_stage_explicit".into()]),
                Vec::new(),
            )
        })
        .unwrap_or((
            VerificationTier::T0,
            VerificationTier::T0,
            EvidenceAssurance::SelfDeclared,
            vec!["cli_route_stage_explicit".into()],
            Vec::new(),
        ));
    let mut plan_receipt = cockpit_verification::VerificationPlanReceipt::new(
        stage,
        initial_tier,
        final_tier,
        assurance,
        selection_reasons,
        escalations,
    )
    .map_err(|error| anyhow::anyhow!(error))?;
    if let Some(route) = &route {
        plan_receipt.work_item_id = Some(route.work_item_id.clone());
        plan_receipt.repository_id = Some(cockpit_repository::repository_id(&root).to_string());
        plan_receipt.repository_snapshot_digest =
            Some(cockpit_repository::snapshot_digest(&run.final_snapshot)?.to_string());
        plan_receipt.base_revision = route.base_revision.clone();
        plan_receipt.affected_paths = route.affected_paths.clone();
        plan_receipt.dependency_confidence = Some(route.dependency_confidence);
        if let Some(plan) = &route.policy_plan {
            plan_receipt.required_tier = Some(plan.requirement.required_tier);
            plan_receipt.required_assurance = Some(plan.requirement.required_assurance);
            plan_receipt.policy_refs = plan.requirement.policy_refs.clone();
        }
    }
    plan_receipt.coverage_manifest = coverage_manifest;
    plan_receipt.executed_nodes = run
        .receipt
        .results
        .iter()
        .filter(|result| !result.reused)
        .map(|result| result.node_id.clone())
        .collect();
    plan_receipt.reused_nodes = run
        .receipt
        .results
        .iter()
        .filter(|result| result.reused)
        .map(|result| result.node_id.clone())
        .collect();
    plan_receipt.execution_elapsed_ms = run.receipt.execution_elapsed_ms;
    plan_receipt.planning_elapsed_ms = run.receipt.planning_elapsed_ms;
    plan_receipt.saved_executions = run.receipt.nodes_reused;
    plan_receipt.timeout_seconds = run.receipt.timeout_seconds;
    run.receipt.plan_receipt = Some(plan_receipt);
    let used_local_nodes = local_node_plan
        .iter()
        .filter_map(|d| d.candidate.as_ref())
        .filter(|candidate| {
            run.receipt.results.iter().any(|r| {
                r.node_id == candidate.node_id()
                    && r.reused
                    && r.receipt_id.as_deref() == candidate.projection()["nodeFactId"].as_str()
            })
        })
        .cloned()
        .collect::<Vec<_>>();
    if !used_local_nodes.is_empty() {
        let mut final_local_phase = "local_node_snapshot";
        let final_local_check = (|| -> Result<()> {
            let current_snapshot = GitRepository::discover(&root)?.snapshot()?;
            if cockpit_repository::snapshot_digest(&current_snapshot)?
                != cockpit_repository::snapshot_digest(&run.final_snapshot)?
            {
                anyhow::bail!("source changed before local reuse finalization");
            }
            final_local_phase = "local_node_preconditions";
            cockpit_repository::require_verification_preconditions_with_caller(
                &root,
                work_item.as_deref().expect("WI local nodes"),
                &runtime_context,
                &current_snapshot,
                task_caller.as_ref(),
            )?;
            final_local_phase = "local_node_candidates";
            cockpit_repository::require_local_node_candidates_current_in_run(
                &root,
                &requests,
                &current_snapshot,
                &runtime_context,
                &used_local_nodes,
                local_run_identity.as_ref(),
            )?;
            Ok(())
        })();
        if let Err(error) = final_local_check {
            return Err(interrupted_verification_error(
                interruption_checkpoint.as_ref(),
                std::slice::from_ref(&run),
                &[],
                &[],
                &[],
                final_local_phase,
                &error.to_string(),
            ));
        }
    }
    reconcile_actual_local_node_projection(&mut planned_nodes, &run.receipt.results)?;
    let cost_observation = run.receipt.cost_observation();
    run.receipt.cost_observation = Some(cost_observation);
    let verification_receipt = serde_json::to_value(&run.receipt)?;
    let mut output = verification_receipt.clone();
    output["runtimeVersion"] = serde_json::Value::String(runtime_context.runtime_version.clone());
    output["runtimeDigest"] = serde_json::Value::String(runtime_context.runtime_digest.to_string());
    output["plannedNodes"] = json!(planned_nodes);
    output["declaredCoverage"] = declared_coverage;
    output["diagnosticSummary"] = json!(cockpit_verification::summarize_diagnostics(
        &run.receipt.execution_records
    ));
    if !run.receipt.passed {
        let cleanup_unknown = run
            .receipt
            .execution_records
            .iter()
            .any(|record| record.cleanup_uncertainty.is_some());
        let failed_nodes = run
            .receipt
            .results
            .iter()
            .filter(|result| !result.passed)
            .map(|result| format!("{} ({})", result.node_id, result.reason))
            .collect::<Vec<_>>();
        if work_item.is_some() {
            let failure_coverage_description = serde_json::to_string(&json!({
                "message": if cleanup_unknown { "command results observed; cleanup unknown; formal verification pending" } else { "one or more verification nodes failed" },
                "declaredCoverage": output["declaredCoverage"],
            }))?;
            let attempt = persist_for_run(
                &initial_snapshot,
                if cleanup_unknown {
                    "cleanup_unknown"
                } else {
                    "execution_failed"
                },
                Some(if cleanup_unknown {
                    (
                        "verification_cleanup_unknown",
                        failure_coverage_description.as_str(),
                    )
                } else {
                    (
                        "verification_execution",
                        failure_coverage_description.as_str(),
                    )
                }),
                Some(&verification_receipt),
                None,
            );
            if let Err(error) = &attempt {
                eprintln!("could not persist failed verification attempt: {error}");
            }
        }
        println!("{}", serde_json::to_string_pretty(&output)?);
        if cleanup_unknown {
            anyhow::bail!(
                "command results recorded for {}; descendant cleanup is unknown and formal verification remains pending; structured attempt emitted",
                if failed_nodes.is_empty() {
                    "an unknown node".into()
                } else {
                    failed_nodes.join(", ")
                }
            );
        }
        let next = if work_item.is_some() {
            "Recheck the same Work Item with work-item status --repo <REPO> --id <ID> --json and follow its admitted action before retrying."
        } else {
            "Correct the failed check identified in the receipt, then repeat the same verify invocation."
        };
        anyhow::bail!(
            "verification command failed for {}; structured failure receipt emitted. {next}",
            if failed_nodes.is_empty() {
                "an unknown node".into()
            } else {
                failed_nodes.join(", ")
            }
        );
    }
    if let Some(work_item_id) = work_item.as_deref() {
        if partial_declaration_selection {
            let partial_coverage_description = serde_json::to_string(&output["declaredCoverage"])?;
            let execution_attempt = persist_for_run(
                &initial_snapshot,
                "execution_completed",
                Some((
                    "partial_declaration_coverage",
                    partial_coverage_description.as_str(),
                )),
                Some(&verification_receipt),
                None,
            )
            .context("persist verification attempt")?;
            if let Some(checkpoint) = interruption_checkpoint.as_ref() {
                output["localRunCompletion"] =
                    match checkpoint.record_local_run_completion(&execution_attempt) {
                        Ok(value) => {
                            json!({"state":"recorded","checkpointId":value["checkpointId"]})
                        }
                        Err(_) => json!({"state":"unavailable","reusePermitted":false}),
                    };
            }
            println!("{}", serde_json::to_string_pretty(&output)?);
            return Ok(());
        }
        if archived_recovery {
            let execution_attempt = persist_for_run(
                &initial_snapshot,
                "execution_completed",
                None,
                Some(&verification_receipt),
                None,
            )
            .context("persist verification attempt")?;
            let execution_attempt_id = execution_attempt["attemptId"]
                .as_str()
                .context("persisted verification attempt has no identity")?
                .to_owned();
            let recording_snapshot = cockpit_repository::verification_recording_snapshot(
                &initial_snapshot,
                &run.final_snapshot,
            );
            if let Err(error) = cockpit_repository::record_archived_verification_recovery_with_runtime(
                &root,
                work_item_id,
                &cockpit_repository::ArchivedVerificationRecoveryRequest {
                    reason: "refresh archived source evidence after reviewed Runtime integration changes".into(),
                    actor: "runtime:ai-cockpit".into(),
                    authority_source: "current Work Item Contract and reviewed recovery invocation".into(),
                    evidence_refs: vec![format!(
                        ".ai/evidence/{work_item_id}.verification.json"
                    )],
                    policy_refs: route
                        .as_ref()
                        .and_then(|route| route.policy_plan.as_ref())
                        .map(|plan| plan.requirement.policy_refs.clone())
                        .unwrap_or_default(),
                    verification_receipt: verification_receipt.clone(),
                },
                &runtime_context,
                &recording_snapshot,
            ) {
                let recovery_attempt = persist_for_run(
                    &initial_snapshot,
                    "formal_receipt_rejected",
                    Some(("formal_receipt", &error.to_string())),
                    Some(&verification_receipt),
                    Some(&execution_attempt_id),
                );
                if let Err(persist_error) = recovery_attempt {
                    eprintln!("could not persist receipt rejection attempt: {persist_error}");
                }
                anyhow::bail!("record archived verification recovery: {error}");
            }
            if let Some(checkpoint) = interruption_checkpoint.as_ref() {
                output["localRunCompletion"] =
                    match checkpoint.record_local_run_completion(&execution_attempt) {
                        Ok(value) => {
                            json!({"state":"recorded","checkpointId":value["checkpointId"]})
                        }
                        Err(_) => json!({"state":"unavailable","reusePermitted":false}),
                    };
            }
        } else {
            let local_run_completion = match cockpit_repository::record_declared_verification_handoff(
                cockpit_repository::DeclaredVerificationHandoffInput {
                    root: &root,
                    work_item_id,
                    requests: &requests,
                    initial_snapshot: &initial_snapshot,
                    final_snapshot: &run.final_snapshot,
                    runtime: &runtime_context,
                    caller: task_caller.as_ref(),
                    receipt: &run.receipt,
                    checkpoint: interruption_checkpoint.as_ref(),
                },
            ) {
                Ok(completion) => completion,
                Err(cockpit_repository::DeclaredVerificationHandoffError::SerializeReceipt(
                    error,
                )) => return Err(error.into()),
                Err(cockpit_repository::DeclaredVerificationHandoffError::PersistAttempt(
                    error,
                )) => return Err(anyhow::anyhow!("persist verification attempt: {error}")),
                Err(
                    cockpit_repository::DeclaredVerificationHandoffError::MissingAttemptIdentity,
                ) => return Err(anyhow::anyhow!("persisted verification attempt has no identity")),
                Err(cockpit_repository::DeclaredVerificationHandoffError::RecordEvidence {
                    error,
                    rejection_attempt_error,
                }) => {
                    if let Some(persist_error) = rejection_attempt_error {
                        eprintln!("could not persist receipt rejection attempt: {persist_error}");
                    }
                    return Err(anyhow::anyhow!("record verification evidence: {error}"));
                }
            };
            if let Some(completion) = local_run_completion {
                output["localRunCompletion"] = completion;
            }
        }
    }
    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}

fn run_isolation_manifest(
    root: &Path,
    output: Option<&PathBuf>,
    paths_file: Option<&PathBuf>,
    mask_ancestors_of: Option<&Path>,
    source_checkout_output: Option<&Path>,
) -> Result<()> {
    if let Some(source_output) = source_checkout_output {
        let source = cockpit_release::isolation_source::SourceCheckout::new(root, source_output)?;
        let write = |destination: &mut dyn std::io::Write| {
            cockpit_isolation::scan_paths_to_jsonl_with_mask(
                source.root(),
                source.paths()?,
                destination,
                source.excluded(),
            )
            .context("scan selected isolation paths")?;
            Ok(())
        };
        if let Some(path) = output {
            let mut destination = fs::File::create(path)
                .with_context(|| format!("create isolation manifest output {}", path.display()))?;
            return write(&mut destination);
        }
        return write(&mut std::io::stdout().lock());
    }
    if let Some(path) = output {
        let mut destination = fs::File::create(path)
            .with_context(|| format!("create isolation manifest output {}", path.display()))?;
        return emit_isolation_manifest(root, paths_file, mask_ancestors_of, &mut destination);
    }
    let stdout = std::io::stdout();
    let mut destination = stdout.lock();
    emit_isolation_manifest(root, paths_file, mask_ancestors_of, &mut destination)
}

fn emit_isolation_manifest<W: std::io::Write>(
    root: &Path,
    paths_file: Option<&PathBuf>,
    mask_ancestors_of: Option<&Path>,
    destination: W,
) -> Result<()> {
    if let Some(paths_file) = paths_file {
        let bytes = fs::read(paths_file)
            .with_context(|| format!("read NUL-delimited path list {}", paths_file.display()))?;
        let paths = bytes
            .split(|byte| *byte == 0)
            .filter(|path| !path.is_empty())
            .map(|path| {
                std::str::from_utf8(path)
                    .context("source manifest path list contains non-UTF-8 path")
                    .map(PathBuf::from)
            })
            .collect::<Result<Vec<_>>>()?;
        cockpit_isolation::scan_paths_to_jsonl_with_mask(
            root,
            paths,
            destination,
            mask_ancestors_of,
        )
        .context("scan selected isolation paths")?;
    } else {
        cockpit_isolation::scan_tree_to_jsonl(root, destination).context("scan isolation tree")?;
    }
    Ok(())
}

#[derive(Default)]
struct ProcessConcurrencyObservation {
    active: AtomicUsize,
    peak: AtomicUsize,
}

impl ProcessConcurrencyObservation {
    fn observe(&self, started: bool) -> std::result::Result<(), String> {
        if started {
            let active = self.active.fetch_add(1, Ordering::AcqRel).saturating_add(1);
            self.peak.fetch_max(active, Ordering::AcqRel);
            return Ok(());
        }

        self.active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                active.checked_sub(1)
            })
            .map(|_| ())
            .map_err(|_| "verification process completed without a matching start event".into())
    }

    fn peak(&self) -> usize {
        self.peak.load(Ordering::Acquire)
    }
}

fn interrupted_verification_error<'a>(
    checkpoint: Option<&cockpit_repository::VerificationRunCheckpoint>,
    runs: impl IntoIterator<Item = &'a cockpit_repository::RepositoryVerificationRun>,
    unavailable: &[(String, String)],
    unstarted: &[String],
    unvalidated_observations: &[serde_json::Value],
    phase: &str,
    message: &str,
) -> anyhow::Error {
    let receipts = runs.into_iter().map(|run| &run.receipt).collect::<Vec<_>>();
    let interruption = checkpoint
        .map(|checkpoint| {
            checkpoint.interruption_facts(&receipts, unavailable, unstarted, phase, message)
        })
        .transpose();
    let (interruption, facts_error) = match interruption {
        Ok(value) => (serde_json::json!(value), None),
        Err(error) => (serde_json::Value::Null, Some(error.to_string())),
    };
    let persisted = checkpoint
        .map(|checkpoint| {
            checkpoint.record_interrupted(&receipts, unavailable, unstarted, phase, message)
        })
        .transpose();
    let (checkpoint_value, persistence_error) = match persisted {
        Ok(value) => (serde_json::json!(value), None),
        Err(error) => (serde_json::Value::Null, Some(error.to_string())),
    };
    let output = serde_json::json!({
        "state": "partial", "passed": false, "phase": phase,
        "diagnostic": message, "completedReceipts": receipts,
        "postExecutionIdentityValidated": false,
        "unavailableNodes": unavailable.iter().map(|(node, error)| serde_json::json!({
            "nodeId": node, "executionState": "unknown", "diagnostic": error,
        })).collect::<Vec<_>>(),
        "unstartedNodes": unstarted,
        "interruption": interruption, "interruptionFactsError": facts_error,
        "unvalidatedExecutionObservations": unvalidated_observations,
        "checkpoint": checkpoint_value, "checkpointPersistenceError": persistence_error,
    });
    match serde_json::to_string_pretty(&output) {
        Ok(text) => println!("{text}"),
        Err(error) => eprintln!("could not serialize partial verification output: {error}"),
    }
    match persistence_error {
        Some(error) => {
            anyhow::anyhow!("{message}; interruption checkpoint publication failed: {error}")
        }
        None => anyhow::anyhow!("{message}"),
    }
}

fn merge_verification_runs(
    mut runs: Vec<cockpit_repository::RepositoryVerificationRun>,
) -> Option<cockpit_repository::RepositoryVerificationRun> {
    let mut merged = runs.pop()?;
    for mut run in runs {
        merged.receipt.timeout_seconds = merged
            .receipt
            .timeout_seconds
            .max(run.receipt.timeout_seconds);
        merged.receipt.results.append(&mut run.receipt.results);
        merged
            .receipt
            .execution_records
            .append(&mut run.receipt.execution_records);
        merged
            .receipt
            .receipt_candidates
            .append(&mut run.receipt.receipt_candidates);
        merged.receipt.nodes_planned += run.receipt.nodes_planned;
        merged.receipt.nodes_executed += run.receipt.nodes_executed;
        merged.receipt.nodes_reused += run.receipt.nodes_reused;
        merged.receipt.rerun_stale += run.receipt.rerun_stale;
        merged.receipt.rerun_unknown += run.receipt.rerun_unknown;
        merged.receipt.protected_nodes_executed += run.receipt.protected_nodes_executed;
        merged.receipt.protected_nodes_skipped += run.receipt.protected_nodes_skipped;
        merged.receipt.planning_elapsed_ms = merged
            .receipt
            .planning_elapsed_ms
            .max(run.receipt.planning_elapsed_ms);
        merged.receipt.execution_elapsed_ms = merged
            .receipt
            .execution_elapsed_ms
            .max(run.receipt.execution_elapsed_ms);
        merged.receipt.processes_spawned += run.receipt.processes_spawned;
        merged.receipt.max_concurrent_processes = merged
            .receipt
            .max_concurrent_processes
            .max(run.receipt.max_concurrent_processes);
        merged.receipt.process_spawn_failures += run.receipt.process_spawn_failures;
        merged.receipt.git_calls += run.receipt.git_calls;
        merged.receipt.files_read += run.receipt.files_read;
        merged.receipt.files_hashed += run.receipt.files_hashed;
        merged.receipt.elapsed_ms += run.receipt.elapsed_ms;
        merged.receipt.passed &= run.receipt.passed;
    }
    merged
        .receipt
        .results
        .sort_by(|left, right| left.node_id.cmp(&right.node_id));
    merged
        .receipt
        .execution_records
        .sort_by(|left, right| left.node_id.cmp(&right.node_id));
    Some(merged)
}

fn valid_cli_git_object_id(value: &str) -> bool {
    matches!(value.len(), 40 | 64)
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

fn concurrent_phase_elapsed(durations: impl IntoIterator<Item = u128>) -> u128 {
    durations.into_iter().max().unwrap_or_default()
}

fn select_single_provider(
    repo: &std::path::Path,
    requested: Option<AgentProviderArg>,
) -> Result<AgentProvider> {
    if let Some(provider) = requested.and_then(|value| value.provider()) {
        return Ok(provider);
    }
    let report = cockpit_agent::doctor(repo).context("inspect installed agent adapters")?;
    let installed = report
        .adapters
        .into_iter()
        .filter(|adapter| adapter.state == "installed")
        .map(|adapter| adapter.provider)
        .collect::<Vec<_>>();
    if installed.len() != 1 {
        anyhow::bail!(
            "provider selection requires exactly one installed adapter; found {}",
            installed.len()
        );
    }
    Ok(installed.into_iter().next().expect("one provider"))
}

fn parse_classification(value: &str) -> Result<DataClassification> {
    match value.to_ascii_lowercase().as_str() {
        "public" => Ok(DataClassification::Public),
        "internal" => Ok(DataClassification::Internal),
        "confidential" => Ok(DataClassification::Confidential),
        "restricted" => Ok(DataClassification::Restricted),
        "secret_prohibited" | "secret-prohibited" => Ok(DataClassification::SecretProhibited),
        _ => anyhow::bail!("unknown evidence classification: {value}"),
    }
}

fn parse_persistence(value: &str) -> Result<EvidencePersistence> {
    match value.to_ascii_lowercase().as_str() {
        "full_capture" | "full-capture" => Ok(EvidencePersistence::FullCapture),
        "redacted_capture" | "redacted-capture" => Ok(EvidencePersistence::RedactedCapture),
        "digest_only" | "digest-only" => Ok(EvidencePersistence::DigestOnly),
        "no_persistence" | "no-persistence" => Ok(EvidencePersistence::NoPersistence),
        _ => anyhow::bail!("unknown evidence persistence: {value}"),
    }
}

fn print_lifecycle_result(
    repo: &std::path::Path,
    work_item_id: &str,
    receipt: &cockpit_repository::LifecycleReceipt,
    runtime: &cockpit_protocol::RuntimeContext,
    json: bool,
    archive_delivery: bool,
    requested_language: Option<&str>,
) -> Result<()> {
    let mut output = serde_json::to_value(receipt)?;
    let mut handoff = None;
    if archive_delivery {
        match prepare_archive_outcome_delivery(
            repo,
            work_item_id,
            runtime,
            output_language(requested_language),
        ) {
            Ok(delivery) => {
                let result = cockpit_agent::deliver_prepared_outcome(
                    cockpit_agent::OutcomeDeliveryApplicationRequest {
                        repository: repo,
                        work_item_id,
                        delivery,
                        supplied_progress: None,
                    },
                )
                .map_err(|error| anyhow::anyhow!(error))?;
                if output.get("outcome").is_none() {
                    if let Some(outcome) = result.delivery.legacy_outcome.as_ref() {
                        output["outcome"] = outcome.clone();
                    } else if let Some(outcome) = result.delivery.outcome.as_ref() {
                        output["outcome"] = serde_json::to_value(outcome)?;
                    }
                }
                if !json {
                    handoff = Some(result.handoff.clone());
                }
                output["outcomeDelivery"] = serde_json::to_value(&result.delivery)?;
                output["humanHandoff"] = json!(result.handoff);
                output["assistantMessageEvents"] = serde_json::to_value(
                    cockpit_agent::assistant_message_events(&result.delivery),
                )?;
                output["deliveryReport"] = result.delivery_report_json()?;
                output["hostDeliveryMode"] = json!(result.host_delivery_mode);
                output["hostDisplayConfirmation"] = json!(result.host_display_confirmation);
                if let Some(count) = result.returned_segment_events {
                    output["returnedSegmentEvents"] = json!(count);
                }
            }
            Err(error) => {
                output["outcomeDelivery"] = json!({
                    "schemaVersion": cockpit_repository::OUTCOME_DELIVERY_SCHEMA_VERSION,
                    "workItemId": work_item_id,
                    "language": output_language(requested_language),
                    "view": cockpit_protocol::WORK_ITEM_OUTCOME_VIEW_FULL,
                    "deliveryState": "preparation_failed",
                    "hostConfirmation": "unknown",
                    "body": null,
                    "bodySummary": "Full Outcome delivery preparation failed.",
                    "segments": [],
                    "error": error.to_string(),
                    "nextAction": "Keep the archive; inspect the preparation error and retry delivery without archiving again."
                });
                output["assistantMessageEvents"] = json!([]);
                let failure_handoff = format!(
                    "Archive completed, but full Outcome delivery preparation failed: {error}"
                );
                output["humanHandoff"] = json!(failure_handoff);
                if !json {
                    handoff = Some(failure_handoff);
                }
            }
        }
    } else if !json {
        let input =
            cockpit_repository::outcome_render_input_with_runtime(repo, work_item_id, runtime)
                .context("read lifecycle Outcome handoff")?;
        output["outcome"] = input
            .legacy_outcome
            .clone()
            .unwrap_or(serde_json::to_value(&input.outcome)?);
        handoff = Some(cockpit_repository::render_full_human_outcome(
            &input,
            output_language(requested_language),
        ));
    } else {
        let input =
            cockpit_repository::outcome_render_input_with_runtime(repo, work_item_id, runtime)
                .context("read lifecycle Outcome JSON")?;
        output["outcome"] = input
            .legacy_outcome
            .clone()
            .unwrap_or(serde_json::to_value(&input.outcome)?);
    }
    println!("{}", serde_json::to_string_pretty(&output)?);
    if let Some(handoff) = handoff {
        eprintln!("{handoff}");
    }
    Ok(())
}

fn emit_blocked_lifecycle_handoff(
    repo: &std::path::Path,
    work_item_id: &str,
    runtime: &cockpit_protocol::RuntimeContext,
    requested_language: Option<&str>,
) {
    if let Ok(input) =
        cockpit_repository::outcome_render_input_with_runtime(repo, work_item_id, runtime)
    {
        eprintln!(
            "{}",
            cockpit_repository::render_human_outcome(&input, output_language(requested_language),)
        );
    }
}

fn next_admitted_work_item_action(
    repo: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value> {
    let status =
        cockpit_repository::work_item_status_snapshot_with_runtime(repo, work_item_id, runtime)
            .context("refresh Runtime action admission after Contract amendment")?;
    let status = serde_json::to_value(status).context("serialize Work Item status")?;
    Ok(status
        .pointer("/actionExplanation/recommendedAction")
        .cloned()
        .unwrap_or(serde_json::Value::Null))
}

fn require_compatible(
    repo: &std::path::Path,
    runtime: &cockpit_protocol::RuntimeContext,
) -> Result<()> {
    if !["cockpit.toml", "project.json", "agent-interface.json"]
        .iter()
        .all(|name| repo.join(".ai").join(name).is_file())
    {
        return Ok(());
    }
    let report = cockpit_repository::compatibility_report(repo, runtime)
        .context("read repository compatibility")?;
    if report.state != "COMPATIBLE" {
        anyhow::bail!(
            "repository compatibility is {}; run ai-cockpit migrate plan --repo <repository> and apply the reviewed migration before continuing",
            report.state
        );
    }
    Ok(())
}

fn cli_gitlab_observation(
    repo: &std::path::Path,
    iid: std::num::NonZeroU64,
    runtime: &cockpit_protocol::RuntimeContext,
    gitlab_host: Option<&cockpit_agent::gitlab_observation::GitlabObservationHost<'_>>,
) -> Result<serde_json::Value> {
    require_compatible(repo, runtime)?;
    Ok(cockpit_agent::gitlab_observation::observe_host_merge(
        repo,
        iid,
        gitlab_host,
    ))
}

fn select_auto_provider(repo: &std::path::Path) -> Result<AgentProvider> {
    let candidates = cockpit_agent::detect_providers(repo)
        .context("detect agent surfaces")?
        .into_iter()
        .filter(|item| item.state == "available" && item.conflict.is_none())
        .collect::<Vec<_>>();
    let targets = candidates
        .iter()
        .map(|item| item.target.clone())
        .collect::<std::collections::BTreeSet<_>>();
    if targets.len() == 1 {
        if let Some(item) = candidates
            .iter()
            .find(|item| item.provider == AgentProvider::Codex)
        {
            return Ok(item.provider.clone());
        }
        if let Some(item) = candidates.into_iter().next() {
            return Ok(item.provider);
        }
    }
    anyhow::bail!(
        "--provider auto requires one unambiguous safe surface; found {} (choose an explicit provider)",
        targets.len()
    )
}

fn agent_exit_code(state: &str) -> i32 {
    match state {
        "VERIFIED" | "CONNECTED" => AgentExitCode::Ready.code(),
        "DEGRADED" | "ATTACHED" | "DISCOVERY_AVAILABLE" | "ADAPTER_INSTALLED" => {
            AgentExitCode::Degraded.code()
        }
        "UNATTACHED" => AgentExitCode::ConfigurationError.code(),
        "CONFLICT" => AgentExitCode::InterventionRequired.code(),
        _ => AgentExitCode::ConfigurationError.code(),
    }
}

fn contains_runtime_code(path: &std::path::Path) -> bool {
    std::fs::read_dir(path)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .any(|entry| {
            let child = entry.path();
            if child.is_dir() {
                contains_runtime_code(&child)
            } else {
                matches!(
                    child.extension().and_then(|extension| extension.to_str()),
                    Some("rs" | "py")
                ) || child.file_name().is_some_and(|name| name == "Makefile.ai")
            }
        })
}

#[cfg(test)]
mod tests {
    use super::{
        CapabilityCommand, Cli, CommandKind, WorkItemCommand, concurrent_phase_elapsed,
        merge_verification_runs, record_ordinary_cleanup_command,
    };
    use clap::{CommandFactory, Parser};
    use cockpit_core::Digest;
    use cockpit_protocol::{
        RuntimeContext, WORK_ITEM_OUTCOME_CANONICAL_DELIVERY,
        WORK_ITEM_OUTCOME_CANONICAL_DISPLAY_TIMEZONE, WORK_ITEM_OUTCOME_CANONICAL_JSON,
        WORK_ITEM_OUTCOME_CANONICAL_LANGUAGE, WORK_ITEM_OUTCOME_CANONICAL_VIEW,
        WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID, WORK_ITEM_OUTCOME_CLI_DELIVERY,
        WORK_ITEM_OUTCOME_CLI_DISPLAY_TIMEZONE, WORK_ITEM_OUTCOME_CLI_JSON,
        WORK_ITEM_OUTCOME_CLI_LANGUAGE, WORK_ITEM_OUTCOME_CLI_VIEW,
        WORK_ITEM_OUTCOME_CLI_WORK_ITEM_ID, work_item_outcome_interface_description,
        work_item_outcome_parameter_spec_by_canonical,
    };
    use std::{fs, path::Path, process::Command};
    use tempfile::tempdir;

    fn audit_public_help(root: clap::Command) -> (usize, Vec<String>) {
        fn declared_nodes(
            node: &clap::Command,
            path: Vec<String>,
            nodes: &mut Vec<Vec<String>>,
            issues: &mut Vec<String>,
        ) {
            if node.is_hide_set() {
                return;
            }
            let label = path.join(" ");
            nodes.push(path.clone());
            let about = node.get_long_about().or_else(|| node.get_about());
            if about.is_none_or(|about| about.to_string().trim().is_empty()) {
                issues.push(format!("{label}: missing command description"));
            }
            for argument in node.get_arguments().filter(|arg| !arg.is_hide_set()) {
                let help = argument.get_long_help().or_else(|| argument.get_help());
                if help.is_none_or(|help| help.to_string().trim().is_empty()) {
                    issues.push(format!("{label}: missing help for {}", argument.get_id()));
                }
            }
            for child in node.get_subcommands() {
                let mut child_path = path.clone();
                child_path.push(child.get_name().into());
                declared_nodes(child, child_path, nodes, issues);
            }
        }
        let mut nodes = Vec::new();
        let mut issues = Vec::new();
        declared_nodes(&root, vec![root.get_name().into()], &mut nodes, &mut issues);
        let mut built = root.clone();
        built.build();
        fn listing<'a>(text: &'a str, spelling: &str) -> Option<&'a str> {
            text.lines().find(|line| {
                if !line.starts_with("  ") {
                    return false;
                }
                if spelling.starts_with('-') && !line.trim_start().starts_with('-') {
                    return false;
                }
                line.trim_start()
                    .split("  ")
                    .next()
                    .unwrap_or_default()
                    .split(|character: char| {
                        character.is_whitespace() || ",<>[]".contains(character)
                    })
                    .any(|token| token.eq_ignore_ascii_case(spelling))
            })
        }
        fn listing_block(text: &str, spelling: &str) -> Option<String> {
            let row = listing(text, spelling)?;
            let indent = row.len() - row.trim_start().len();
            let mut lines = text.lines().skip_while(|line| *line != row);
            let mut block = lines.next()?.to_owned();
            for line in lines {
                if !line.trim().is_empty() && line.len() - line.trim_start().len() <= indent {
                    break;
                }
                block.push('\n');
                block.push_str(line);
            }
            Some(block)
        }
        fn normalized(text: &str) -> String {
            text.split_whitespace().collect::<Vec<_>>().join(" ")
        }
        fn has_description(text: &str, expected: Option<&clap::builder::StyledStr>) -> bool {
            expected.is_some_and(|expected| {
                let expected = normalized(&expected.to_string());
                !expected.is_empty() && normalized(text).contains(&expected)
            })
        }
        fn rendered_aliases(text: &str) -> Vec<String> {
            let text = normalized(text);
            text.split_once("[aliases: ")
                .or_else(|| text.split_once("[alias: "))
                .map(|(_, values)| {
                    values
                        .split(']')
                        .next()
                        .unwrap_or_default()
                        .split(',')
                        .map(|value| value.trim().to_owned())
                        .collect()
                })
                .unwrap_or_default()
        }
        fn node_at<'a>(root: &'a clap::Command, path: &[String]) -> &'a clap::Command {
            path.iter().skip(1).fold(root, |node, part| {
                node.find_subcommand(part).expect("declared canonical node")
            })
        }
        for path in &nodes {
            let effective = node_at(&built, path);
            for flag in ["-h", "--help"] {
                let mut argv = path.clone();
                argv.push(flag.into());
                match root.clone().try_get_matches_from(argv) {
                    Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
                        let text = error.to_string();
                        let about = if flag == "-h" {
                            effective.get_about().or_else(|| effective.get_long_about())
                        } else {
                            effective.get_long_about().or_else(|| effective.get_about())
                        };
                        if !has_description(&text, about) {
                            issues.push(format!(
                                "{} {flag}: missing rendered command description",
                                path.join(" ")
                            ));
                        }
                        for argument in effective.get_arguments() {
                            let spelling = argument
                                .get_long()
                                .map(|value| format!("--{value}"))
                                .or_else(|| argument.get_short().map(|value| format!("-{value}")))
                                .unwrap_or_else(|| argument.get_id().to_string());
                            let hidden = argument.is_hide_set()
                                || (flag == "-h" && argument.is_hide_short_help_set())
                                || (flag == "--help" && argument.is_hide_long_help_set());
                            let shown = listing(&text, &spelling).is_some();
                            if shown == hidden {
                                issues.push(format!(
                                    "{} {flag}: {} argument {spelling}",
                                    path.join(" "),
                                    if hidden {
                                        "leaked hidden"
                                    } else {
                                        "missing rendered"
                                    }
                                ));
                            }
                            if !hidden {
                                let block = listing_block(&text, &spelling).unwrap_or_default();
                                let help = if flag == "-h" {
                                    argument.get_help().or_else(|| argument.get_long_help())
                                } else {
                                    argument.get_long_help().or_else(|| argument.get_help())
                                };
                                if !has_description(&block, help) {
                                    issues.push(format!(
                                        "{} {flag}: missing rendered help for {spelling}",
                                        path.join(" ")
                                    ));
                                }
                                let aliases = rendered_aliases(&block);
                                let visible_long =
                                    argument.get_visible_aliases().unwrap_or_default();
                                let visible_short =
                                    argument.get_visible_short_aliases().unwrap_or_default();
                                let declared = argument
                                    .get_all_aliases()
                                    .unwrap_or_default()
                                    .into_iter()
                                    .map(|alias| {
                                        (format!("--{alias}"), visible_long.contains(&alias))
                                    })
                                    .chain(
                                        argument
                                            .get_all_short_aliases()
                                            .unwrap_or_default()
                                            .into_iter()
                                            .map(|alias| {
                                                (
                                                    format!("-{alias}"),
                                                    visible_short.contains(&alias),
                                                )
                                            }),
                                    );
                                for (alias, visible) in declared {
                                    if aliases.contains(&alias) != visible {
                                        issues.push(format!(
                                            "{} {flag}: {} argument alias {alias}",
                                            path.join(" "),
                                            if visible {
                                                "missing visible"
                                            } else {
                                                "leaked hidden"
                                            }
                                        ));
                                    }
                                }
                            }
                        }
                        for child in effective.get_subcommands() {
                            let row = listing(&text, child.get_name());
                            if row.is_some() == child.is_hide_set() {
                                issues.push(format!(
                                    "{} {flag}: {} subcommand {}",
                                    path.join(" "),
                                    if child.is_hide_set() {
                                        "leaked hidden"
                                    } else {
                                        "missing rendered"
                                    },
                                    child.get_name()
                                ));
                            }
                            if !child.is_hide_set() {
                                let block =
                                    listing_block(&text, child.get_name()).unwrap_or_default();
                                if !has_description(
                                    &block,
                                    child.get_about().or_else(|| child.get_long_about()),
                                ) {
                                    issues.push(format!(
                                        "{} {flag}: missing rendered subcommand description {}",
                                        path.join(" "),
                                        child.get_name()
                                    ));
                                }
                                let aliases = rendered_aliases(&block);
                                for alias in child.get_visible_aliases() {
                                    if !aliases.iter().any(|value| value == alias) {
                                        issues.push(format!(
                                            "{} {flag}: missing visible alias {alias}",
                                            path.join(" ")
                                        ));
                                    }
                                }
                                for alias in child.get_aliases() {
                                    if aliases.iter().any(|value| value == alias) {
                                        issues.push(format!(
                                            "{} {flag}: leaked hidden alias {alias}",
                                            path.join(" ")
                                        ));
                                    }
                                }
                            }
                        }
                        for private in [
                            "__verification-supervisor",
                            "__composition-supervisor",
                            "__portable-source-observe",
                            "__portable-native-publish",
                        ] {
                            if text.contains(private) {
                                issues.push(format!(
                                    "{}: leaked private helper {private}",
                                    path.join(" ")
                                ));
                            }
                        }
                    }
                    other => issues.push(format!(
                        "{} {flag}: expected DisplayHelp, got {other:?}",
                        path.join(" ")
                    )),
                }
            }
            for depth in 1..path.len() {
                let command = node_at(&built, &path[..=depth]);
                for alias in command.get_all_aliases() {
                    let mut argv = path.clone();
                    argv[depth] = alias.into();
                    argv.push("--help".into());
                    match root.clone().try_get_matches_from(argv) {
                        Err(error) if error.kind() == clap::error::ErrorKind::DisplayHelp => {
                            let mut canonical = path.clone();
                            canonical.push("--help".into());
                            let expected = root
                                .clone()
                                .try_get_matches_from(canonical)
                                .expect_err("help");
                            if error.to_string() != expected.to_string() {
                                issues.push(format!(
                                    "{}: alias {alias} renders a different command",
                                    path.join(" ")
                                ));
                            }
                        }
                        other => issues.push(format!(
                            "{}: alias {alias} failed: {other:?}",
                            path.join(" ")
                        )),
                    }
                }
            }
        }
        (nodes.len(), issues)
    }

    #[test]
    fn public_help_covers_every_public_command_and_authored_argument() {
        super::run_cli_parser_test(check_every_public_command_and_authored_argument_has_help);
    }

    fn check_every_public_command_and_authored_argument_has_help() {
        let (count, issues) = audit_public_help(crate::public_help::root());
        assert!(count > 0, "the dynamic inventory must not be empty");
        assert!(
            issues.is_empty(),
            "{} public nodes; help defects:\n{}",
            count,
            issues.join("\n")
        );
    }

    #[test]
    fn help_audit_detects_new_undocumented_members_without_fixed_counts() {
        let documented = clap::Command::new("fixture")
            .about("Documented public root")
            .arg(
                clap::Arg::new("global")
                    .long("global")
                    .global(true)
                    .help("Documented global option"),
            )
            .subcommand(clap::Command::new("child").about("Documented child"))
            .subcommand(
                clap::Command::new("hidden")
                    .hide(true)
                    .subcommand(clap::Command::new("not-public")),
            );
        let (count, issues) = audit_public_help(documented.clone());
        assert_eq!(count, 2);
        assert!(issues.is_empty(), "{issues:?}");
        let (_, issues) = audit_public_help(
            documented
                .clone()
                .subcommand(clap::Command::new("new-command")),
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue == "fixture new-command: missing command description")
        );
        let (_, issues) =
            audit_public_help(documented.arg(clap::Arg::new("new-option").long("new-option")));
        assert!(
            issues
                .iter()
                .any(|issue| issue == "fixture: missing help for new-option")
        );
    }

    #[test]
    fn help_audit_detects_rendering_omissions() {
        let documented = clap::Command::new("fixture")
            .about("Documented root")
            .arg(
                clap::Arg::new("visible")
                    .long("visible")
                    .help("Visible option"),
            )
            .subcommand(clap::Command::new("child").about("Visible child"));
        for (template, member) in [
            ("{name}\n{usage}\n{about}\n{subcommands}", "--visible"),
            ("{name}\n{usage}\n{about}\n{options}", "child"),
        ] {
            let (_, issues) = audit_public_help(documented.clone().help_template(template));
            assert!(
                issues.iter().any(|issue| issue.contains(member)),
                "missing rendered member {member} was not detected: {issues:?}"
            );
        }
    }

    #[test]
    fn help_audit_does_not_mistake_description_references_for_option_rows() {
        let fixture = clap::Command::new("fixture")
            .about("Documented root")
            .arg(
                clap::Arg::new("receipt")
                    .long("receipt")
                    .help("Read this when --validate-receipt is set"),
            )
            .arg(
                clap::Arg::new("validate-receipt")
                    .long("validate-receipt")
                    .help("Validate the receipt"),
            );
        let (_, issues) = audit_public_help(fixture);
        assert!(issues.is_empty(), "{issues:?}");
    }

    #[test]
    fn help_audit_detects_missing_rendered_descriptions_with_names_preserved() {
        let fixture = clap::Command::new("fixture")
            .about("Distinct short root description")
            .long_about("Distinct long root description")
            .arg(clap::Arg::new("public").long("public")
                .help("Distinct short option description")
                .long_help("Distinct long option description"))
            .subcommand(clap::Command::new("child")
                .about("Distinct short child description")
                .long_about("Distinct long child description"))
            .help_template("{name}\nUsage: {usage}\nOptions:\n  --public\n  -h, --help\nCommands:\n  child\n  help\n");
        let (_, issues) = audit_public_help(fixture);
        for view in ["-h", "--help"] {
            for missing in [
                "command description",
                "help for --public",
                "subcommand description child",
            ] {
                assert!(
                    issues.iter().any(
                        |issue| issue == &format!("fixture {view}: missing rendered {missing}")
                    ),
                    "rendered description omission escaped: {view} / {missing}: {issues:?}"
                );
            }
        }
    }

    #[test]
    fn help_audit_checks_view_specific_text_and_each_argument_alias() {
        let fixture = clap::Command::new("fixture")
            .about("Distinct short root text")
            .long_about("Distinct long root text")
            .arg(
                clap::Arg::new("alpha")
                    .long("alpha")
                    .short('a')
                    .visible_short_alias('b')
                    .short_alias('c')
                    .visible_alias("alpha-alt")
                    .alias("alpha-private")
                    .help("Distinct short alpha text")
                    .long_help("Distinct long alpha text"),
            )
            .arg(
                clap::Arg::new("beta")
                    .long("beta")
                    .visible_aliases(["beta-one", "beta-two"])
                    .help("Distinct beta text"),
            );
        let (_, issues) = audit_public_help(fixture.clone());
        assert!(issues.is_empty(), "{issues:?}");
        for (alpha, beta) in [
            ("-b", "--beta-one"),
            ("--alpha-alt", "--beta-two"),
            ("--alpha-private", "--beta"),
        ] {
            let parsed = fixture
                .clone()
                .try_get_matches_from(["fixture", alpha, "A", beta, "B"])
                .expect("declared aliases preserve the canonical argument identity");
            assert_eq!(
                parsed.get_one::<String>("alpha").map(String::as_str),
                Some("A")
            );
            assert_eq!(
                parsed.get_one::<String>("beta").map(String::as_str),
                Some("B")
            );
        }
        let (_, issues) = audit_public_help(
            fixture
                .clone()
                .help_template("{name}\nDistinct long root text\n{usage}\n{options}\n"),
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue == "fixture -h: missing rendered command description"),
            "{issues:?}"
        );
        assert!(
            !issues
                .iter()
                .any(|issue| issue == "fixture --help: missing rendered command description"),
            "{issues:?}"
        );
        let (_, issues) = audit_public_help(
            fixture
                .clone()
                .mut_arg("alpha", |argument| argument.help("")),
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue == "fixture -h: missing rendered help for --alpha"),
            "{issues:?}"
        );
        assert!(
            !issues
                .iter()
                .any(|issue| issue == "fixture --help: missing rendered help for --alpha"),
            "{issues:?}"
        );
        for annotation in ["", "[aliases: -b, --alpha-alt, -c, --alpha-private]"] {
            let (_, issues) = audit_public_help(fixture.clone().help_template(format!(
                "{{name}}\n{{about}}\nOptions:\n  -a, --alpha <ALPHA>  Distinct short alpha text {annotation}\n  --beta <BETA>  Distinct beta text [aliases: --beta-one, --beta-two]\n  -h, --help  Print help\n"
            )));
            for alias in if annotation.is_empty() {
                [
                    "missing visible argument alias -b",
                    "missing visible argument alias --alpha-alt",
                ]
            } else {
                [
                    "leaked hidden argument alias -c",
                    "leaked hidden argument alias --alpha-private",
                ]
            } {
                assert!(
                    issues.iter().any(|issue| issue.ends_with(alias)),
                    "{alias}: {issues:?}"
                );
            }
        }
    }

    #[test]
    fn help_audit_covers_effective_globals_aliases_and_hidden_members() {
        let documented = clap::Command::new("fixture")
            .version("1.2.3")
            .about("Documented root")
            .arg(
                clap::Arg::new("global")
                    .long("global")
                    .global(true)
                    .visible_alias("global-alt")
                    .alias("global-private")
                    .help("Documented global option"),
            )
            .arg(
                clap::Arg::new("hidden-option")
                    .long("hidden-option")
                    .hide(true),
            )
            .subcommand(
                clap::Command::new("child")
                    .about("Documented child")
                    .visible_alias("c")
                    .alias("private-child-alias"),
            )
            .subcommand(clap::Command::new("hidden-child").hide(true));
        let (_, issues) = audit_public_help(documented.clone());
        assert!(issues.is_empty(), "{issues:?}");
        for alias in ["c", "private-child-alias"] {
            let matches = documented
                .clone()
                .try_get_matches_from(["fixture", "--global-alt", "value", alias])
                .expect("aliases select the canonical command without dispatch");
            assert_eq!(matches.subcommand_name(), Some("child"));
            assert_eq!(
                matches.get_one::<String>("global").map(String::as_str),
                Some("value")
            );
        }
        let help = |path: &[&str]| {
            documented
                .clone()
                .try_get_matches_from(path.iter().copied().chain(["--help"]))
                .expect_err("help")
                .to_string()
        };
        let root = help(&["fixture"]);
        let child = help(&["fixture", "child"]);
        for text in [&root, &child] {
            assert!(text.contains("--global"));
            assert!(text.contains("global-alt"));
            assert!(!text.contains("global-private"));
            assert!(!text.contains("hidden-option"));
        }
        assert!(root.contains("[alias: c]"));
        assert!(!root.contains("private-child-alias"));
        assert!(!root.contains("hidden-child"));
        assert!(root.contains("--help") && root.contains("--version"));
        let version = documented
            .clone()
            .try_get_matches_from(["fixture", "--version"])
            .expect_err("version does not dispatch");
        assert_eq!(version.kind(), clap::error::ErrorKind::DisplayVersion);
        let mut missing_global = documented.clone();
        *missing_global.find_subcommand_mut("child").expect("child") = clap::Command::new("child")
            .about("Documented child")
            .help_template("{name}\n{usage}\n{about}");
        let (_, issues) = audit_public_help(missing_global);
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("fixture child") && issue.contains("--global")),
            "{issues:?}"
        );
        let (_, issues) = audit_public_help(documented.clone().after_help(
            "  --hidden-option  leaked private option\n  hidden-child  leaked private command",
        ));
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("leaked hidden argument --hidden-option")),
            "{issues:?}"
        );
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("leaked hidden subcommand hidden-child")),
            "{issues:?}"
        );
        let (_, issues) = audit_public_help(documented.help_template(
            "{name}\n{usage}\n{options}\nCommands:\n  child  Alias metadata omitted",
        ));
        assert!(
            issues
                .iter()
                .any(|issue| issue.contains("missing visible alias c")),
            "{issues:?}"
        );
    }

    #[test]
    fn help_describes_report_output_and_repeated_revalidation_references() {
        super::run_cli_parser_test(
            check_help_describes_report_output_and_repeated_revalidation_references,
        );
    }

    fn check_help_describes_report_output_and_repeated_revalidation_references() {
        let help = |path: &[&str]| {
            let error = Cli::command()
                .try_get_matches_from(path.iter().copied().chain(["--help"]))
                .expect_err("help does not dispatch a command");
            assert_eq!(error.kind(), clap::error::ErrorKind::DisplayHelp);
            error
                .to_string()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        };
        let gate = help(&["ai-cockpit", "gate"]);
        assert!(gate.contains("output path, relative to --repo"));
        assert!(gate.contains("Overwrites an existing file; paths inside .ai are rejected"));
        let revalidate = help(&["ai-cockpit", "work-item", "revalidate-archived"]);
        assert!(revalidate.contains("Evidence reference; repeat --evidence-ref"));
        assert!(revalidate.contains("Exact policy identifier; repeat --policy-ref"));
        let parsed = Cli::try_parse_from([
            "ai-cockpit",
            "work-item",
            "revalidate-archived",
            "--repo",
            ".",
            "--id",
            "WI-PREVIOUS",
            "--successor",
            "WI-CURRENT",
            "--reason",
            "fixture",
            "--actor",
            "agent:fixture",
            "--authority-source",
            "fixture-only",
            "--resume-condition",
            "explicit fixture",
            "--evidence-ref",
            "one,two",
            "--evidence-ref",
            "three",
            "--policy-ref",
            "alpha,beta",
            "--policy-ref",
            "gamma",
        ])
        .expect("existing repeated-argument semantics");
        let CommandKind::WorkItem {
            command:
                WorkItemCommand::RevalidateArchived {
                    evidence_ref,
                    policy_ref,
                    ..
                },
        } = parsed.command
        else {
            panic!("exact command")
        };
        assert_eq!(evidence_ref, ["one,two", "three"]);
        assert_eq!(policy_ref, ["alpha,beta", "gamma"]);
    }

    #[test]
    fn aggregate_receipt_reports_the_longest_node_deadline() {
        let directory = tempfile::tempdir().expect("fixture root");
        std::fs::create_dir_all(directory.path().join("src")).expect("source directory");
        std::fs::write(
            directory.path().join("Cargo.toml"),
            "[package]\nname = \"aggregate-timeout-fixture\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .expect("manifest");
        std::fs::write(directory.path().join("src/lib.rs"), "pub fn fixture() {}\n")
            .expect("source");
        assert!(
            Command::new("git")
                .arg("init")
                .arg("-q")
                .current_dir(directory.path())
                .status()
                .expect("git init")
                .success()
        );
        let request = |node_id: &str, program: &str, args: Vec<String>| {
            cockpit_repository::RepositoryVerificationRequest {
                node_id: node_id.into(),
                program: program.into(),
                args,
                scope: vec!["**".into()],
                stage: "task".into(),
                runner: "local".into(),
                runtime_digest: Digest::sha256_bytes(b"aggregate-test-runtime").to_string(),
                base_commit: None,
                workers: 1,
                work_item_id: None,
                timeout_seconds: None,
                policy: cockpit_repository::RepositoryVerificationPolicy::NeverReuse,
            }
        };
        let package = cockpit_repository::run_repository_verification(
            directory.path(),
            &request(
                "package",
                "cargo",
                vec![
                    "test".into(),
                    "--package".into(),
                    "aggregate-timeout-fixture".into(),
                ],
            ),
        )
        .expect("package verification");
        let other = cockpit_repository::run_repository_verification(
            directory.path(),
            &request("other", "rustc", vec!["--version".into()]),
        )
        .expect("non-package verification");
        assert_eq!(package.receipt.timeout_seconds, Some(600));
        assert_eq!(other.receipt.timeout_seconds, Some(300));
        let merged = merge_verification_runs(vec![package, other]).expect("aggregate receipt");
        assert_eq!(merged.receipt.timeout_seconds, Some(600));
        assert_eq!(merged.receipt.execution_records.len(), 2);
    }

    #[test]
    fn concurrent_phase_telemetry_uses_wall_time_instead_of_summed_worker_time() {
        assert_eq!(concurrent_phase_elapsed([1_000, 1_200]), 1_200);
        assert_eq!(concurrent_phase_elapsed([]), 0);
    }

    #[test]
    fn declared_verification_parser_preserves_environment_prefix_without_shell_evaluation() {
        assert_eq!(
            cockpit_protocol::parse_verification_argv(
                "CARGO_INCREMENTAL=0 CARGO_TARGET_DIR=/tmp/verify cargo test --locked",
            )
            .expect("parse declaration"),
            (
                "env".into(),
                vec![
                    "CARGO_INCREMENTAL=0".into(),
                    "CARGO_TARGET_DIR=/tmp/verify".into(),
                    "cargo".into(),
                    "test".into(),
                    "--locked".into(),
                ],
            )
        );
    }

    #[test]
    fn declared_verification_parser_rejects_shell_syntax() {
        let error = cockpit_protocol::parse_verification_argv("cargo test | tee result.log")
            .expect_err("shell pipeline must be rejected before spawn");
        assert!(error.to_string().contains("not a supported argv command"));
    }

    #[test]
    fn archived_recovery_reads_declared_commands_from_the_archive_contract() {
        let repository = tempdir().expect("isolated repository fixture");
        let repository_root = repository.path();
        let work_item_id = "WI-TEST-ARCHIVED-VERIFICATION-DECLARATIONS";
        let archived_directory = repository_root.join(".ai/work-items/archive");
        fs::create_dir_all(&archived_directory).expect("archived fixture directory");
        let contract = serde_json::json!({
            "protocolVersion": 1,
            "repositoryId": "fixture-repository",
            "workItemId": work_item_id,
            "intent": "Verify archived declaration parsing",
            "goal": "Keep archived declarations readable without repository history",
            "scope": [],
            "outOfScope": [],
            "risk": "normal",
            "authority": "isolated test fixture",
            "acceptanceCriteria": [],
            "requiredEvidenceClasses": [],
            "baseRevision": "0000000000000000000000000000000000000000",
            "projectProfileDigest": Digest::sha256_bytes(b"fixture profile").to_string(),
            "repositorySnapshotDigest": Digest::sha256_bytes(b"fixture snapshot").to_string(),
            "verification": [
                "cargo test --locked --workspace",
                "python3 checks/verify.py --repo <repo>"
            ]
        });
        fs::write(
            archived_directory.join(format!("{work_item_id}.contract.json")),
            serde_json::to_vec_pretty(&contract).expect("serialize fixture Contract"),
        )
        .expect("write isolated archived Contract fixture");

        let canonical_root = repository_root
            .canonicalize()
            .expect("canonical fixture root");
        let archived = cockpit_repository::resolve_declared_verification_commands(
            repository_root,
            work_item_id,
            true,
        )
        .expect("archived Contract verification declarations")
        .commands;
        assert!(
            archived.iter().any(|command| {
                command.program == "cargo"
                    && command
                        .args
                        .iter()
                        .any(|argument| argument == "--workspace")
            }),
            "archived recovery must retain the workspace verification declaration: {archived:?}"
        );
        assert!(
            archived.iter().any(|command| {
                command.program == "python3"
                    && command
                        .args
                        .iter()
                        .any(|argument| argument == &canonical_root.to_string_lossy())
            }),
            "the repository placeholder must be resolved against the explicit repo root: {archived:?}"
        );

        let active_error = cockpit_repository::resolve_declared_verification_commands(
            repository_root,
            work_item_id,
            false,
        )
        .expect_err("the predecessor must not regain an active Contract");
        assert!(active_error.to_string().contains("active"));
    }

    #[test]
    fn gitlab_cli_observation_binds_the_injected_host_to_the_parsed_request() {
        super::run_cli_parser_test(check_gitlab_cli_observation_host_binding);
    }

    fn check_gitlab_cli_observation_host_binding() {
        use cockpit_agent::gitlab_observation::{
            GitlabMergeBinding, GitlabObservationHost, GitlabProjectRefSubject,
            GitlabProjectRefWitness, GitlabProjectScope, GitlabQueryFailure, GitlabReadOnlyQuery,
            GitlabRefObservation, GitlabRefVisibility, GitlabSynchronizationBinding,
        };
        use std::cell::Cell;
        use std::process::Command;

        const ORIGIN: &str = "https://gitlab.example.invalid";
        #[derive(Clone, Copy)]
        enum RefCase {
            Present,
            DifferentHead,
            Absent,
            Incomplete,
            WrongRef,
            WrongProject,
            WrongIdentity,
            Failed,
        }
        struct Query<'a> {
            repo: &'a std::path::Path,
            source: &'a str,
            result: &'a str,
            sync_head: &'a str,
            sync_result: &'a str,
            reads: Cell<usize>,
            ref_case: Cell<RefCase>,
        }
        impl GitlabReadOnlyQuery for Query<'_> {
            fn authenticated_origin(&self) -> &str {
                ORIGIN
            }

            fn authenticated_principal(&self) -> Option<&str> {
                Some("fixture-reader")
            }

            fn observe_project_ref<'a>(
                &'a self,
                subject: GitlabProjectRefSubject<'a>,
            ) -> Result<GitlabProjectRefWitness<'a>, GitlabQueryFailure> {
                assert_eq!(self.reads.get() % 4, 0);
                assert_eq!(subject.project_id, 11);
                assert_eq!(subject.full_ref, "refs/heads/sync");
                assert_eq!(subject.source.merge_request_iid, 7);
                assert_eq!(subject.source.result_sha, self.result);
                assert_eq!(subject.synchronization.merge_request_iid, 9);
                assert_eq!(subject.synchronization.result_sha, self.sync_result);
                assert_eq!(subject.sync_landing_base, self.result);
                let mut witness = GitlabProjectRefWitness {
                    subject,
                    principal: "fixture-reader",
                    visibility: GitlabRefVisibility::VerifiedCompleteExactRef,
                    observation: GitlabRefObservation::Absent,
                };
                match self.ref_case.get() {
                    RefCase::Present | RefCase::DifferentHead | RefCase::Absent => {
                        let output = Command::new("git")
                            .current_dir(self.repo)
                            .env("GIT_ALLOW_PROTOCOL", "file")
                            .args(["ls-remote", "--exit-code", "--refs", ".", subject.full_ref])
                            .output()
                            .unwrap();
                        witness.observation = match self.ref_case.get() {
                            RefCase::Present | RefCase::DifferentHead => {
                                let expected = if matches!(self.ref_case.get(), RefCase::Present) {
                                    self.sync_head
                                } else {
                                    self.source
                                };
                                assert!(output.status.success(), "{output:?}");
                                assert_eq!(
                                    String::from_utf8(output.stdout).unwrap(),
                                    format!("{expected}\t{}\n", subject.full_ref)
                                );
                                GitlabRefObservation::Present(expected)
                            }
                            _ => {
                                assert_eq!(output.status.code(), Some(2));
                                assert!(output.stdout.is_empty());
                                GitlabRefObservation::Absent
                            }
                        };
                    }
                    RefCase::Incomplete => witness.visibility = GitlabRefVisibility::Unverified,
                    RefCase::WrongRef => witness.subject.full_ref = "refs/heads/feature",
                    RefCase::WrongProject => witness.subject.project_id = 9,
                    RefCase::WrongIdentity => witness.principal = "other-reader",
                    RefCase::Failed => return Err(GitlabQueryFailure),
                }
                Ok(witness)
            }

            fn get_without_redirects(&self, path: &str) -> Result<Vec<u8>, GitlabQueryFailure> {
                self.reads.set(self.reads.get() + 1);
                let response = match path {
                    "/api/v4/projects/9/merge_requests/7" => serde_json::json!({
                        "project_id": 9, "target_project_id": 9, "source_project_id": 11,
                        "iid": 7, "source_branch": "feature", "target_branch": "develop", "state": "merged",
                        "sha": self.source, "diff_refs": {"head_sha": self.source},
                        "merge_commit_sha": self.result, "squash_commit_sha": null,
                    }),
                    "/api/v4/projects/9/merge_requests/9" => serde_json::json!({
                        "project_id": 9, "target_project_id": 9, "source_project_id": 11,
                        "iid": 9, "source_branch": "sync", "target_branch": "develop",
                        "state": "merged", "sha": self.sync_head,
                        "diff_refs": {"head_sha": self.sync_head},
                        "merge_commit_sha": self.sync_result, "squash_commit_sha": null,
                    }),
                    "/api/v4/projects/9/repository/branches/develop" => serde_json::json!({
                        "name": "develop", "commit": {"id": self.sync_result},
                    }),
                    _ => return Err(GitlabQueryFailure),
                };
                Ok(serde_json::to_vec(&response).unwrap())
            }
        }

        let directory = tempfile::tempdir().unwrap();
        let repo = directory.path();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                    "-c",
                    "commit.gpgSign=false",
                ])
                .args(args)
                .current_dir(repo)
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        git(&["init", "-qb", "develop"]);
        git(&["commit", "--allow-empty", "-qm", "base"]);
        let source_base = git(&["rev-parse", "HEAD"]);
        git(&["checkout", "-qb", "feature"]);
        git(&["commit", "--allow-empty", "-qm", "reviewed"]);
        let source = git(&["rev-parse", "HEAD"]);
        git(&["checkout", "-q", "develop"]);
        git(&["merge", "--no-ff", "-qm", "merged", "feature"]);
        let result = git(&["rev-parse", "HEAD"]);
        git(&["checkout", "-qb", "sync", &source]);
        git(&["commit", "--allow-empty", "-qm", "reviewed synchronization"]);
        let sync_head = git(&["rev-parse", "HEAD"]);
        git(&["checkout", "-q", "develop"]);
        git(&["merge", "--no-ff", "-qm", "synchronized", "sync"]);
        let sync_result = git(&["rev-parse", "HEAD"]);
        git(&["update-ref", "refs/remotes/origin/develop", &sync_result]);

        let query = Query {
            repo,
            source: &source,
            result: &result,
            sync_head: &sync_head,
            sync_result: &sync_result,
            reads: Cell::new(0),
            ref_case: Cell::new(RefCase::Present),
        };
        let scope = GitlabProjectScope::new(ORIGIN, 9, "origin", "develop").unwrap();
        let host = GitlabObservationHost {
            synchronization: Some(GitlabSynchronizationBinding {
                merge: GitlabMergeBinding {
                    source_project_id: 11,
                    merge_request_iid: 9,
                    reviewed_source_sha: &sync_head,
                },
                source_branch: "feature",
                sync_branch: "sync",
                source_base_sha: &source_base,
                sync_base_sha: &result,
            }),
            checkout: repo,
            scope: &scope,
            binding: GitlabMergeBinding {
                source_project_id: 11,
                merge_request_iid: 7,
                reviewed_source_sha: &source,
            },
            query: &query,
        };
        let runtime = cockpit_protocol::RuntimeContext {
            runtime_version: env!("CARGO_PKG_VERSION").into(),
            protocol_version: cockpit_protocol::PROTOCOL_VERSION,
            runtime_digest: cockpit_core::Digest::sha256_bytes(b"gitlab cli fixture"),
        };
        let observe = |iid: &str, host| {
            let cli = Cli::try_parse_from([
                std::ffi::OsStr::new("ai-cockpit"),
                std::ffi::OsStr::new("agent"),
                std::ffi::OsStr::new("gitlab-observe"),
                std::ffi::OsStr::new("--repo"),
                repo.as_os_str(),
                std::ffi::OsStr::new("--merge-request-iid"),
                std::ffi::OsStr::new(iid),
            ])
            .unwrap();
            let CommandKind::Agent {
                command:
                    super::AgentCommand::GitlabObserve {
                        repo,
                        merge_request_iid,
                    },
            } = cli.command
            else {
                panic!("expected GitLab observation command");
            };
            super::cli_gitlab_observation(&repo, merge_request_iid, &runtime, host).unwrap()
        };
        assert_eq!(observe("7", None)["reasonCode"], "host_unconfigured");
        assert_eq!(observe("8", Some(&host))["reasonCode"], "identity_mismatch");
        assert_eq!(query.reads.get(), 0);
        let observed = observe("7", Some(&host));
        assert_eq!(observed["state"], "observed");
        assert_eq!(observed["observation"]["resultSha"], result);
        assert!(observed.get("authority").is_none());
        assert_eq!(observed["synchronization"]["state"], "observed");
        assert_eq!(
            observed["synchronization"]["observation"]["resultSha"],
            sync_result
        );
        let remote = &observed["remoteCleanup"];
        assert_eq!(remote["state"], "present");
        assert_eq!(remote["sha"], sync_head);
        assert_eq!(remote["matchesReviewedHead"], true);
        assert_eq!(remote["deletionProven"], false);
        assert_eq!(query.reads.get(), 4);

        git(&["update-ref", "refs/heads/sync", &source]);
        query.ref_case.set(RefCase::DifferentHead);
        let different = observe("7", Some(&host));
        assert_eq!(different["remoteCleanup"]["state"], "present");
        assert_eq!(different["remoteCleanup"]["sha"], source);
        assert_eq!(different["remoteCleanup"]["matchesReviewedHead"], false);
        git(&["update-ref", "-d", "refs/heads/sync"]);
        query.ref_case.set(RefCase::Absent);
        let absent = observe("7", Some(&host));
        assert_eq!(absent["remoteCleanup"]["state"], "observed_absent");
        assert_eq!(absent["remoteCleanup"]["deletionProven"], false);
        for (case, reason) in [
            (RefCase::Incomplete, "trusted_ref_visibility_unverified"),
            (RefCase::WrongRef, "trusted_ref_binding_mismatch"),
            (RefCase::WrongProject, "trusted_ref_binding_mismatch"),
            (RefCase::WrongIdentity, "trusted_ref_binding_mismatch"),
            (RefCase::Failed, "trusted_ref_query_unavailable"),
        ] {
            query.ref_case.set(case);
            let unverified = observe("7", Some(&host));
            assert_eq!(unverified["remoteCleanup"]["state"], "unknown");
            assert_eq!(unverified["remoteCleanup"]["reasonCode"], reason);
            assert!(unverified["remoteCleanup"]["nextAction"].is_string());
        }
    }

    #[test]
    fn gitlab_observation_cli_accepts_only_the_repository_and_positive_iid() {
        super::run_cli_parser_test(check_gitlab_observation_cli_arguments);
    }

    fn check_gitlab_observation_cli_arguments() {
        let arguments = [
            "ai-cockpit",
            "agent",
            "gitlab-observe",
            "--repo",
            ".",
            "--merge-request-iid",
            "17",
        ];
        let cli = Cli::try_parse_from(arguments).expect("parse GitLab observation");
        assert!(matches!(
            cli.command,
            CommandKind::Agent { command: super::AgentCommand::GitlabObserve { merge_request_iid, .. }}
                if merge_request_iid.get() == 17
        ));
        for invalid in ["0", "-1"] {
            let mut argv = arguments;
            argv[6] = invalid;
            assert!(Cli::try_parse_from(argv).is_err());
        }
        assert!(
            Cli::try_parse_from(arguments.into_iter().chain(["--origin", "example.invalid"]))
                .is_err()
        );
    }

    #[test]
    fn ordinary_cleanup_parser_requires_repository_and_work_item_identity() {
        super::run_cli_parser_test(
            check_ordinary_cleanup_parser_requires_repository_and_work_item_identity,
        );
    }

    fn check_ordinary_cleanup_parser_requires_repository_and_work_item_identity() {
        let cli = Cli::try_parse_from([
            "ai-cockpit",
            "work-item",
            "ordinary-cleanup",
            "--repo",
            "/tmp/ordinary-cleanup-repository",
            "--id",
            "WI-ORDINARY-CLEANUP",
        ])
        .expect("parse ordinary cleanup command");

        let CommandKind::WorkItem {
            command: WorkItemCommand::OrdinaryCleanup { repo, id },
        } = cli.command
        else {
            panic!("ordinary-cleanup must parse to its dedicated Work Item command")
        };
        assert_eq!(
            repo,
            std::path::PathBuf::from("/tmp/ordinary-cleanup-repository")
        );
        assert_eq!(id, "WI-ORDINARY-CLEANUP");
    }

    #[test]
    fn start_parser_preserves_repeated_explicit_verification_commands() {
        super::run_cli_parser_test(
            check_start_parser_preserves_repeated_explicit_verification_commands,
        );
    }

    fn check_start_parser_preserves_repeated_explicit_verification_commands() {
        let cli = Cli::try_parse_from([
            "ai-cockpit",
            "start",
            "--repo",
            "/tmp/repository",
            "--id",
            "WI-START-VERIFY",
            "--intent",
            "declare checks",
            "--goal",
            "avoid an unrelated default",
            "--scope",
            "docs/**",
            "--verification",
            "python3 docs-check.py",
            "--verification",
            "cargo test -p cockpit-cli",
        ])
        .expect("parse start command");
        let CommandKind::Start { verification, .. } = cli.command else {
            panic!("start must parse to the start command");
        };
        assert_eq!(
            verification,
            vec!["python3 docs-check.py", "cargo test -p cockpit-cli"]
        );
    }

    #[test]
    fn capability_description_parser_has_a_read_only_surface_and_format() {
        super::run_cli_parser_test(
            check_capability_description_parser_has_a_read_only_surface_and_format,
        );
    }

    fn check_capability_description_parser_has_a_read_only_surface_and_format() {
        let cli = Cli::try_parse_from([
            "ai-cockpit",
            "capability",
            "show",
            "--repo",
            "/tmp/interface-description-repository",
            "--surface",
            "work-item-outcome",
            "--format",
            "markdown",
            "--language",
            "zh-CN",
        ])
        .expect("parse interface description command");

        let CommandKind::Capability {
            command:
                CapabilityCommand::Show {
                    repo,
                    surface,
                    format,
                    language,
                },
        } = cli.command
        else {
            panic!("capability description must parse to the existing show entry point");
        };
        assert_eq!(
            repo,
            std::path::PathBuf::from("/tmp/interface-description-repository")
        );
        assert_eq!(surface.as_deref(), Some("work-item-outcome"));
        assert_eq!(format, cockpit_protocol::CAPABILITY_SHOW_FORMAT_MARKDOWN);
        assert_eq!(language, "zh-CN");
    }

    #[test]
    fn capability_description_defaults_and_values_come_from_protocol_facts() {
        super::run_cli_parser_test(
            check_capability_description_defaults_and_values_come_from_protocol_facts,
        );
    }

    fn check_capability_description_defaults_and_values_come_from_protocol_facts() {
        let root = Cli::command();
        let show = root
            .find_subcommand("capability")
            .and_then(|command| command.find_subcommand("show"))
            .expect("capability show command");

        let format = show
            .get_arguments()
            .find(|argument| argument.get_id().as_str() == "format")
            .expect("capability format argument");
        assert_eq!(
            format
                .get_default_values()
                .iter()
                .map(|value| value.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            vec![cockpit_protocol::CAPABILITY_SHOW_DEFAULT_FORMAT]
        );
        assert_eq!(
            format
                .get_possible_values()
                .into_iter()
                .map(|value| value.get_name().to_owned())
                .collect::<Vec<_>>(),
            cockpit_protocol::CAPABILITY_SHOW_FORMAT_VALUES
        );

        let language = show
            .get_arguments()
            .find(|argument| argument.get_id().as_str() == "language")
            .expect("capability language argument");
        assert_eq!(
            language
                .get_default_values()
                .iter()
                .map(|value| value.to_string_lossy().into_owned())
                .collect::<Vec<_>>(),
            vec![cockpit_protocol::CAPABILITY_SHOW_DEFAULT_LANGUAGE]
        );
        assert_eq!(
            language
                .get_possible_values()
                .into_iter()
                .map(|value| value.get_name().to_owned())
                .collect::<Vec<_>>(),
            cockpit_protocol::CAPABILITY_SHOW_LANGUAGE_VALUES
        );
    }

    fn render_public_cli_inventory(mut root: clap::Command, language: &str) -> String {
        fn paths(node: &clap::Command, path: Vec<String>, output: &mut Vec<Vec<String>>) {
            if node.is_hide_set() {
                return;
            }
            output.push(path.clone());
            for child in node.get_subcommands() {
                let mut next = path.clone();
                next.push(child.get_name().into());
                paths(child, next, output);
            }
        }
        fn rows(node: &clap::Command, path: &str, output: &mut String) {
            if node.is_hide_set() {
                return;
            }
            let mut arguments = node
                .get_arguments()
                .filter(|argument| !argument.is_hide_set())
                .map(|argument| {
                    let mut names = Vec::new();
                    if let Some(short) = argument.get_short() {
                        names.push(format!("-{short}"));
                    }
                    if let Some(long) = argument.get_long() {
                        names.push(format!("--{long}"));
                    }
                    if names.is_empty() {
                        names.extend(
                            argument
                                .get_value_names()
                                .into_iter()
                                .flatten()
                                .map(ToString::to_string),
                        );
                        if names.is_empty() {
                            names.push(argument.get_id().to_string());
                        }
                    }
                    names.extend(
                        argument
                            .get_visible_short_aliases()
                            .unwrap_or_default()
                            .iter()
                            .map(|alias| format!("-{alias}")),
                    );
                    names.extend(
                        argument
                            .get_visible_aliases()
                            .unwrap_or_default()
                            .iter()
                            .map(|alias| format!("--{alias}")),
                    );
                    format!("`{}`", names.join(" / "))
                })
                .collect::<Vec<_>>();
            arguments.sort();
            let aliases = node
                .get_visible_aliases()
                .map(|alias| format!("`{alias}`"))
                .collect::<Vec<_>>();
            output.push_str(&format!(
                "| `{path}` | {} | {} |\n",
                arguments.join(", "),
                aliases.join(", ")
            ));
        }
        let mut canonical_paths = Vec::new();
        paths(&root, vec![root.get_name().into()], &mut canonical_paths);
        root.build();
        let (title, note, command, arguments, aliases) =
            match cockpit_protocol::normalize_work_item_outcome_language(language) {
                "zh" => (
                    "完整 CLI 目录",
                    "从当前 Clap 命令树生成；包括继承的全局参数与内建 help/version 参数。这里只列名称，具体语义请查询对应命令的 --help；help [COMMAND]... 使用相同的公开命令路径。",
                    "命令",
                    "参数名称",
                    "可见命令别名",
                ),
                "ja" => (
                    "完全な CLI 一覧",
                    "現在の Clap command tree から生成。継承した global parameter と組み込み help/version 引数を含みます。意味は各 command の --help を確認してください。help [COMMAND]... は同じ公開 command path を使います。",
                    "コマンド",
                    "引数名",
                    "公開コマンド別名",
                ),
                _ => (
                    "Complete CLI inventory",
                    "Generated from the current Clap command tree, including inherited global arguments and built-in help/version arguments. Names only; use each command's --help for semantics. The built-in help [COMMAND]... uses these same public command paths.",
                    "Command",
                    "Argument names",
                    "Visible command aliases",
                ),
            };
        let mut output = format!(
            "<!-- AI_COCKPIT_PUBLIC_CLI:BEGIN -->\n## {title}\n\n{note}\n\n<details>\n<summary>{title}</summary>\n\n| {command} | {arguments} | {aliases} |\n| --- | --- | --- |\n"
        );
        for path in canonical_paths {
            let node = path.iter().skip(1).fold(&root, |node, part| {
                node.find_subcommand(part).expect("declared node")
            });
            rows(node, &path.join(" "), &mut output);
        }
        output.push_str("\n</details>\n<!-- AI_COCKPIT_PUBLIC_CLI:END -->\n");
        output
    }

    fn unique_document_region<'a>(document: &'a str, begin: &str, end: &str) -> Option<&'a str> {
        if document.matches(begin).count() != 1 || document.matches(end).count() != 1 {
            return None;
        }
        let start = document.find(begin)?;
        let finish = document.find(end)?;
        (finish >= start).then(|| &document[start..finish + end.len()])
    }

    #[test]
    fn public_help_discoverable_interface_facts_have_current_three_language_regions() {
        super::run_cli_parser_test(
            check_all_discoverable_interface_facts_have_current_three_language_regions,
        );
    }

    fn check_all_discoverable_interface_facts_have_current_three_language_regions() {
        let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference");
        let mut missing = Vec::new();
        for (file, language) in [
            ("commands.md", "en"),
            ("commands.zh-CN.md", "zh-CN"),
            ("commands.ja.md", "ja"),
        ] {
            let document = std::fs::read_to_string(docs.join(file))
                .expect("complete source checkout")
                .replace("\r\n", "\n");
            let mut generated = Vec::new();
            generated.push(render_public_cli_inventory(Cli::command(), language));
            for surface in cockpit_protocol::CAPABILITY_SHOW_SURFACE_VALUES {
                let description = cockpit_protocol::interface_description_for_surface(surface)
                    .expect("registered description");
                let region =
                    cockpit_protocol::render_interface_description_markdown(&description, language);
                generated.push(region);
            }
            for region in &generated {
                let begin = region.lines().next().expect("begin marker");
                let end = region.lines().last().expect("end marker");
                if unique_document_region(&document, begin, end) != Some(region.trim_end()) {
                    missing.push(format!("{file}: missing, stale or ambiguous {begin}"));
                }
                for private in [
                    "__verification-supervisor",
                    "__composition-supervisor",
                    "__portable-source-observe",
                    "__portable-native-publish",
                ] {
                    assert!(!region.contains(private));
                }
            }
            if !missing.is_empty() {
                eprintln!(
                    "REFERENCE_REGIONS_JSON {}",
                    serde_json::json!({"file":file,"regions":generated})
                );
            }
        }
        assert!(
            missing.is_empty(),
            "reference drift:\n{}",
            missing.join("\n")
        );
    }

    #[test]
    fn reference_inventory_tracks_new_members_and_rejects_ambiguous_regions() {
        let fixture = clap::Command::new("fixture")
            .arg(clap::Arg::new("global").long("global").global(true))
            .subcommand(clap::Command::new("visible").visible_alias("v"))
            .subcommand(
                clap::Command::new("hidden")
                    .hide(true)
                    .subcommand(clap::Command::new("secret")),
            );
        let rendered = render_public_cli_inventory(fixture.clone(), "en");
        assert!(rendered.contains("| `fixture visible` | `--global`, `-h / --help` | `v` |"));
        assert!(!rendered.contains("hidden") && !rendered.contains("secret"));
        assert!(
            !rendered.contains("| `fixture help visible`"),
            "virtual help paths are not a second command argv"
        );
        let changed = render_public_cli_inventory(
            fixture.subcommand(
                clap::Command::new("new-member")
                    .arg(clap::Arg::new("new-argument").long("new-argument")),
            ),
            "en",
        );
        assert_ne!(rendered, changed);
        assert!(changed.contains("fixture new-member") && changed.contains("--new-argument"));
        let begin = "<!-- begin -->";
        let end = "<!-- end -->";
        let valid = format!("{begin}\nkept\n{end}");
        assert_eq!(
            unique_document_region(&valid, begin, end),
            Some(valid.as_str())
        );
        for invalid in [
            format!("{valid}\n{valid}"),
            format!("{end}\n{begin}"),
            begin.to_owned(),
            end.to_owned(),
        ] {
            assert!(unique_document_region(&invalid, begin, end).is_none());
        }
    }

    fn description_cli_issues(
        mut root: clap::Command,
        description: &cockpit_protocol::InterfaceDescription,
    ) -> Vec<String> {
        use std::{any::TypeId, collections::BTreeSet};
        fn paths(node: &clap::Command, path: Vec<String>, result: &mut Vec<Vec<String>>) {
            if node.is_hide_set() {
                return;
            }
            if !path.is_empty() {
                result.push(path.clone());
            }
            for child in node.get_subcommands() {
                let mut next = path.clone();
                next.push(child.get_name().into());
                paths(child, next, result);
            }
        }
        let mut inventory = Vec::new();
        paths(&root, Vec::new(), &mut inventory);
        let matches = inventory
            .iter()
            .filter(|path| path.join("-") == description.name)
            .collect::<Vec<_>>();
        if matches.len() != 1 {
            return vec![format!(
                "{}: ambiguous or missing CLI command",
                description.name
            )];
        }
        root.build();
        let command = matches[0].iter().fold(&root, |node, name| {
            node.find_subcommand(name).expect("canonical node")
        });
        let surfaces = description
            .surfaces
            .iter()
            .filter(|surface| surface.name == "cli")
            .collect::<Vec<_>>();
        if surfaces.len() != 1 {
            return vec![format!(
                "{}: ambiguous or missing CLI description",
                description.name
            )];
        }
        let described = &surfaces[0].parameters;
        let mut issues = Vec::new();
        let expected = described
            .iter()
            .map(|parameter| parameter.name.as_str())
            .collect::<BTreeSet<_>>();
        if expected.len() != described.len() {
            issues.push("duplicate described parameter".into());
        }
        let mut actual = command
            .get_arguments()
            .filter(|argument| !argument.is_hide_set())
            .filter(|argument| {
                !matches!(
                    argument.get_action(),
                    clap::ArgAction::Help
                        | clap::ArgAction::HelpShort
                        | clap::ArgAction::HelpLong
                        | clap::ArgAction::Version
                )
            })
            .map(|argument| {
                (
                    argument.get_long().unwrap_or(argument.get_id().as_str()),
                    argument,
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>();
        match actual.remove("task-caller") {
            Some(argument)
                if argument.is_global_set()
                    && !argument.is_required_set()
                    && argument.get_default_values().is_empty()
                    && argument.get_value_parser().type_id()
                        == TypeId::of::<std::path::PathBuf>() => {}
            _ => issues.push("invalid or missing CLI task-caller context".into()),
        }
        if description.name == cockpit_protocol::WORK_ITEM_OUTCOME_SURFACE {
            match actual.remove("repo") {
                Some(argument)
                    if argument.is_required_set()
                        && argument.get_value_parser().type_id()
                            == TypeId::of::<std::path::PathBuf>() => {}
                _ => issues.push("invalid or missing Outcome repository context".into()),
            }
        }
        if actual.keys().copied().collect::<BTreeSet<_>>() != expected {
            issues.push("CLI parameter inventory differs in either direction".into());
        }
        for parameter in described {
            let Some(argument) = actual.get(parameter.name.as_str()) else {
                continue;
            };
            let defaults = argument
                .get_default_values()
                .iter()
                .map(|value| value.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            let values = argument
                .get_possible_values()
                .iter()
                .map(|value| value.get_name().to_owned())
                .collect::<Vec<_>>();
            let aliases = argument
                .get_all_aliases()
                .unwrap_or_default()
                .iter()
                .map(|value| value.to_string())
                .chain(
                    argument
                        .get_all_short_aliases()
                        .unwrap_or_default()
                        .iter()
                        .map(char::to_string),
                )
                .collect::<BTreeSet<_>>();
            let parser_type = argument.get_value_parser().type_id();
            let wire_type = if matches!(
                argument.get_action(),
                clap::ArgAction::SetTrue | clap::ArgAction::SetFalse
            ) {
                "boolean"
            } else if !values.is_empty() {
                "enum"
            } else if [
                TypeId::of::<u16>(),
                TypeId::of::<u32>(),
                TypeId::of::<u64>(),
                TypeId::of::<usize>(),
                TypeId::of::<i32>(),
                TypeId::of::<i64>(),
            ]
            .iter()
            .any(|expected| parser_type == *expected)
            {
                "integer"
            } else if parser_type == TypeId::of::<String>()
                || parser_type == TypeId::of::<std::path::PathBuf>()
            {
                "string"
            } else {
                "unsupported"
            };
            if argument.is_required_set() != parameter.required {
                issues.push(format!("{}: required differs", parameter.name));
            }
            if defaults != parameter.default.iter().cloned().collect::<Vec<_>>() {
                issues.push(format!("{}: default differs", parameter.name));
            }
            if values != parameter.enum_values {
                issues.push(format!("{}: enum differs", parameter.name));
            }
            if aliases != parameter.aliases.iter().cloned().collect() {
                issues.push(format!("{}: aliases differ", parameter.name));
            }
            if wire_type != parameter.wire_type {
                issues.push(format!("{}: type differs", parameter.name));
            }
            if parameter.description.trim().is_empty() {
                issues.push(format!("{}: empty description", parameter.name));
            }
        }
        issues
    }

    fn check_all_discoverable_cli_descriptions_match_actual_arguments_and_reject_drift() {
        for surface in cockpit_protocol::CAPABILITY_SHOW_SURFACE_VALUES {
            let description =
                cockpit_protocol::interface_description_for_surface(surface).expect("description");
            let issues = description_cli_issues(Cli::command(), &description);
            assert!(issues.is_empty(), "{surface}: {issues:?}");
            for field in ["name", "required", "default", "enum", "alias", "type"] {
                let mut changed = description.clone();
                let parameter = &mut changed
                    .surfaces
                    .iter_mut()
                    .find(|surface| surface.name == "cli")
                    .expect("CLI")
                    .parameters[0];
                match field {
                    "name" => parameter.name.push_str("-wrong"),
                    "required" => parameter.required = !parameter.required,
                    "default" => parameter.default = Some("wrong-default".into()),
                    "enum" => parameter.enum_values.push("wrong-enum".into()),
                    "alias" => parameter.aliases.push("wrong-alias".into()),
                    "type" => parameter.wire_type = "wrong-type".into(),
                    _ => unreachable!(),
                }
                assert!(
                    !description_cli_issues(Cli::command(), &changed).is_empty(),
                    "{surface}: {field} drift escaped"
                );
            }
            let mut extra = description.clone();
            let cli = extra
                .surfaces
                .iter_mut()
                .find(|surface| surface.name == "cli")
                .expect("CLI");
            let mut parameter = cli.parameters[0].clone();
            parameter.name = "undisclosed-new-field".into();
            cli.parameters.push(parameter);
            assert!(
                !description_cli_issues(Cli::command(), &extra).is_empty(),
                "extra described field escaped"
            );
            let mut missing = description.clone();
            missing
                .surfaces
                .iter_mut()
                .find(|surface| surface.name == "cli")
                .expect("CLI")
                .parameters
                .pop();
            assert!(
                !description_cli_issues(Cli::command(), &missing).is_empty(),
                "extra actual field escaped"
            );
        }
    }

    #[test]
    fn all_discoverable_cli_descriptions_match_actual_arguments_and_reject_drift() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(check_all_discoverable_cli_descriptions_match_actual_arguments_and_reject_drift)
            .expect("spawn CLI description check")
            .join()
            .expect("CLI description check")
    }

    #[test]
    fn outcome_description_facts_match_clap_arguments() {
        super::run_cli_parser_test(check_outcome_description_facts_match_clap_arguments);
    }

    fn check_outcome_description_facts_match_clap_arguments() {
        let root = Cli::command();
        let outcome = root
            .find_subcommand("work-item")
            .and_then(|command| command.find_subcommand("outcome"))
            .expect("work-item outcome command");
        let description = work_item_outcome_interface_description();
        let cli_surface = description
            .surfaces
            .iter()
            .find(|surface| surface.name == "cli")
            .expect("CLI description surface");

        for parameter in &cli_surface.parameters {
            let argument = outcome
                .get_arguments()
                .find(|argument| argument.get_long() == Some(parameter.name.as_str()))
                .unwrap_or_else(|| panic!("missing Clap argument {}", parameter.name));
            let expected_long = match parameter.name.as_str() {
                WORK_ITEM_OUTCOME_CLI_WORK_ITEM_ID => (
                    WORK_ITEM_OUTCOME_CANONICAL_WORK_ITEM_ID,
                    WORK_ITEM_OUTCOME_CLI_WORK_ITEM_ID,
                ),
                WORK_ITEM_OUTCOME_CLI_DELIVERY => (
                    WORK_ITEM_OUTCOME_CANONICAL_DELIVERY,
                    WORK_ITEM_OUTCOME_CLI_DELIVERY,
                ),
                WORK_ITEM_OUTCOME_CLI_JSON => {
                    (WORK_ITEM_OUTCOME_CANONICAL_JSON, WORK_ITEM_OUTCOME_CLI_JSON)
                }
                WORK_ITEM_OUTCOME_CLI_VIEW => {
                    (WORK_ITEM_OUTCOME_CANONICAL_VIEW, WORK_ITEM_OUTCOME_CLI_VIEW)
                }
                WORK_ITEM_OUTCOME_CLI_LANGUAGE => (
                    WORK_ITEM_OUTCOME_CANONICAL_LANGUAGE,
                    WORK_ITEM_OUTCOME_CLI_LANGUAGE,
                ),
                WORK_ITEM_OUTCOME_CLI_DISPLAY_TIMEZONE => (
                    WORK_ITEM_OUTCOME_CANONICAL_DISPLAY_TIMEZONE,
                    WORK_ITEM_OUTCOME_CLI_DISPLAY_TIMEZONE,
                ),
                other => panic!("unexpected CLI interface parameter {other}"),
            };
            assert_eq!(parameter.name, expected_long.1, "{}", expected_long.0);
            assert_eq!(
                work_item_outcome_parameter_spec_by_canonical("cli", expected_long.0)
                    .expect("canonical CLI parameter")
                    .name,
                expected_long.1,
                "{}",
                expected_long.0
            );
            assert_eq!(
                argument.get_long().map(str::to_owned),
                Some(expected_long.1.to_owned()),
                "{}",
                expected_long.0
            );
            assert_eq!(
                argument.is_required_set(),
                parameter.required,
                "{}",
                parameter.name
            );
            assert_eq!(
                argument.get_help().map(ToString::to_string),
                Some(parameter.description.to_owned()),
                "{}",
                parameter.name
            );
            if !parameter.enum_values.is_empty() {
                let values: Vec<_> = argument
                    .get_possible_values()
                    .into_iter()
                    .map(|value| value.get_name().to_owned())
                    .collect();
                assert_eq!(values, parameter.enum_values, "{}", parameter.name);
            }
            if let Some(default) = parameter.default.as_deref()
                && parameter.name == "view"
            {
                assert_eq!(
                    argument
                        .get_default_values()
                        .iter()
                        .map(|value| value.to_string_lossy().into_owned())
                        .collect::<Vec<_>>(),
                    vec![default.to_owned()]
                );
            }
        }
    }

    #[test]
    fn outcome_parser_accepts_the_active_conversation_language() {
        super::run_cli_parser_test(check_outcome_parser_accepts_the_active_conversation_language);
    }

    fn check_outcome_parser_accepts_the_active_conversation_language() {
        let cli = Cli::try_parse_from([
            "ai-cockpit",
            "work-item",
            "outcome",
            "--repo",
            "/tmp/outcome-language-repository",
            "--id",
            "WI-LANGUAGE",
            "--language",
            "zh-CN",
        ])
        .expect("parse outcome language");

        let CommandKind::WorkItem {
            command: WorkItemCommand::Outcome { query, .. },
        } = cli.command
        else {
            panic!("expected work-item outcome command");
        };
        assert_eq!(
            query.language,
            Some(cockpit_protocol::WorkItemOutcomeLanguage::ZhCn)
        );
        assert_eq!(query.view, cockpit_protocol::WorkItemOutcomeView::Summary);
    }

    #[test]
    fn outcome_parser_returns_the_protocol_owned_query_arguments() {
        super::run_cli_parser_test(check_outcome_parser_returns_the_protocol_owned_query_arguments);
    }

    fn check_outcome_parser_returns_the_protocol_owned_query_arguments() {
        let cli = Cli::try_parse_from([
            "ai-cockpit",
            "work-item",
            "outcome",
            "--repo",
            "/tmp/outcome-query-repository",
            "--id",
            "WI-QUERY",
            "--view",
            "full",
            "--language",
            "ja",
        ])
        .expect("parse outcome query");

        let CommandKind::WorkItem {
            command: WorkItemCommand::Outcome { query, .. },
        } = cli.command
        else {
            panic!("expected work-item outcome command");
        };
        assert_eq!(query.id, "WI-QUERY");
        assert_eq!(query.view, cockpit_protocol::WorkItemOutcomeView::Full);
        assert_eq!(
            query.language,
            Some(cockpit_protocol::WorkItemOutcomeLanguage::Ja)
        );
    }

    #[test]
    fn ordinary_cleanup_command_surfaces_repository_boundary_rejection_without_receipt() {
        let directory = tempfile::tempdir().expect("temporary repository");
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(directory.path())
                .status()
                .expect("git init")
                .success()
        );
        cockpit_repository::attach(directory.path()).expect("attach repository");
        let before = std::fs::read_dir(directory.path().join(".ai/decisions"))
            .expect("decisions before")
            .count();
        let error = record_ordinary_cleanup_command(
            directory.path(),
            "WI-ORDINARY-CLEANUP-MISSING",
            &RuntimeContext {
                runtime_version: "0.1.0".into(),
                protocol_version: 1,
                runtime_digest: Digest::sha256_bytes(b"cli-ordinary-cleanup-test"),
            },
        )
        .expect_err("missing close binding must be rejected by the repository boundary");

        assert!(error.to_string().contains("record ordinary cleanup"));
        assert_eq!(
            std::fs::read_dir(directory.path().join(".ai/decisions"))
                .expect("decisions after")
                .count(),
            before,
            "a rejected CLI operation must not create a receipt"
        );
    }
}

fn resolve_execution_node_selection(
    inventory: &[String],
    declarations: &std::collections::BTreeMap<String, Vec<String>>,
    selected: &[String],
) -> Result<Vec<String>> {
    let mut wanted = std::collections::BTreeSet::new();
    for id in selected {
        let targets = if let Some(targets) = declarations.get(id) {
            if targets.is_empty() || (inventory.contains(id) && targets != &vec![id.clone()]) {
                anyhow::bail!("empty or ambiguous declaration expansion: {id}");
            }
            targets.clone()
        } else if inventory.contains(id) {
            vec![id.clone()]
        } else {
            anyhow::bail!("unknown declared or execution node ID: {id}");
        };
        for target in targets {
            if !inventory.contains(&target) || !wanted.insert(target) {
                anyhow::bail!("duplicate or overlapping node selection: {id}");
            }
        }
    }
    Ok(inventory
        .iter()
        .filter(|id| selected.is_empty() || wanted.contains(*id))
        .cloned()
        .collect())
}

fn select_declared_nodes(
    requests: Vec<RepositoryVerificationRequest>,
    selected: &[String],
) -> Result<Vec<RepositoryVerificationRequest>> {
    let mut inventory = std::collections::BTreeSet::new();
    for request in &requests {
        if !inventory.insert(request.node_id.clone()) {
            anyhow::bail!("duplicate canonical declared node ID");
        }
    }
    let mut wanted = std::collections::BTreeSet::new();
    for id in selected {
        if !inventory.contains(id) || !wanted.insert(id.clone()) {
            anyhow::bail!("unknown or duplicate declared node ID: {id}");
        }
    }
    Ok(requests
        .into_iter()
        .filter(|r| selected.is_empty() || wanted.contains(&r.node_id))
        .collect())
}
#[cfg(test)]
mod declared_node_selection_tests {
    use super::*;
    #[test]
    fn expanded_selection_preserves_aliases_order_and_refuses_ambiguous_inventory() {
        let inventory = vec!["package-a".into(), "package-b".into(), "docs".into()];
        let declarations = std::collections::BTreeMap::from([
            (
                "workspace".into(),
                vec!["package-a".into(), "package-b".into()],
            ),
            ("docs".into(), vec!["docs".into()]),
        ]);
        assert_eq!(
            resolve_execution_node_selection(&inventory, &declarations, &[]).unwrap(),
            inventory
        );
        assert_eq!(
            resolve_execution_node_selection(&inventory, &declarations, &["workspace".into()])
                .unwrap(),
            vec!["package-a", "package-b"]
        );
        assert_eq!(
            resolve_execution_node_selection(
                &inventory,
                &declarations,
                &["docs".into(), "package-a".into()]
            )
            .unwrap(),
            vec!["package-a", "docs"]
        );
        for invalid in [
            vec!["workspace".into(), "package-a".into()],
            vec!["missing".into()],
            vec!["docs".into(), "docs".into()],
        ] {
            assert!(resolve_execution_node_selection(&inventory, &declarations, &invalid).is_err());
        }
        for ambiguous in [vec![], vec!["package-a".into()]] {
            let declarations = std::collections::BTreeMap::from([("docs".into(), ambiguous)]);
            assert!(
                resolve_execution_node_selection(&inventory, &declarations, &["docs".into()])
                    .is_err()
            );
        }
    }
    #[test]
    fn declared_node_selection_preserves_inventory_order_and_rejects_unknown_duplicate_ids() {
        super::run_cli_parser_test(
            check_declared_node_selection_preserves_inventory_order_and_rejects_unknown_duplicate_ids,
        );
    }

    fn check_declared_node_selection_preserves_inventory_order_and_rejects_unknown_duplicate_ids() {
        let request = |id: &str| RepositoryVerificationRequest {
            node_id: id.into(),
            program: "cargo".into(),
            args: vec!["fmt".into()],
            scope: vec!["**".into()],
            stage: "task".into(),
            runner: "local".into(),
            runtime_digest: "runtime".into(),
            base_commit: None,
            workers: 1,
            work_item_id: Some("WI-X".into()),
            timeout_seconds: Some(30),
            policy: RepositoryVerificationPolicy::NeverReuse,
        };
        let selected = select_declared_nodes(
            vec![request("first"), request("second")],
            &["second".into()],
        )
        .unwrap();
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].node_id, "second");
        assert_eq!(selected[0].program, "cargo");
        assert!(select_declared_nodes(vec![request("first")], &["unknown".into()]).is_err());
        assert!(
            select_declared_nodes(vec![request("first")], &["first".into(), "first".into()])
                .is_err()
        );
        assert!(select_declared_nodes(vec![request("first"), request("first")], &[]).is_err());
        let both = select_declared_nodes(
            vec![request("first"), request("second")],
            &["second".into(), "first".into()],
        )
        .unwrap();
        assert_eq!(
            both.iter().map(|r| r.node_id.as_str()).collect::<Vec<_>>(),
            vec!["first", "second"]
        );
    }
    fn check_declared_node_parser_rejects_execution_overrides_and_requires_wi() {
        for argv in [
            vec!["ai-cockpit", "verify", "--repo", ".", "--node", "n"],
            vec![
                "ai-cockpit",
                "verify",
                "--repo",
                ".",
                "--work-item",
                "WI-X",
                "--node",
                "n",
                "--command",
                "sh",
            ],
            vec![
                "ai-cockpit",
                "verify",
                "--repo",
                ".",
                "--work-item",
                "WI-X",
                "--node",
                "n",
                "--args",
                "-c,true",
            ],
            vec![
                "ai-cockpit",
                "verify",
                "--repo",
                ".",
                "--work-item",
                "WI-X",
                "--node",
                "n",
                "--archived-recovery",
            ],
        ] {
            assert!(Cli::try_parse_from(argv).is_err());
        }
        assert!(
            Cli::try_parse_from([
                "ai-cockpit",
                "verify",
                "--repo",
                ".",
                "--work-item",
                "WI-X",
                "--node",
                "canonical",
                "--plan-only"
            ])
            .is_ok()
        );
    }

    #[test]
    fn declared_node_parser_rejects_execution_overrides_and_requires_wi() {
        std::thread::Builder::new()
            .stack_size(4 * 1024 * 1024)
            .spawn(check_declared_node_parser_rejects_execution_overrides_and_requires_wi)
            .expect("spawn CLI parser check")
            .join()
            .expect("CLI parser check")
    }
}

fn reconcile_actual_local_node_projection(
    planned_nodes: &mut [serde_json::Value],
    results: &[cockpit_verification::VerificationResult],
) -> anyhow::Result<()> {
    for node in planned_nodes {
        if let Some(result) = results.iter().find(|r| node["nodeId"] == r.node_id) {
            let local_used = result.reused
                && node["localNodeEvidence"]["nodeFactId"].as_str() == result.receipt_id.as_deref();
            if !local_used {
                let object = node.as_object_mut().expect("native planned node");
                if object.remove("localNodeEvidence").is_some() {
                    object.insert(
                        "localNodeReuseReason".into(),
                        json!("planned_candidate_not_used"),
                    );
                }
                object.remove("localNodeCostCompleteness");
                object.insert(
                    "reuseAuthorization".into(),
                    json!(if result.reused {
                        "profile_authorized"
                    } else {
                        "executed"
                    }),
                );
            }
            node["action"] = serde_json::to_value(&result.action)?;
            node["state"] = serde_json::to_value(&result.state)?;
            node["reason"] = json!(result.reason);
            node["satisfiedBy"] = serde_json::to_value(&result.satisfied_by)?;
            node["receiptId"] = json!(result.receipt_id);
        }
    }

    Ok(())
}

#[cfg(test)]
mod local_projection_regression_tests {
    use super::*;
    #[test]
    fn invalid_candidate_fallback_clears_all_reuse_claims() {
        let mut planned = vec![
            json!({"nodeId":"n","action":"reuse","state":"fresh","reason":"fresh_local_node_exact_binding","satisfiedBy":"reused_receipt","receiptId":"old","localNodeEvidence":{"nodeFactId":"old"},"localNodeCostCompleteness":"source_only","reuseAuthorization":"local"}),
        ];
        let result = cockpit_verification::VerificationResult {
            node_id: "n".into(),
            passed: true,
            reused: false,
            protected: false,
            action: cockpit_verification::PlannedAction::Execute,
            state: cockpit_verification::PlannedState::Unknown,
            reason: "candidate_invalidated_before_execution".into(),
            receipt_id: None,
            output_digest: None,
            output_truncated: false,
            timed_out: false,
            satisfied_by: cockpit_verification::PlannedSatisfaction::Execution,
        };
        reconcile_actual_local_node_projection(&mut planned, &[result]).unwrap();
        assert_eq!(planned[0]["action"], "execute");
        assert_eq!(planned[0]["state"], "unknown");
        assert_eq!(
            planned[0]["reason"],
            "candidate_invalidated_before_execution"
        );
        assert_eq!(planned[0]["reuseAuthorization"], "executed");
        assert!(planned[0]["receiptId"].is_null());
        assert!(planned[0].get("localNodeEvidence").is_none());
        assert!(planned[0].get("localNodeCostCompleteness").is_none());
        assert_ne!(planned[0]["satisfiedBy"], "reused_receipt");
    }
}

#[cfg(test)]
fn run_cli_parser_test(check: fn()) {
    std::thread::Builder::new()
        .stack_size(4 * 1024 * 1024)
        .spawn(check)
        .expect("spawn CLI parser test")
        .join()
        .expect("CLI parser test");
}

#[cfg(test)]
mod ordinary_cli_routes_tests {
    use super::{Cli, CommandKind, ProfileCommand};
    use clap::Parser;
    use std::path::PathBuf;

    #[test]
    fn ordinary_verify_routes_preserve_default_execution_selectors() {
        super::run_cli_parser_test(
            check_ordinary_verify_routes_preserve_default_execution_selectors,
        );
    }

    fn check_ordinary_verify_routes_preserve_default_execution_selectors() {
        for argv in [
            vec!["ai-cockpit", "verify", "--repo", "."],
            vec!["ai-cockpit", "verify", "--repo", ".", "--work-item", "WI-X"],
            vec![
                "ai-cockpit",
                "verify",
                "--repo",
                ".",
                "--command",
                "git",
                "--args=--version",
            ],
        ] {
            let parsed = Cli::try_parse_from(argv).unwrap();
            match parsed.command {
                CommandKind::Verify {
                    node,
                    plan_only,
                    archived_recovery,
                    ..
                } => {
                    assert!(node.is_empty());
                    assert!(!plan_only && !archived_recovery);
                }
                _ => panic!("expected ordinary verify command"),
            }
        }
    }

    #[test]
    fn profile_confirm_keeps_the_existing_cli_form() {
        super::run_cli_parser_test(check_profile_confirm_keeps_the_existing_cli_form);
    }

    fn check_profile_confirm_keeps_the_existing_cli_form() {
        let parsed = Cli::try_parse_from([
            "ai-cockpit",
            "profile",
            "confirm",
            "--repo",
            "provided-repository",
            "--program",
            "/concrete/cargo",
            "--args=check,--locked",
        ])
        .unwrap();
        match parsed.command {
            CommandKind::Profile {
                command:
                    ProfileCommand::Confirm {
                        repo,
                        program,
                        args,
                        ..
                    },
            } => {
                assert_eq!(repo, PathBuf::from("provided-repository"));
                assert_eq!(program, "/concrete/cargo");
                assert_eq!(args, vec!["check", "--locked"]);
            }
            _ => panic!("expected profile confirm command"),
        }
    }
}

mod superseded_review;
