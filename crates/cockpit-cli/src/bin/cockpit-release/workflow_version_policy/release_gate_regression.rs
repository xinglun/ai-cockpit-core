use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use super::{VersionCheck, contains};

const POLICY_PREFIX: &str = "release gate policy failure: ";
const POLICY_STEP: &str = "name: Enforce Rust-only source policy on selected release source";

enum Fault {
    Scoped(String),
    LegacyStructure(u8, &'static str),
    Io(io::Error),
}

impl From<io::Error> for Fault {
    fn from(value: io::Error) -> Self {
        Self::Io(value)
    }
}

fn logical_failure(message: &str) -> Fault {
    Fault::Scoped(message.to_owned())
}

fn subsection<'a>(source: &'a str, start: &str, end: &str, line: u8) -> Result<&'a str, Fault> {
    source
        .split_once(start)
        .map(|(_, body)| body.split_once(end).map_or(body, |(body, _)| body))
        .ok_or(Fault::LegacyStructure(
            line,
            "IndexError: list index out of range",
        ))
}

fn first_index(source: &str, marker: &str, line: u8) -> Result<usize, Fault> {
    source.find(marker).ok_or(Fault::LegacyStructure(
        line,
        "ValueError: substring not found",
    ))
}

fn missing_items(source: &str, required: &[&str], message: &str) -> Result<(), Fault> {
    let missing = required
        .iter()
        .copied()
        .filter(|item| !source.contains(item))
        .collect::<Vec<_>>();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(Fault::Scoped(format!("{message}{}", missing.join(", "))))
    }
}

fn check_predecessor_and_source(workflow: &str) -> Result<(), Fault> {
    let workflow = workflow.replace("\r\n", "\n").replace('\r', "\n");
    let preflight = subsection(&workflow, "  release_preflight:\n", "  build:\n", 7)?;
    let quality = subsection(&workflow, "  source_quality:\n", "  aggregate:\n", 8)?;
    if [
        "legacy_runtime_revision=",
        "STAGE_PREDECESSOR_COMMIT:",
        "__evidence-stage-predecessor",
    ]
    .iter()
    .any(|marker| quality.contains(marker))
    {
        return Err(logical_failure(
            "source quality must not provision retired historical runtimes",
        ));
    }
    let (_, step) = preflight.split_once(POLICY_STEP).ok_or_else(|| {
        logical_failure(
            "release preflight must enforce the Rust-only policy on the immutable source",
        )
    })?;
    let step = step
        .split_once("      - uses:")
        .map_or(step, |(step, _)| step);
    missing_items(
        step,
        &[
            "SOURCE_REVISION",
            "target/release/ai-cockpit __release-source-quality-preflight enforce-source-policy",
        ],
        "release source policy is missing fail-closed bindings: ",
    )?;
    let plan = "name: Plan the strict release quality route";
    if first_index(preflight, "name: Build the shared Rust route tool once", 42)?
        > first_index(preflight, plan, 42)?
    {
        return Err(logical_failure(
            "Rust route tool must be built before the immutable source route",
        ));
    }
    if first_index(preflight, plan, 44)? > first_index(preflight, POLICY_STEP, 44)? {
        return Err(logical_failure(
            "Rust-only source policy must run after the strict route is planned",
        ));
    }
    if !preflight.contains(
        "if: needs.release_input_preflight.outputs.plan_mode != 'post_release_acceptance'",
    ) {
        return Err(logical_failure(
            "pre-release source policy must retain the explicit post-release-only exclusion",
        ));
    }
    let helper = subsection(
        &workflow,
        "  post_release_helper:\n",
        "  release_tools:\n",
        48,
    )?;
    if helper.contains(POLICY_STEP) {
        return Err(logical_failure(
            "post-release acceptance must remain on its reusable-evidence route",
        ));
    }
    Ok(())
}

#[derive(Clone, Copy)]
enum Input {
    Workflow,
    Manifest,
    PlanAdapter,
    WorkItemResolver,
    ReceiptValidator,
    HelperVerifier,
    HandoffDriver,
    ReleaseValidation,
    ReleasePreflight,
    SourceRoute,
}

impl Input {
    fn path(self, repo: &Path) -> PathBuf {
        repo.join(match self {
            Self::Workflow => ".github/workflows/release.yml",
            Self::Manifest => "tests/ci/repository_gate_manifest.json",
            Self::PlanAdapter => "crates/cockpit-cli/src/release_plan_resolution.rs",
            Self::WorkItemResolver => "crates/cockpit-cli/src/work_item_selection/release.rs",
            Self::ReceiptValidator => {
                "crates/cockpit-cli/src/bin/cockpit-release/adopter_receipt.rs"
            }
            Self::HelperVerifier => "tests/ci/gate-plan-artifact/src/verify_release_helper.rs",
            Self::ReleasePreflight => "tests/ci/gate-plan-artifact/src/release_preflight.rs",
            Self::SourceRoute => "crates/cockpit-cli/src/release_plan_resolution/preflight.rs",
            Self::ReleaseValidation => "tests/ci/repository-prechecks/src/release_input.rs",
            Self::HandoffDriver => "tests/ci/gate-plan-artifact/src/release_handoff.rs",
        })
    }
}

enum Rule {
    Require(&'static str, &'static str),
    RequireIn(Input, &'static str, &'static str),
    Forbid(&'static [&'static str], &'static str),
    Matrix,
    CheapPreflightOrder,
    TrustedTransition,
    ManifestGates,
    TestScheduling,
}

fn source_has_marker(path: &Path, marker: &str) -> bool {
    match fs::read(path) {
        Ok(source) => contains(&source, marker),
        Err(error) => {
            eprintln!(
                "cannot read source policy input {}: {error}",
                path.display()
            );
            false
        }
    }
}

fn external_status(status: std::process::ExitStatus) -> ExitCode {
    #[cfg(unix)]
    let code = {
        use std::os::unix::process::ExitStatusExt;
        status
            .code()
            .or_else(|| status.signal().map(|signal| 128 + signal))
    };
    #[cfg(not(unix))]
    let code = status.code();
    ExitCode::from(code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1))
}

fn prebuilt_fact(repo: &Path, mode: &str) -> io::Result<Option<ExitCode>> {
    let Some(binary) =
        env::var_os("AI_COCKPIT_REPOSITORY_GATE_INVENTORY_BIN").filter(|path| !path.is_empty())
    else {
        return Ok(None);
    };
    match Command::new(&binary)
        .args(["__workflow-source-facts", "--repo"])
        .arg(repo)
        .arg(mode)
        .status()
    {
        Ok(status) => Ok(Some(external_status(status))),
        Err(error) => {
            let code = match error.kind() {
                io::ErrorKind::NotFound => 127,
                io::ErrorKind::PermissionDenied
                | io::ErrorKind::IsADirectory
                | io::ErrorKind::NotADirectory => 126,
                _ => return Err(error),
            };
            let binary = Path::new(&binary);
            eprintln!(
                "{POLICY_PREFIX}cannot launch prebuilt source fact checker for {mode} ({}): {error}",
                binary.display(),
            );
            Ok(Some(ExitCode::from(code)))
        }
    }
}

fn fallback_matrix(source: &[u8]) -> Option<String> {
    VersionCheck::OfficialTargets.first_failure(source)
}

fn fallback_manifest(repo: &Path) -> Option<String> {
    let manifest = Input::Manifest.path(repo);
    for (required, message) in [
        (
            "__workspace-package-tests",
            "canonical manifest must derive workspace packages from cargo metadata",
        ),
        (
            r#""workspace_clippy""#,
            "canonical manifest must retain Clippy",
        ),
        (
            r#""workspace_format""#,
            "canonical manifest must retain rustfmt",
        ),
    ] {
        if !source_has_marker(&manifest, required) {
            return Some(message.to_owned());
        }
    }
    None
}

fn fallback_schedule(source: &[u8]) -> Option<String> {
    fn after_indent(line: &[u8]) -> &[u8] {
        let first = line
            .iter()
            .position(|byte| !matches!(byte, b' ' | b'\t' | b'\r' | 0x0b | 0x0c))
            .unwrap_or(line.len());
        &line[first..]
    }

    let mut lines = source.split(|byte| *byte == b'\n');
    if lines.clone().any(|line| {
        let trimmed = after_indent(line);
        trimmed.len() != line.len() && trimmed.starts_with(b"for package in")
    }) {
        return Some("hard-coded package loop is forbidden".to_owned());
    }
    lines
        .any(|line| {
            !after_indent(line).starts_with(b"#")
                && contains(
                    line,
                    "cargo test --workspace --all-targets --all-features --quiet",
                )
        })
        .then(|| "one-shot workspace tests are not deterministic".to_owned())
}

fn rejected(message: &str) -> ExitCode {
    eprintln!("{POLICY_PREFIX}{message}");
    ExitCode::FAILURE
}

pub(crate) fn run(repo: &Path) -> io::Result<ExitCode> {
    let repo = fs::canonicalize(repo)?;
    let workflow = Input::Workflow.path(&repo);
    for (input, message) in [
        (Input::Workflow, "release workflow is missing"),
        (
            Input::ReceiptValidator,
            "acceptance receipt validator is missing",
        ),
    ] {
        if !input.path(&repo).is_file() {
            eprintln!("{message}");
            return Ok(ExitCode::FAILURE);
        }
    }
    let source = fs::read_to_string(&workflow)?;
    if let Err(message) = cockpit_release::workflow_targets::check_release_timeouts(&source) {
        return Ok(rejected(&message));
    }
    match check_predecessor_and_source(&source) {
        Ok(()) => {}
        Err(Fault::Scoped(message)) => {
            eprintln!("{message}");
            return Ok(ExitCode::FAILURE);
        }
        Err(Fault::LegacyStructure(line, message)) => {
            eprintln!(
                "Traceback (most recent call last):\n  File \"<stdin>\", line {line}, in <module>\n{message}"
            );
            return Ok(ExitCode::FAILURE);
        }
        Err(Fault::Io(error)) => return Err(error),
    }
    for rule in RULES {
        let failure = match *rule {
            Rule::Require(text, message) => {
                (!contains(source.as_bytes(), text)).then(|| message.to_owned())
            }
            Rule::RequireIn(input, text, message) => {
                (!source_has_marker(&input.path(&repo), text)).then(|| message.to_owned())
            }
            Rule::Forbid(markers, message) => markers
                .iter()
                .any(|marker| contains(source.as_bytes(), marker))
                .then(|| message.to_owned()),
            Rule::TrustedTransition => {
                VersionCheck::TrustedTransition.first_failure(source.as_bytes())
            }
            Rule::CheapPreflightOrder => {
                VersionCheck::CheapPreflightOrder.first_failure(source.as_bytes())
            }
            Rule::Matrix | Rule::ManifestGates | Rule::TestScheduling => {
                type ClosureEvidence = fn(&Path, &[u8]) -> Option<String>;
                let (phase, fallback): (&str, ClosureEvidence) = match rule {
                    Rule::Matrix => ("release-matrix", |_, bytes| fallback_matrix(bytes)),
                    Rule::ManifestGates => {
                        ("release-workspace-gates", |repo, _| fallback_manifest(repo))
                    }
                    Rule::TestScheduling => ("release-test-scheduling", |_, bytes| {
                        fallback_schedule(bytes)
                    }),
                    _ => unreachable!(),
                };
                if let Some(status) = prebuilt_fact(&repo, phase)? {
                    if status != ExitCode::SUCCESS {
                        return Ok(status);
                    }
                    None
                } else {
                    fallback(&repo, source.as_bytes())
                }
            }
        };
        if let Some(message) = failure {
            return Ok(rejected(&message));
        }
    }
    println!("release gate policy passed");
    Ok(ExitCode::SUCCESS)
}

const RULES: &[Rule] = &[
    Rule::Require(
        "name: Run source quality gates",
        "source quality step is required",
    ),
    Rule::Require(
        "name: Verify the shared runtime shadow policy tool",
        "source quality must verify the same-run checker",
    ),
    Rule::Require(
        "target/release/cockpit-runtime-shadow-policy.sha256",
        "release preflight must carry the producer checksum",
    ),
    Rule::Require(
        "--runtime-shadow-policy-sha256 \"$(cat \"$checker.sha256\")\"",
        "source quality must consume the producer checksum",
    ),
    Rule::Require(
        r#"exec "$source_runner" __repository-gate-execute --hosted-session"#,
        "native source gates must run the selected Rust executor",
    ),
    Rule::Require(
        "__release-source-quality-preflight dispatch-current",
        "normal release must invoke the registered Rust gate dispatcher",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "current release source requires the registered Rust gate manifest",
        "normal release must use the registered gate manifest",
    ),
    Rule::Require(
        "target/release/ai-cockpit __select-historical-gate-runner",
        "historical source gates require the validated ReleasePlan and immutable source",
    ),
    Rule::Require(
        r#"source_runner="$source_target/release/ai-cockpit""#,
        "historical native gates must use the Runtime built from the selected source",
    ),
    Rule::Require(
        "native_gate_args+=(--contract-gate-report \"$source_target/rust-contract-quality-gate.json\")",
        "the Rust release executor must receive the matching Contract gate report",
    ),
    Rule::Require(
        "tests/ci/repository_gate_manifest.json",
        "release must bind the canonical repository gate manifest",
    ),
    Rule::Require(
        "__release-source-quality-preflight plan-route",
        "release must derive a typed route in the shared Rust application",
    ),
    Rule::Matrix,
    Rule::Forbid(
        &["python3 tests/ci/quality_route.py"],
        "compatibility Python route must not be a production release path",
    ),
    Rule::RequireIn(
        Input::SourceRoute,
        r#""--stage", "release""#,
        "release routing must use the release stage floor",
    ),
    Rule::RequireIn(
        Input::SourceRoute,
        r#"["--profile", "strict"]"#,
        "release routing must explicitly require the strict profile",
    ),
    Rule::Require(
        "--route-receipt",
        "release gate execution must consume the typed route receipt",
    ),
    Rule::Require(
        "target/release-quality-route.json",
        "release route receipt must be retained as evidence",
    ),
    Rule::Require(
        "source_target=\"$source_repo/target\"",
        "source validation must define a repository-local evidence root",
    ),
    Rule::Require(
        "--bin cockpit-ci-stage-release-source -- prepare",
        "source validation must copy the route receipt inside the immutable source repository",
    ),
    Rule::Require(
        "--route-receipt \"$source_target/release-quality-route.json\"",
        "source gate execution must consume the repository-local route receipt",
    ),
    Rule::Require(
        "--report \"$source_target/repository-gates.json\"",
        "source gate reports must be written inside the immutable source repository",
    ),
    Rule::Require(
        "--contract-gate-report \"$source_target/rust-contract-quality-gate.json\"",
        "source gate execution must consume the repository-local Contract gate receipt",
    ),
    Rule::Require(
        "export AI_COCKPIT_ISOLATION_BIN=\"$GITHUB_WORKSPACE/target/release/ai-cockpit\"",
        "source gates must receive the shared Rust scanner when the source checkout is nested",
    ),
    Rule::Require(
        "release-source/target/repository-gates.json",
        "source gate reports must be uploaded from their repository-local path",
    ),
    Rule::Require(
        "hashFiles('release-source/target/rust-contract-quality-gate.json')",
        "Contract gate receipts must remain uploadable after a later source gate failure",
    ),
    Rule::Require(
        "release_input_preflight:",
        "cheap release input preflight must run before Runtime compilation",
    ),
    Rule::Require(
        "name: Validate cheap release input and resource identity",
        "cheap release input and resource checks must be explicit",
    ),
    Rule::Require(
        "name: Verify archived release provider binding",
        "archived release must verify the actual merged provider identity",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "/pulls/",
        "provider binding must come from the GitHub API",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--provider-pr-json",
        "provider response must be checked against source and merge identity",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "/branches/main",
        "current main head must come from the GitHub API",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--provider-default-head",
        "provider main ancestry must be checked against the merge",
    ),
    Rule::Require(
        "--manifest-path tests/ci/repository-prechecks/Cargo.toml -- release-input",
        "manual release dispatch must reject missing required tags before compilation",
    ),
    Rule::CheapPreflightOrder,
    Rule::TrustedTransition,
    Rule::Require(
        "work_item_id:",
        "recovery must expose an explicit Work Item identity input",
    ),
    Rule::Require(
        "source_work_item_id:",
        "recovery must expose a separate source-verification Work Item identity input",
    ),
    Rule::Require(
        "source_contract_path:",
        "recovery must expose a separate source-verification Contract path",
    ),
    Rule::Require(
        "--bin cockpit-ci-verify-release-helper -- resolve-release-plan",
        "release selection must use the typed ReleasePlan adapter",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "ReleasePlan::resolve_input",
        "adapter must invoke the shared Rust ReleasePlan implementation",
    ),
    Rule::Require(
        "planDigest",
        "release must persist the canonical ReleasePlan digest",
    ),
    Rule::Require(
        "plan_mode",
        "release stages must consume the resolved ReleasePlan mode",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--work-item-id",
        "optional Work Item input must be appended only when present",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--contract-path",
        "optional Contract input must be appended only when present",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--source-work-item-id",
        "optional source Work Item input must be appended only when present",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--source-contract-path",
        "optional source Contract input must be appended only when present",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "--handoff-run-id",
        "optional handoff input must be appended only when present",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        "if !value.is_empty()",
        "the native resolver driver must omit empty optional arguments",
    ),
    Rule::RequireIn(
        Input::ReleasePreflight,
        r#"resolver_digest(root)? == required("RESOLVER_SHA256")?"#,
        "the native resolver driver must verify the built Runtime digest",
    ),
    Rule::Forbid(
        &["--release-source-revision ''"],
        "empty optional resolver arguments are forbidden",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "work_item_id_required",
        "recovery without an explicit Work Item identity must fail early",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "contract_not_regular",
        "the typed adapter must reject non-regular Contracts",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "source_contract_repository_mismatch",
        "source identity must remain repository-bound",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "source_work_item_id",
        "the resolver must support an explicit source-verification identity",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "source_work_item_id_mismatch",
        "mismatched source identity must fail closed",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "source_contract_not_regular",
        "publication and post-release acceptance must bind a regular source Contract",
    ),
    Rule::RequireIn(
        Input::WorkItemResolver,
        "release_resource_context_missing",
        "publication must reject a Work Item without a bound resource context before build",
    ),
    Rule::RequireIn(
        Input::WorkItemResolver,
        "release_resource_context_provisional",
        "provisional resource bindings must not enter publication",
    ),
    Rule::Require(
        "steps.bind_source_identity.outputs.source_base_revision",
        "release route must bind the source-verification baseline",
    ),
    Rule::Require(
        "steps.bind_source_identity.outputs.source_contract_path",
        "release route must bind the source-verification Contract path",
    ),
    Rule::RequireIn(
        Input::SourceRoute,
        "--validate-receipt",
        "source policy must validate the route receipt",
    ),
    Rule::RequireIn(
        Input::SourceRoute,
        "__first-party-script-policy",
        "source policy must scan the selected release source",
    ),
    Rule::RequireIn(
        Input::SourceRoute,
        "rust_only_source_policy_failed",
        "source policy must retain failure evidence",
    ),
    Rule::Require(
        "release-governance-binding.json",
        "release must retain the governance identity binding",
    ),
    Rule::Require(
        "release-lifecycle-handoff",
        "release must persist one identity-bound lifecycle handoff",
    ),
    Rule::Require(
        "__write-release-lifecycle-handoff",
        "the native lifecycle handoff must persist the exact candidate Runtime digest",
    ),
    Rule::Require(
        "close-inputs/preflight",
        "release close must consume the preflight lifecycle handoff",
    ),
    Rule::Require(
        "governance_binding_failed",
        "release close must fail when lifecycle binding is absent or mismatched",
    ),
    Rule::Require(
        "Checkout immutable release source",
        "release must checkout the immutable source before route planning",
    ),
    Rule::Require("source_quality", "release must have a source-quality phase"),
    Rule::Require(
        "needs.release_preflight.outputs.source_revision",
        "source-quality must consume the immutable source identity from preflight",
    ),
    Rule::Require(
        "--repo \"$source_repo\"",
        "source-quality Contract verification must use the immutable source checkout",
    ),
    Rule::Require(
        "staged_adopter_acceptance:",
        "release must gate publication on staged adopter acceptance",
    ),
    Rule::Require(
        "staged_adopter_upgrade_acceptance:",
        "release must gate publication on staged N-1 acceptance",
    ),
    Rule::Require(
        "--candidate-dir",
        "staged adopter acceptance must consume the candidate artifact",
    ),
    Rule::Require(
        "--to-candidate-dir",
        "staged N-1 acceptance must consume the candidate artifact",
    ),
    Rule::Require(
        r#""$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close" write"#,
        "release close must write evidence with the independent Rust writer",
    ),
    Rule::Require(
        r#""$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close" require-passed"#,
        "release close must require the persisted Rust evidence to pass",
    ),
    Rule::Require(
        r#""$RUNNER_TEMP/release-public-driver/release/cockpit-ci-release-close" select-public-pair"#,
        "public upgrade must select its Release pair with the Rust driver",
    ),
    Rule::Require(
        "adopterAcceptance == \"not_applicable\"",
        "release close must validate the first-release N-1 not-applicable receipt",
    ),
    Rule::Require(
        "\"$validator\" validate-adopter-acceptance-receipt",
        "release close must use the shared acceptance receipt validator",
    ),
    Rule::Require(
        "--kind \"$label\"",
        "release close must validate install and N-1 receipt schemas separately",
    ),
    Rule::RequireIn(
        Input::ReceiptValidator,
        "record[\"releasePublished\"] == true",
        "receipt validator must bind not-applicable N-1 results to the published Release",
    ),
    Rule::Require(
        "needs.publish.result == 'success'",
        "recovery public acceptance must wait for publication success",
    ),
    Rule::Require(
        "needs.publish_handoff.result == 'success'",
        "recovery public acceptance must wait for the publication handoff",
    ),
    Rule::Require(
        "if: always() && needs.publish_handoff.result == 'success'",
        "close must download the handoff receipt only after a successful handoff job",
    ),
    Rule::Require(
        "if: always() && needs.post_release_version_consistency.result == 'success'",
        "close must download the version receipt only after a successful consistency job",
    ),
    Rule::Require(
        "if: always() && needs.adopter_acceptance.result == 'success'",
        "close must download the install receipt only after a successful acceptance job",
    ),
    Rule::Require(
        "if: always() && needs.adopter_upgrade_acceptance.result == 'success'",
        "close must download the upgrade receipt only after a successful acceptance job",
    ),
    Rule::Require(
        "Fail when the close receipt is not passed",
        "close must fail the job when the persisted close receipt is failed",
    ),
    Rule::Require(
        ".state == \"passed\"",
        "close must distinguish a passed receipt from a green summary step",
    ),
    Rule::Require(
        "post_release_acceptance",
        "release must expose an explicit post-release-only acceptance mode",
    ),
    Rule::Require(
        "close_only",
        "release must expose an explicit close-only recovery mode",
    ),
    Rule::Require(
        "reuse_run_id",
        "post-release-only acceptance must identify reusable prior-run evidence",
    ),
    Rule::Require(
        "reuse_acceptance_run_id",
        "close-only recovery must identify the prior acceptance run",
    ),
    Rule::Require(
        "plan_mode == 'close_only'",
        "close-only recovery must explicitly enable the close barrier",
    ),
    Rule::Require(
        "reusedAcceptanceRunId",
        "close-only close evidence must record its source acceptance run",
    ),
    Rule::Require(
        "reused_acceptance_run_invalid",
        "invalid close-only evidence must fail closed with a structured reason",
    ),
    Rule::Require(
        "\"$validator\" reduce-close-state",
        "close state must use the shared fail-closed reducer",
    ),
    Rule::Require(
        "record_release_close_failure acceptance_close_reducer_failed",
        "close must record reducer failures",
    ),
    Rule::Require(
        "reason_json=\"$(jq -cn --args",
        "close must retain failure roots when the Rust tool is unavailable",
    ),
    Rule::Require(
        "record_release_close_failure",
        "close receipt failures must set the final state to failed",
    ),
    Rule::Require(
        "reduced_state=\"$(jq -ers",
        "close receipt must read the Rust reducer state",
    ),
    Rule::Require(
        "post_release_helper",
        "post-release-only acceptance must restore a prebuilt helper without rebuilding",
    ),
    Rule::Require(
        "restore-post-release",
        "post-release-only acceptance must use the native prior-run helper selector",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "&run_id",
        "post-release-only acceptance must download the selected prior-run helper",
    ),
    Rule::Require(
        "gh run download \"$SOURCE_RUN_ID\"",
        "close-only recovery must download prior acceptance evidence instead of rerunning it",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "workflowName",
        "post-release-only acceptance must bind reused helper evidence to the release workflow identity",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "headSha",
        "post-release-only acceptance must retain the reused workflow execution identity",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "releaseToolJob",
        "post-release-only acceptance must bind the reused helper to its successful build job",
    ),
    Rule::Require(
        "Preflight helper handoff protocol compatibility",
        "reused helper protocol must be checked before public acceptance",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        r#".args(["handoff", "--output"])"#,
        "helper compatibility must exercise the actual restored helper",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "fn probe_matches(",
        "helper compatibility must use a distinct synthetic release commit",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "post-release-helper-compatibility.json",
        "helper compatibility result must be persisted",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "helper_handoff_protocol_incompatible",
        "helper protocol failures must have a structured failure code",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        r#""remoteWrites": false"#,
        "helper compatibility probe must declare that it performs no remote writes",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        r#".args(["--package", "cockpit-cli", "--bin", "cockpit-release"])"#,
        "incompatible helper recovery may rebuild only the release helper",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "post-release-helper-repair.json",
        "helper-only repair result must be persisted",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        "buildCount",
        "helper-only repair result must record its build count",
    ),
    Rule::RequireIn(
        Input::HelperVerifier,
        r#""productPackagesRebuilt": false"#,
        "helper-only repair must not rebuild product packages",
    ),
    Rule::Require(
        "recheck-provider-identity",
        "publication must recheck the immutable tag and provider identity with the Rust driver",
    ),
    Rule::Require(
        "recover-public-handoff",
        "post-release-only acceptance must use the Rust public handoff recovery",
    ),
    Rule::RequireIn(
        Input::HandoffDriver,
        "https://github.com/{repository}/releases/download/{tag}/",
        "post-release-only acceptance must download immutable public Release assets",
    ),
    Rule::RequireIn(
        Input::HandoffDriver,
        "verify-provider-release",
        "post-release-only acceptance must validate the recovered public Release",
    ),
    Rule::Require(
        "plan_mode == 'post_release_acceptance'",
        "post-release-only acceptance must be explicit in the resolved plan",
    ),
    Rule::Require(
        "plan_mode != 'post_release_acceptance'",
        "publication jobs must be skipped for post-release-only acceptance",
    ),
    Rule::Require(
        "needs: [publish, release_input_preflight]",
        "version consistency must run without publish in post-release-only mode",
    ),
    Rule::Require(
        "needs: [publish_handoff, release_tools, post_release_helper, release_input_preflight]",
        "install must use the mode-specific helper dependency",
    ),
    Rule::Require(
        "needs: [publish, publish_handoff, release_tools, post_release_helper, release_input_preflight]",
        "upgrade must use the mode-specific helper dependency",
    ),
    Rule::Require(
        "needs.post_release_helper.result",
        "public acceptance must wait for helper restoration",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        r#"input("EVENT_NAME")? != "workflow_dispatch""#,
        "release input validation must be limited to explicit dispatches",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        "let scoped_selections = [stage_intel, stage_apple_silicon, publish_intel]",
        "publication tag guard must include all scoped macOS routes",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        r#"if !(scoped_selections != 0 || publish_candidate == "true")"#,
        "publication must use the explicit tag identity guard",
    ),
    Rule::Require(
        "publish_candidate",
        "normal publication must have a distinct typed dispatch input",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        r#"["cat-file", "-t", &tag]"#,
        "publication must require an annotated tag",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        r#"["ls-remote", "origin", &reference]"#,
        "publication must bind the local tag to the remote immutable tag identity before compilation",
    ),
    Rule::RequireIn(
        Input::HandoffDriver,
        r#"manifest["commit"] == peeled"#,
        "publication must bind the manifest to the remote tag commit",
    ),
    Rule::Forbid(
        &[
            "publish_existing_tag:",
            "github.event.inputs.publish_existing_tag",
        ],
        "historical release recovery cannot be selected by the workflow",
    ),
    Rule::RequireIn(
        Input::ReleaseValidation,
        "historical release recovery is retired",
        "the input gate must reject retired historical recovery requests",
    ),
    Rule::RequireIn(
        Input::PlanAdapter,
        "historical_release_recovery_retired",
        "the release plan resolver must reject retired historical recovery requests",
    ),
    Rule::Require(
        "plan_mode == 'normal_release'",
        "normal publication must be selected by the resolved plan",
    ),
    Rule::Forbid(
        &["temporary_release_exception", "temporaryReleaseException"],
        "version-specific temporary release exception remains in workflow",
    ),
    Rule::Forbid(
        &[
            "github.event_name == 'push'",
            "startsWith(github.ref, 'refs/tags/')",
        ],
        "implicit tag-triggered publication route must be absent",
    ),
    Rule::ManifestGates,
    Rule::Forbid(
        &["--command"],
        "arbitrary command substitution is forbidden",
    ),
    Rule::TestScheduling,
];

#[cfg(test)]
mod tests {
    use super::{Fault, check_predecessor_and_source, missing_items};

    #[test]
    fn predecessor_lists_every_missing_marker_in_policy_order() {
        let Err(Fault::Scoped(message)) =
            missing_items("third", &["second", "first", "third"], "missing: ")
        else {
            panic!("missing markers must be reported");
        };
        assert_eq!(message, "missing: second, first");
    }

    #[test]
    fn malformed_source_reports_the_first_missing_structure() {
        assert!(matches!(
            check_predecessor_and_source("  build:\n"),
            Err(Fault::LegacyStructure(7, _))
        ));
        assert!(matches!(
            check_predecessor_and_source("  release_preflight:\r\n  build:\r\n"),
            Err(Fault::LegacyStructure(8, _))
        ));
    }
}
