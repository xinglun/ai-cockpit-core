use super::*;

#[derive(Debug, Parser)]
#[command(
    about = "Inspect, verify and govern repository work with explicit authority and evidence"
)]
#[command(name = "ai-cockpit", version)]
pub(super) struct Cli {
    #[arg(
        help = "Explicit request-scoped caller metadata, never inferred from a policy or environment"
    )]
    #[arg(long, global = true)]
    pub(super) task_caller: Option<PathBuf>,
    #[command(subcommand)]
    pub(super) command: CommandKind,
}

#[derive(Debug, Subcommand)]
pub(super) enum CommandKind {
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
        about = "Check and submit the exact staged project rule for an ordinary Work Item to its exact configured local or canonical SSH Git destination"
    )]
    SubmitProjectRule {
        #[arg(
            long,
            help = "Linked Work Item checkout containing only the staged project rule"
        )]
        repo: PathBuf,
        #[arg(
            long,
            help = "Current Work Item with the project rule in its Contract scope"
        )]
        work_item: String,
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
        #[arg(
            help = "Typed deliverable: repository_work or project_operation:<operation-id>; required before managed start"
        )]
        #[arg(long)]
        deliverable: Option<String>,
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
                cockpit_interface::interface_description::WORK_ITEM_OUTCOME_LANGUAGE_VALUES.iter().copied()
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
                cockpit_interface::interface_description::WORK_ITEM_OUTCOME_LANGUAGE_VALUES.iter().copied()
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
                cockpit_interface::interface_description::WORK_ITEM_OUTCOME_LANGUAGE_VALUES.iter().copied()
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
                cockpit_interface::interface_description::WORK_ITEM_OUTCOME_LANGUAGE_VALUES.iter().copied()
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
        #[arg(
            long,
            requires = "work_item",
            conflicts_with_all = ["command", "node", "args", "workers", "stage", "timeout_seconds", "fresh", "plan_only", "base_revision", "archived_recovery"],
            help = "Finish recording the exact stored verification attempt without running verification commands again"
        )]
        record_existing_attempt: Option<String>,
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
        about = "Build or validate the shared Rust CI gate plan from the repository manifest"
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
pub(super) enum PortableEvidenceCommand {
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
pub(super) enum EvidenceCommand {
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
pub(super) enum AuditCommand {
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
        #[arg(
            help = "File export is unavailable without a verified destination; omit for the existing console report"
        )]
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
pub(super) struct AuditQueryArgs {
    #[arg(help = "Filter by Work Item identifier")]
    #[arg(long)]
    pub(super) work_item_id: Option<String>,
    #[arg(help = "Inclusive lower timestamp bound for the audit query")]
    #[arg(long)]
    pub(super) from: Option<String>,
    #[arg(help = "Inclusive upper timestamp bound for the audit query")]
    #[arg(long)]
    pub(super) to: Option<String>,
    #[arg(help = "Filter by reported model label; the label remains a caller claim")]
    #[arg(long)]
    pub(super) reported_model: Option<String>,
    #[arg(help = "Filter audit observations by their recorded actor")]
    #[arg(long)]
    pub(super) actor: Option<String>,
    #[arg(help = "Filter by audit event type")]
    #[arg(long)]
    pub(super) event_type: Option<String>,
    #[arg(help = "Maximum number of events to return in this page")]
    #[arg(long)]
    pub(super) limit: Option<u16>,
    #[arg(help = "Pagination cursor returned by the previous query")]
    #[arg(long)]
    pub(super) cursor: Option<String>,
    #[arg(help = "IANA time zone for human-readable timestamps")]
    #[arg(long)]
    pub(super) display_timezone: Option<String>,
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
pub(super) enum AgentCommand {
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
pub(super) enum AgentProviderArg {
    Auto,
    GenericAgentsMd,
    Codex,
    Claude,
    Gemini,
    Cursor,
}

impl AgentProviderArg {
    pub(super) fn provider(&self) -> Option<AgentProvider> {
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
pub(super) enum KnowledgeCommand {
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
        #[arg(long, conflicts_with_all = ["v2", "topic", "state", "component"])]
        #[arg(
            help = "Read bounded facts from verified archived Work Items without materializing knowledge"
        )]
        experience: bool,
        #[arg(long, requires = "experience")]
        #[arg(help = "Match archive scope to the latest effective scope of this active Work Item")]
        context_work_item: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
pub(super) enum WorkItemCommand {
    #[command(
        about = "Publish the current Work Item branch after checking the Work Item, current project rules, exact commit and destination; pushes made any other way are not controlled"
    )]
    PublishBranch {
        #[arg(help = "Linked Work Item checkout whose current branch is published")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
    },
    #[command(
        about = "Record the responsible person's self-declared decision on the branch publication this Work Item is waiting on; an Agent must not decide it"
    )]
    BranchPublicationDecision {
        #[arg(help = "Linked Work Item checkout that is waiting on the publication")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Exact request identifier shown with the waiting publication")]
        #[arg(long)]
        request: String,
        #[arg(help = "approve_branch_publication or reject_branch_publication")]
        #[arg(long)]
        human_decision: String,
        #[arg(help = "Actor identity explicitly supplied for the decision or observation")]
        #[arg(long)]
        actor: String,
        #[arg(help = "Concrete source of the actual decision authority")]
        #[arg(long)]
        authority_source: String,
        #[arg(help = "Reason supporting the explicit decision or recovery")]
        #[arg(long)]
        reason: String,
    },
    #[command(
        about = "Record the responsible person's self-declared decision on the project rule change this Work Item is waiting on; an Agent must not decide it"
    )]
    RuleChangeDecision {
        #[arg(help = "Linked Work Item checkout that is waiting on the change")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Work Item identifier")]
        #[arg(long)]
        id: String,
        #[arg(help = "Exact request identifier shown with the waiting change")]
        #[arg(long)]
        request: String,
        #[arg(help = "approve_rule_change or reject_rule_change")]
        #[arg(long)]
        human_decision: String,
        #[arg(help = "Actor identity explicitly supplied for the decision or observation")]
        #[arg(long)]
        actor: String,
        #[arg(help = "Concrete source of the actual decision authority")]
        #[arg(long)]
        authority_source: String,
        #[arg(help = "Reason supporting the explicit decision or recovery")]
        #[arg(long)]
        reason: String,
    },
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
        query: cockpit_interface::interface_description::WorkItemOutcomeQueryArgs,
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
        about = "Plan exact protected archive journal settlement without writes; use --apply with the matching plan digest to clear only that journal"
    )]
    SettleArchive {
        #[arg(
            long,
            help = "Repository checkout holding the committed archive journal"
        )]
        repo: PathBuf,
        #[arg(long, help = "Exact archived Work Item identifier")]
        id: String,
        #[arg(
            long,
            requires = "settlement_binding_digest",
            help = "Explicitly clear only the exact journal identified by the plan"
        )]
        apply: bool,
        #[arg(
            long,
            requires = "apply",
            help = "Exact settlementBindingDigest returned by a read-only plan"
        )]
        settlement_binding_digest: Option<cockpit_core::Digest>,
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
    #[command(about = "Record an exact reviewed head for read-only recovery after a hosted merge")]
    HostedHandoffRegister {
        #[arg(help = "Original Work Item checkout")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(help = "Finished Work Item identifier")]
        #[arg(long)]
        id: String,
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
            help = "Check whether the authorized superseded review can be closed exactly; built-in providers only observe"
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
        #[arg(
            long,
            help = "Observe a separately bound remote branch without proving deletion"
        )]
        observe_remote: bool,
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
        #[arg(
            long,
            help = "Resume approved local cleanup for this exact binding digest"
        )]
        apply_binding: Option<cockpit_core::Digest>,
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
        about = "Reopen an archived Work Item under the legacy decision or an exact prepared delegation. History is preserved under archive-history and the retry boundary applies",
        group(clap::ArgGroup::new("reopen_decision").args(["input", "delegated", "prepare_delegated", "resume_prepared"]).required(true))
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
        #[arg(
            long,
            help = "JSON targetIntent for preparing an exact reopen through a trusted read-only host"
        )]
        prepare_delegated: Option<PathBuf>,
        #[arg(
            long,
            help = "JSON targetIntent and unchanged decisionBytes for resuming the approved prepared reopen"
        )]
        resume_prepared: Option<PathBuf>,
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

use cockpit_interface::recovery_workflow::{
    PROCESS_CLEANUP, PROTECTED_ARCHIVE_SETTLEMENT, RETAINED_VERIFICATION_RECORD, RecoveryWorkflow,
};

impl CommandKind {
    pub(super) fn workflow_recovery(&self) -> Option<RecoveryWorkflow> {
        match self {
            Self::Verify {
                record_existing_attempt: Some(_),
                ..
            } => Some(RETAINED_VERIFICATION_RECORD),
            Self::WorkItem { command } => match command.workflow_intake() {
                WorkItemWorkflowIntake::RecoveryMutation { workflow, .. } => Some(*workflow),
                WorkItemWorkflowIntake::Unreviewed => None,
            },
            _ => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum WorkItemWorkflowIntake<'a> {
    RecoveryMutation {
        workflow: &'static RecoveryWorkflow,
        repo: &'a Path,
        id: &'a str,
    },
    Unreviewed,
}

impl WorkItemCommand {
    pub(super) fn workflow_intake(&self) -> WorkItemWorkflowIntake<'_> {
        match self {
            Self::SettleArchive {
                repo,
                id,
                apply: true,
                ..
            } => WorkItemWorkflowIntake::RecoveryMutation {
                workflow: &PROTECTED_ARCHIVE_SETTLEMENT,
                repo,
                id,
            },
            Self::ProcessCleanup { repo, id } => WorkItemWorkflowIntake::RecoveryMutation {
                workflow: &PROCESS_CLEANUP,
                repo,
                id,
            },
            Self::ActivationRecovery { .. }
            | Self::New { .. }
            | Self::RevalidateAmendment { .. }
            | Self::Amend { .. }
            | Self::Amendments { .. }
            | Self::RevalidateArchived { .. }
            | Self::Approach { .. }
            | Self::Outcome { .. }
            | Self::Usage { .. }
            | Self::MaterialReview { .. }
            | Self::AuthorizationManifest { .. }
            | Self::SettleArchive { apply: false, .. }
            | Self::ReconcileArtifacts { .. }
            | Self::Retire { .. }
            | Self::HostedHandoffRegister { .. }
            | Self::SupersededReviewPlan { .. }
            | Self::WithdrawnReview { .. }
            | Self::FinalizePlan { .. }
            | Self::Finalize { .. }
            | Self::FinalizeVerify { .. }
            | Self::OrdinaryCleanup { .. }
            | Self::FinalizeRecovery { .. }
            | Self::FinalizeRecoveryPlan { .. }
            | Self::LegacyCloseoutSourcePlan { .. }
            | Self::LegacyCloseoutSourceRecord { .. }
            | Self::CloseoutRecoveryPlan { .. }
            | Self::CloseoutRecover { .. }
            | Self::Status { .. }
            | Self::Inspect { .. }
            | Self::Declare { .. }
            | Self::Validate { .. }
            | Self::Controls { .. }
            | Self::Recover { .. }
            | Self::Reopen { .. }
            | Self::ScopeReview { .. }
            | Self::ReopenDelegate { .. }
            | Self::RecoverSelectedSuccessorLineage { .. }
            | Self::Boundary { .. }
            | Self::Slot { .. }
            | Self::Coordination { .. }
            | Self::Composition { .. }
            | Self::PublishBranch { .. }
            | Self::BranchPublicationDecision { .. }
            | Self::RuleChangeDecision { .. } => WorkItemWorkflowIntake::Unreviewed,
        }
    }
}

#[cfg(test)]
mod workflow_intake_tests {
    use super::*;

    #[test]
    fn process_cleanup_intake_requires_its_recovery_mutation_gate() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(check_process_cleanup_binding)
            .expect("start real CLI parser fixture")
            .join()
            .expect("verify process-cleanup workflow intake");
    }

    fn require_registered_process_cleanup(
        gates: &[serde_json::Value],
        gate: &str,
    ) -> Result<(), &'static str> {
        const SELECTOR: &str = "command_schema::workflow_intake_tests::process_cleanup_intake_requires_its_recovery_mutation_gate";
        let mut matches = gates
            .iter()
            .filter(|entry| entry["id"].as_str() == Some(gate));
        let Some(entry) = matches.next() else {
            return Err("native gate is not registered");
        };
        if matches.next().is_some() {
            return Err("native gate is registered more than once");
        }
        if !entry["command"]
            .as_array()
            .is_some_and(|args| args.iter().any(|arg| arg.as_str() == Some(SELECTOR)))
        {
            return Err("native gate does not execute this intake selector");
        }
        Ok(())
    }

    #[test]
    fn actual_cli_recovery_entries_require_a_gate_proof_and_credential_source() {
        std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(check_paired_cli_recovery_entries)
            .unwrap()
            .join()
            .unwrap();
    }

    fn check_paired_cli_recovery_entries() {
        use cockpit_interface::recovery_workflow::RecoveryCredential;
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let manifest: serde_json::Value = serde_json::from_slice(
            &std::fs::read(root.join("tests/ci/repository_gate_manifest.json")).unwrap(),
        )
        .unwrap();
        let gates = manifest["gates"].as_array().unwrap();
        let digest = format!("sha256:{}", "a".repeat(64));
        for (args, expected) in [
            (
                vec!["work-item", "settle-archive", "--repo", ".", "--id", "WI-X"],
                None,
            ),
            (
                vec![
                    "work-item",
                    "settle-archive",
                    "--repo",
                    ".",
                    "--id",
                    "WI-X",
                    "--apply",
                    "--settlement-binding-digest",
                    &digest,
                ],
                Some(PROTECTED_ARCHIVE_SETTLEMENT),
            ),
            (
                vec![
                    "verify",
                    "--repo",
                    ".",
                    "--work-item",
                    "WI-X",
                    "--record-existing-attempt",
                    &digest,
                ],
                Some(RETAINED_VERIFICATION_RECORD),
            ),
            (
                vec![
                    "verify",
                    "--repo",
                    ".",
                    "--work-item",
                    "WI-X",
                    "--plan-only",
                ],
                None,
            ),
            (
                vec![
                    "work-item",
                    "process-cleanup",
                    "--repo",
                    ".",
                    "--id",
                    "WI-X",
                ],
                Some(PROCESS_CLEANUP),
            ),
        ] {
            let parsed = Cli::try_parse_from(std::iter::once("ai-cockpit").chain(args)).unwrap();
            let found = parsed.command.workflow_recovery();
            assert_eq!(found, expected);
            if let Some(contract) = found {
                let covered = |rows: &[serde_json::Value]| {
                    rows.iter()
                        .filter(|row| row["id"].as_str() == Some(contract.gate))
                        .count()
                        == 1
                        && root.join(contract.proof).is_file()
                        && contract.visible_evidence.is_none_or(|visible| {
                            root.join(visible.proof).is_file()
                                && rows
                                    .iter()
                                    .filter(|row| {
                                        visible.matches(
                                            row["id"].as_str().unwrap_or_default(),
                                            row["command"]
                                                .as_array()
                                                .into_iter()
                                                .flatten()
                                                .filter_map(serde_json::Value::as_str),
                                            row["impactInputs"]
                                                .as_array()
                                                .into_iter()
                                                .flatten()
                                                .filter_map(serde_json::Value::as_str),
                                        )
                                    })
                                    .count()
                                    == 1
                        })
                };
                assert!(
                    covered(gates),
                    "missing mutation or visible-evidence gate/proof: {}",
                    contract.step
                );
                let without = |id| {
                    gates
                        .iter()
                        .filter(|row| row["id"].as_str() != Some(id))
                        .cloned()
                        .collect::<Vec<_>>()
                };
                assert!(
                    !covered(&without(contract.gate)),
                    "missing mutation enrollment looked valid"
                );
                if let Some(visible) = contract.visible_evidence {
                    assert!(
                        !covered(&without(visible.gate)),
                        "missing evidence enrollment looked valid"
                    );
                    let mut misbound = gates.clone();
                    let row = misbound
                        .iter_mut()
                        .find(|row| row["id"].as_str() == Some(visible.gate))
                        .unwrap();
                    row["command"]
                        .as_array_mut()
                        .unwrap()
                        .retain(|argument| argument.as_str() != Some(visible.selector));
                    assert!(
                        !covered(&misbound),
                        "evidence gate without its real selector looked valid"
                    );
                }
            }
        }
        assert!(matches!(
            PROTECTED_ARCHIVE_SETTLEMENT.credential,
            RecoveryCredential::ReadOnlyPlan {
                cli_plan: "work-item settle-archive",
                mcp_tool: "work_item_settle_archive",
                mcp_action: "plan",
                result_field: "settlementBindingDigest"
            }
        ));
        assert_eq!(
            cockpit_interface::retained_record_route!(true, false),
            Err(())
        );
        assert_eq!(
            cockpit_interface::retained_record_route!(true, true),
            Ok(true)
        );
        assert_eq!(
            cockpit_interface::retained_record_route!(false, false),
            Ok(false)
        );
        assert!(matches!(
            RETAINED_VERIFICATION_RECORD.credential,
            RecoveryCredential::AuthorizedStatus {
                cli_status: "work-item status",
                mcp_status: "work_item_status",
                binding: "attemptId"
            }
        ));
        for args in [
            vec![
                "work-item",
                "settle-archive",
                "--repo",
                ".",
                "--id",
                "WI-X",
                "--apply",
            ],
            vec![
                "verify",
                "--repo",
                ".",
                "--record-existing-attempt",
                &digest,
            ],
        ] {
            assert!(Cli::try_parse_from(std::iter::once("ai-cockpit").chain(args)).is_err());
        }
    }

    fn check_process_cleanup_binding() {
        let parsed = Cli::try_parse_from([
            "ai-cockpit",
            "work-item",
            "process-cleanup",
            "--repo",
            ".",
            "--id",
            "WI-TEST",
        ])
        .expect("parse genuine process-cleanup entry");
        let CommandKind::WorkItem { command } = parsed.command else {
            panic!("process cleanup did not enter the Work Item command family");
        };
        let WorkItemWorkflowIntake::RecoveryMutation { workflow, repo, id } =
            command.workflow_intake()
        else {
            panic!("process cleanup fell through without a recovery mutation classification");
        };
        assert_eq!(workflow, &PROCESS_CLEANUP);
        let gate = workflow.gate;
        let manifest_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/ci/repository_gate_manifest.json");
        let manifest_bytes = std::fs::read(manifest_path).expect("canonical repository gates");
        let manifest: serde_json::Value =
            serde_json::from_slice(&manifest_bytes).expect("parse current gate manifest");
        let gates = manifest["gates"].as_array().expect("gate inventory");
        require_registered_process_cleanup(gates, gate).expect(
            "work-item process-cleanup is a real recovery mutation but missing its native workflow registration",
        );
        let mut missing = gates.clone();
        missing.retain(|entry| entry["id"].as_str() != Some(gate));
        assert!(require_registered_process_cleanup(&missing, gate).is_err());
        assert_eq!(repo, Path::new("."));
        assert_eq!(id, "WI-TEST");

        let parsed = Cli::try_parse_from([
            "ai-cockpit",
            "work-item",
            "status",
            "--repo",
            ".",
            "--id",
            "WI-TEST",
        ])
        .expect("parse genuine status entry");
        let CommandKind::WorkItem { command } = parsed.command else {
            panic!("status did not enter the Work Item command family");
        };
        assert_eq!(
            command.workflow_intake(),
            WorkItemWorkflowIntake::Unreviewed
        );
    }
}

#[derive(Debug, Subcommand)]
pub(super) enum WorkItemUsageCommand {
    #[command(about = "Import exact counters from one explicitly supplied completed response")]
    Import {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(long, help = cockpit_interface::interface_description::WORK_ITEM_USAGE_IMPORT_INPUT_DESCRIPTION)]
        input: PathBuf,
    },
    #[command(about = "Append one strict UsageRecordRequest JSON claim")]
    Record {
        #[arg(help = "Repository checkout to inspect or operate on")]
        #[arg(long)]
        repo: PathBuf,
        #[arg(long, help = cockpit_interface::interface_description::WORK_ITEM_USAGE_RECORD_INPUT_DESCRIPTION)]
        input: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
pub(super) enum WorkItemMaterialReviewCommand {
    #[command(
        about = cockpit_interface::interface_description::MATERIAL_CANDIDATE_PRESERVE_DESCRIPTION
    )]
    Preserve {
        #[arg(long, help = "Repository path for source identity.")]
        repo: PathBuf,
        #[arg(long, help = "Active Work Item identifier.")]
        id: String,
    },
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
    #[command(
        about = cockpit_interface::interface_description::MATERIAL_CANDIDATE_FREEZE_DESCRIPTION,
        group = clap::ArgGroup::new("freeze-mode").required(true).args(["message", "apply"])
    )]
    Freeze {
        #[arg(long, help = "Repository path for source identity.")]
        repo: PathBuf,
        #[arg(long, help = "Active Work Item identifier.")]
        id: String,
        #[arg(long, help = cockpit_interface::interface_description::MATERIAL_CANDIDATE_MESSAGE_DESCRIPTION)]
        message: Option<String>,
        #[arg(long, help = cockpit_interface::interface_description::MATERIAL_CANDIDATE_APPLY_DESCRIPTION)]
        apply: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub(super) enum WorkItemAuthorizationManifestCommand {
    #[command(about = "Plan one local owner review for exact prepared Work Items")]
    InitialPlan {
        #[arg(long, help = "Repository path for exact prepared Work Item bindings.")]
        repo: PathBuf,
        #[arg(long, help = "Strict JSON request for the initial owner batch plan.")]
        input: PathBuf,
    },
    #[command(
        about = "Record one exact local owner decision without claiming authenticated identity"
    )]
    InitialReview {
        #[arg(long, help = "Repository path for exact prepared Work Item bindings.")]
        repo: PathBuf,
        #[arg(
            long,
            help = "Strict JSON request for the initial owner batch decision."
        )]
        input: PathBuf,
    },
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
pub(super) enum WorkItemActivationRecoveryCommand {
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
pub(super) enum WorkItemSlotCommand {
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
pub(super) enum WorkItemCoordinationCommand {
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
pub(super) enum CapabilityCommand {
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
                cockpit_interface::interface_description::CAPABILITY_SHOW_FORMAT_VALUES.iter().copied()
            ),
            default_value = cockpit_interface::interface_description::CAPABILITY_SHOW_DEFAULT_FORMAT
        )]
        format: String,
        #[arg(help = "Language for Markdown labels; structured JSON is language-neutral")]
        #[arg(
            long,
            value_parser = clap::builder::PossibleValuesParser::new(
                cockpit_interface::interface_description::CAPABILITY_SHOW_LANGUAGE_VALUES.iter().copied()
            ),
            default_value = cockpit_interface::interface_description::CAPABILITY_SHOW_DEFAULT_LANGUAGE
        )]
        language: String,
    },
}

#[derive(Debug, Subcommand)]
pub(super) enum ProfileCommand {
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
pub(super) enum MigrateCommand {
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
            help = "Apply only after reviewing the plan and stopping old and new Runtime sessions; requires one checkout and no active or unknown Work Items"
        )]
        #[arg(long)]
        approved: bool,
    },
}
