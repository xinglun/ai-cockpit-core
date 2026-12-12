use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use clap::Parser;
use cockpit_core::Digest;
use cockpit_protocol::{
    ReleaseEvidenceBinding, ReleasePlan, ReleasePlanEnvelope, ReleasePublishTarget,
    ReleaseRequestInput,
};
use serde_json::{Value, json};

mod preflight;
pub(crate) mod source_provider;

#[derive(Parser)]
#[command(name = "ai-cockpit __resolve-release-plan")]
struct Options {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    event: String,
    #[arg(long)]
    head: String,
    #[arg(long)]
    from_tag: String,
    #[arg(long)]
    to_tag: String,
    #[arg(long)]
    output: PathBuf,
    #[arg(long, default_value = "false")]
    publish_existing_tag: String,
    #[arg(long, default_value = "false")]
    publish_candidate: String,
    #[arg(long)]
    publish_target: Option<ReleasePublishTarget>,
    #[arg(long, default_value = "false")]
    publish_selected_platform: String,
    #[arg(long, default_value = "false")]
    post_release_acceptance: String,
    #[arg(long, default_value = "false")]
    close_only: String,
    #[arg(long)]
    work_item_id: Option<String>,
    #[arg(long)]
    contract_path: Option<PathBuf>,
    #[arg(long)]
    source_work_item_id: Option<String>,
    #[arg(long)]
    source_contract_path: Option<PathBuf>,
    #[arg(long)]
    handoff_run_id: Option<String>,
    #[arg(long)]
    reuse_run_id: Option<String>,
    #[arg(long)]
    reuse_acceptance_run_id: Option<String>,
    #[arg(long)]
    recovery_evidence: Vec<PathBuf>,
    #[arg(long)]
    release_source_revision: Option<String>,
    #[arg(long, conflicts_with_all = ["release_source_revision", "source_only_pull_request", "source_only_ci_run"])]
    archived_destination_binding: Option<String>,
    #[arg(long, requires = "source_only_ci_run")]
    source_only_pull_request: Option<std::num::NonZeroU64>,
    #[arg(long, requires = "source_only_pull_request")]
    source_only_ci_run: Option<std::num::NonZeroU64>,
    #[arg(long, requires_all = ["source_only_pull_request", "source_only_ci_run"])]
    source_only_preview: bool,
}

#[derive(Debug)]
struct Rejection {
    code: &'static str,
    message: String,
}

type Resolution<T> = Result<T, Rejection>;

fn reject(code: &'static str, message: impl Into<String>) -> Rejection {
    Rejection {
        code,
        message: message.into(),
    }
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    let options = match Options::try_parse_from(
        std::iter::once(OsString::from("__resolve-release-plan")).chain(arguments),
    ) {
        Ok(options) => options,
        Err(error) => {
            let code = if error.use_stderr() { 64 } else { 0 };
            let _ = error.print();
            return code;
        }
    };
    if options.event != "workflow_dispatch" {
        eprintln!("release plan requires workflow_dispatch");
        return 2;
    }
    let root = match options.repo.canonicalize() {
        Ok(root) => root,
        Err(error) => {
            eprintln!("cannot resolve repository: {error}");
            return 2;
        }
    };
    let output_path = root.join(&options.output);
    let (record, status) = match resolve(&root, &options) {
        Ok(envelope) => (serde_json::to_value(envelope), 0),
        Err(error) => {
            eprintln!("{}: {}", error.code, error.message);
            (
                Ok(json!({
                    "schemaVersion": 1,
                    "state": "failed",
                    "failureCode": error.code,
                    "message": error.message,
                    "headRevision": options.head,
                })),
                2,
            )
        }
    };
    let result = (|| -> anyhow::Result<()> {
        let record = record?;
        if let Some(parent) = output_path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(
            &output_path,
            format!("{}\n", serde_json::to_string_pretty(&record)?),
        )?;
        Ok(())
    })();
    if let Err(error) = result {
        eprintln!("write ReleasePlan output: {error}");
        return 2;
    }
    status
}

pub(crate) fn run_source_quality_preflight(
    arguments: impl Iterator<Item = OsString>,
) -> anyhow::Result<i32> {
    use anyhow::{Context, ensure};
    use cockpit_verification::gate_plan::GatePlan;

    let workflow = std::env::current_dir()?.canonicalize()?;
    let arguments = arguments.collect::<Vec<_>>();
    match arguments.as_slice() {
        [operation] if operation == "plan-route" => return preflight::plan_route(&workflow),
        [operation] if operation == "enforce-source-policy" => {
            return preflight::enforce_policy(&workflow);
        }
        _ => {}
    }
    let source = workflow.join("release-source");
    ensure!(
        source.canonicalize()? == source,
        "release source must be the selected checkout"
    );
    let expected = std::env::var("EXPECTED_RELEASE_SOURCE")?;
    let output = git(&source, &["--no-replace-objects", "rev-parse", "HEAD"])
        .context("read release source revision")?;
    ensure!(
        revision(&expected) && output.stdout.strip_suffix(b"\n") == Some(expected.as_bytes()),
        "selected release checkout does not match the resolved source revision"
    );
    match arguments.as_slice() {
        [operation] if operation == "workspace-versions" => {
            let output = Command::new("cargo")
                .args(["metadata", "--locked", "--format-version", "1"])
                .current_dir(&source)
                .output()
                .context("read the release workspace metadata")?;
            ensure!(
                output.status.success(),
                "release workspace metadata failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            let metadata: Value = serde_json::from_slice(&output.stdout)?;
            let packages = metadata["packages"]
                .as_array()
                .context("release workspace has no packages")?;
            let mut cli = packages
                .iter()
                .filter(|package| package["name"] == "cockpit-cli");
            let version = cli
                .next()
                .and_then(|package| package["version"].as_str())
                .context("release workspace has no cockpit-cli version")?;
            ensure!(
                cli.next().is_none(),
                "release workspace has multiple cockpit-cli packages"
            );
            ensure!(
                packages
                    .iter()
                    .filter(|package| package["source"].is_null())
                    .all(|package| package["version"].as_str() == Some(version)),
                "release source workspace packages do not share the version {version}"
            );
            Ok(0)
        }
        #[cfg(unix)]
        [operation] if operation == "dispatch-quality" => {
            dispatch_source_quality(&workflow, &source, &expected)
        }
        #[cfg(target_os = "linux")]
        [operation] if operation == "dispatch-current" => {
            dispatch_current_source(&workflow, &source, &expected)
        }
        [operation] if operation == "contract-gate" => {
            let receipt = crate::local_repository_gates::resolve_repo_file(
                &source,
                Path::new("target/release-quality-route.json"),
                "release route",
            )?;
            let route: GatePlan =
                crate::local_repository_gates::read_json_regular(&receipt, "release route")?;
            route
                .validate_receipt_digest()
                .map_err(|error| anyhow::anyhow!("{error:?}"))?;
            ensure!(
                route.stage == "release" && route.head_revision == expected,
                "release quality receipt is bound to another source or stage"
            );
            crate::repository_gate_inventory::validate_release_execution_receipt(
                &source, &route, &expected,
            )?;
            let Some(contract) = route.contract_path.filter(|path| !path.is_empty()) else {
                return Ok(0);
            };
            let contract = crate::local_repository_gates::resolve_repo_file(
                &source,
                Path::new(&contract),
                "release Contract",
            )?;
            let status = Command::new(std::env::current_exe()?)
                .arg("gate")
                .arg("--repo")
                .arg(&source)
                .arg("--contract")
                .arg(contract)
                .args([
                    "--stage",
                    "release",
                    "--runner",
                    "hosted",
                    "--base-revision",
                    &route.base_revision,
                    "--report",
                ])
                .arg(source.join("target/rust-contract-quality-gate.json"))
                .status()
                .context("run the Contract-aware release quality gate")?;
            Ok(status.code().unwrap_or(1))
        }
        _ => anyhow::bail!("unknown release source preflight operation"),
    }
}

#[cfg(unix)]
fn dispatch_source_quality(workflow: &Path, source: &Path, revision: &str) -> anyhow::Result<i32> {
    use anyhow::{Context, bail, ensure};
    use cockpit_protocol::ReleaseMode;
    use std::os::unix::process::{CommandExt, ExitStatusExt};

    let runtime = workflow.join("target/release/ai-cockpit");
    ensure!(
        std::env::current_exe()?.canonicalize()? == runtime,
        "release quality requires the verified Rust executor"
    );
    let envelope = read_workflow_release_plan(workflow)?;
    ensure!(
        envelope.plan.request.source_revision == revision,
        "release quality plan selects a different source"
    );
    match envelope.plan.request.mode {
        #[cfg(target_os = "linux")]
        ReleaseMode::NormalRelease
        | ReleaseMode::SourceOnlyRelease
        | ReleaseMode::SourceOnlyPreview => {
            return dispatch_current_source(workflow, source, revision);
        }
        ReleaseMode::HistoricalTagRecovery => {}
        _ => bail!("unsupported release mode for source quality execution"),
    }

    let receipt = crate::local_repository_gates::resolve_repo_file(
        source,
        Path::new("target/release-quality-route.json"),
        "release route",
    )?;
    let route = validate_historical_source(source, &envelope, &receipt)?;
    let manifest = crate::local_repository_gates::resolve_repo_file(
        source,
        Path::new("tests/ci/repository_gate_manifest.json"),
        "release manifest",
    )?;
    let plan = crate::local_repository_gates::resolve_target_output(
        source,
        Path::new("target/release-input-preflight.json"),
    )?;
    let temporary =
        tempfile::NamedTempFile::new_in(plan.parent().context("release plan output directory")?)?;
    serde_json::to_writer(temporary.as_file(), &envelope)?;
    temporary.persist(&plan)?;

    let shadow = crate::local_repository_gates::resolve_repo_file(
        workflow,
        Path::new("target/release/cockpit-runtime-shadow-policy"),
        "release shadow-policy checker",
    )?;
    let digest_path = crate::local_repository_gates::resolve_repo_file(
        workflow,
        Path::new("target/release/cockpit-runtime-shadow-policy.sha256"),
        "release shadow-policy checksum",
    )?;
    let digest = fs::read_to_string(digest_path)?;
    ensure!(
        Digest::sha256_bytes(&fs::read(&shadow)?).as_str() == digest.trim_end_matches('\n'),
        "the release shadow-policy checker differs from its producer receipt"
    );

    let runner_temp = PathBuf::from(
        std::env::var_os("RUNNER_TEMP").context("release runner temporary directory is missing")?,
    );
    let build = tempfile::Builder::new()
        .prefix("historical-source-gates.")
        .tempdir_in(runner_temp.canonicalize()?)?;
    let status = Command::new("cargo")
        .current_dir(source)
        .args([
            "build",
            "--locked",
            "--release",
            "--package",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
            "--target-dir",
        ])
        .arg(build.path())
        .env("AI_COCKPIT_ISOLATION_BIN", &runtime)
        .status()
        .context("build the selected historical Rust executor")?;
    if !status.success() {
        return Ok(status
            .code()
            .or_else(|| status.signal().map(|signal| 128 + signal))
            .unwrap_or(1));
    }
    let compiled = crate::local_repository_gates::resolve_repo_file(
        build.path(),
        Path::new("release/ai-cockpit"),
        "compiled historical executor",
    )?;
    let source_runner = crate::local_repository_gates::resolve_target_output(
        source,
        Path::new("target/release/ai-cockpit"),
    )?;
    fs::create_dir_all(
        source_runner
            .parent()
            .context("source executor output directory")?,
    )?;
    let mut staged = tempfile::NamedTempFile::new_in(
        source_runner
            .parent()
            .context("source executor output directory")?,
    )?;
    std::io::copy(&mut fs::File::open(compiled)?, &mut staged)?;
    use std::os::unix::fs::PermissionsExt;
    staged
        .as_file()
        .set_permissions(fs::Permissions::from_mode(0o755))?;
    staged.persist(&source_runner)?;
    if let Err(error) = build.close() {
        eprintln!("temporary historical build cleanup did not complete: {error}");
    }

    let mut command = Command::new(&source_runner);
    command
        .current_dir(workflow)
        .env("AI_COCKPIT_ISOLATION_BIN", runtime)
        .args(["__repository-gate-execute", "--hosted-session", "--repo"])
        .arg(source)
        .arg("--manifest")
        .arg(manifest)
        .arg("--route-receipt")
        .arg(receipt)
        .arg("--report")
        .arg(source.join("target/repository-gates.json"))
        .arg("--runtime-shadow-policy-bin")
        .arg(shadow)
        .args([
            "--runtime-shadow-policy-sha256",
            digest.trim_end_matches('\n'),
        ]);
    if route.contract_path.is_some_and(|path| !path.is_empty()) {
        command
            .arg("--contract-gate-report")
            .arg(source.join("target/rust-contract-quality-gate.json"));
    }
    Err(command.exec()).context("start the selected historical Rust gate executor")
}

#[cfg(target_os = "linux")]
fn dispatch_current_source(workflow: &Path, source: &Path, revision: &str) -> anyhow::Result<i32> {
    use anyhow::{Context, ensure};
    use cockpit_protocol::ReleaseMode;
    use cockpit_verification::gate_plan::GatePlan;
    use std::os::unix::process::CommandExt;

    let runtime = workflow.join("target/release/ai-cockpit");
    ensure!(
        std::env::current_exe()?.canonicalize()? == runtime,
        "normal release requires the verified Rust executor"
    );
    let envelope = read_workflow_release_plan(workflow)?;
    ensure!(
        matches!(
            envelope.plan.request.mode,
            ReleaseMode::NormalRelease
                | ReleaseMode::SourceOnlyRelease
                | ReleaseMode::SourceOnlyPreview
        ) && envelope.plan.request.source_revision == revision
            && std::env::var("GITHUB_SHA").as_deref()
                == Ok(envelope.plan.request.head_revision.as_str())
            && std::env::var("AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST").as_deref()
                == Ok(envelope.plan_digest.as_str()),
        "normal release requires its verified ReleasePlan and source checkout"
    );
    let manifest = Path::new("tests/ci/repository_gate_manifest.json");
    let source_manifest =
        crate::local_repository_gates::resolve_repo_file(source, manifest, "release manifest")?;
    let current_manifest =
        crate::local_repository_gates::resolve_repo_file(workflow, manifest, "current manifest")?;
    ensure!(
        fs::read(&source_manifest)? == fs::read(current_manifest)?,
        "current release source requires the registered Rust gate manifest"
    );
    let receipt = crate::local_repository_gates::resolve_repo_file(
        source,
        Path::new("target/release-quality-route.json"),
        "release route",
    )?;
    let route: GatePlan =
        crate::local_repository_gates::read_json_regular(&receipt, "release route")?;
    route
        .validate_receipt_digest()
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    ensure!(
        route.stage == "release" && route.head_revision == revision,
        "release quality receipt is bound to another source or stage"
    );

    crate::repository_gate_inventory::validate_release_execution_receipt(source, &route, revision)?;

    let plan = crate::local_repository_gates::resolve_target_output(
        source,
        Path::new("target/release-input-preflight.json"),
    )?;
    let temporary =
        tempfile::NamedTempFile::new_in(plan.parent().context("release plan output directory")?)?;
    serde_json::to_writer(temporary.as_file(), &envelope)?;
    temporary.persist(&plan)?;

    let shadow = workflow.join("target/release/cockpit-runtime-shadow-policy");
    let digest_path = crate::local_repository_gates::resolve_repo_file(
        workflow,
        Path::new("target/release/cockpit-runtime-shadow-policy.sha256"),
        "release shadow-policy checksum",
    )?;
    let digest = fs::read_to_string(digest_path)?;
    let mut command = Command::new(&runtime);
    command
        .current_dir(workflow)
        .env("AI_COCKPIT_ISOLATION_BIN", &runtime)
        .args(["__repository-gate-execute", "--hosted-session", "--repo"])
        .arg(source)
        .arg("--manifest")
        .arg(source_manifest)
        .arg("--route-receipt")
        .arg(receipt)
        .arg("--report")
        .arg(source.join("target/repository-gates.json"))
        .arg("--runtime-shadow-policy-bin")
        .arg(shadow)
        .args([
            "--runtime-shadow-policy-sha256",
            digest.trim_end_matches('\n'),
        ])
        .arg("--release-plan")
        .arg(plan);
    if route.contract_path.is_some() {
        command
            .arg("--contract-gate-report")
            .arg(source.join("target/rust-contract-quality-gate.json"));
    }
    Err(command.exec()).context("start the normal release Rust gate executor")
}

fn read_workflow_release_plan(repo: &Path) -> anyhow::Result<ReleasePlanEnvelope> {
    use anyhow::Context;

    let plan_path = crate::local_repository_gates::resolve_repo_file(
        repo,
        Path::new("target/release-input-preflight.json"),
        "release plan",
    )?;
    let envelope: ReleasePlanEnvelope =
        crate::local_repository_gates::read_json_regular(&plan_path, "release plan")?;
    envelope.verify().context("verify workflow ReleasePlan")?;
    Ok(envelope)
}

pub(crate) fn export_workflow_release_plan() -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    use cockpit_protocol::{ReleaseMode, ReleaseStage::*};
    use std::io::Write;

    let repo = std::env::current_dir()?;
    let envelope = read_workflow_release_plan(&repo)?;
    let plan = envelope.plan;
    let request = plan.request;
    let stage_intel = std::env::var("STAGE_INTEL_CANDIDATE").as_deref() == Ok("true");
    let stage_apple_silicon =
        std::env::var("STAGE_APPLE_SILICON_CANDIDATE").as_deref() == Ok("true");
    let publish_intel = std::env::var("PUBLISH_INTEL_CANDIDATE").as_deref() == Ok("true");
    let mut expected = vec![Resolve, Preflight, Build, CandidateAcceptance];
    if publish_intel {
        expected.extend([Publish, PublicAcceptance, Close]);
    }
    let selections = [stage_intel, stage_apple_silicon, publish_intel]
        .into_iter()
        .filter(|selected| *selected)
        .count();
    ensure!(
        selections <= 1,
        "select exactly one scoped macOS candidate route"
    );
    let scoped_target = if stage_apple_silicon {
        Some(ReleasePublishTarget::Aarch64AppleDarwin)
    } else {
        (stage_intel || publish_intel).then_some(ReleasePublishTarget::X86_64AppleDarwin)
    };
    if let Some(target) = scoped_target {
        ensure!(
            request.publish_target == Some(target)
                && request.publish_selected_platform == publish_intel
                && plan.allowed_stages == expected,
            "the ReleasePlan does not match the selected macOS stages"
        );
    } else {
        ensure!(
            request.publish_target.is_none(),
            "unexpected scoped ReleasePlan target"
        );
    }
    ensure!(
        std::env::var("GITHUB_SHA").as_deref() == Ok(request.head_revision.as_str()),
        "ReleasePlan is bound to another workflow revision"
    );
    let mode_json = serde_json::to_value(request.mode)?;
    let mode = mode_json
        .as_str()
        .context("ReleasePlan mode is not textual")?;
    let boolean = |value| if value { "true" } else { "false" };
    let fields = [
        ("mode", mode),
        ("plan_mode", mode),
        ("plan_digest", envelope.plan_digest.as_str()),
        (
            "publish_target",
            request
                .publish_target
                .map(ReleasePublishTarget::as_str)
                .unwrap_or_default(),
        ),
        (
            "allows_publish",
            boolean(plan.allowed_stages.contains(&Publish)),
        ),
        (
            "allows_close",
            boolean(plan.allowed_stages.contains(&Close)),
        ),
        (
            "contract_path",
            request.contract_path.as_deref().unwrap_or_default(),
        ),
        ("base_revision", &request.base_revision),
        ("head_revision", &request.head_revision),
        ("release_source_revision", &request.source_revision),
        (
            "reuse_run_id",
            request.reuse_run_id.as_deref().unwrap_or_default(),
        ),
        (
            "reuse_acceptance_run_id",
            request
                .reuse_acceptance_run_id
                .as_deref()
                .unwrap_or_default(),
        ),
        (
            "close_only",
            boolean(request.mode == ReleaseMode::CloseOnly),
        ),
        (
            "work_item_id",
            request.work_item_id.as_deref().unwrap_or_default(),
        ),
        (
            "contract_digest",
            request
                .contract_digest
                .as_ref()
                .map(Digest::as_str)
                .unwrap_or_default(),
        ),
        (
            "source_work_item_id",
            request.source_work_item_id.as_deref().unwrap_or_default(),
        ),
        (
            "source_contract_path",
            request.source_contract_path.as_deref().unwrap_or_default(),
        ),
        (
            "source_contract_digest",
            request
                .source_contract_digest
                .as_ref()
                .map(Digest::as_str)
                .unwrap_or_default(),
        ),
        ("source_base_revision", &request.base_revision),
    ];
    let mut records = String::new();
    for (key, value) in fields {
        ensure!(
            !value.contains(['\r', '\n']),
            "invalid CI ReleasePlan field {key}"
        );
        records.push_str(&format!("{key}={value}\n"));
    }
    let output = std::env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    fs::OpenOptions::new()
        .append(true)
        .open(output)?
        .write_all(records.as_bytes())?;
    Ok(())
}

pub(crate) fn write_lifecycle_handoff() -> anyhow::Result<()> {
    use anyhow::ensure;

    let repo = std::env::current_dir()?;
    let envelope = read_workflow_release_plan(&repo)?;
    let request = envelope.plan.request;
    ensure!(
        std::env::var("GITHUB_SHA").as_deref() == Ok(request.head_revision.as_str()),
        "lifecycle ReleasePlan differs from the workflow revision"
    );
    let run_id = std::env::var("GITHUB_RUN_ID")?.parse::<u64>()?;
    let attempt = std::env::var("GITHUB_RUN_ATTEMPT")?.parse::<u64>()?;
    ensure!(
        run_id > 0 && attempt > 0,
        "invalid release workflow run identity"
    );

    let artifact = "target/release/ai-cockpit";
    let executable = crate::local_repository_gates::resolve_repo_file(
        &repo,
        Path::new(artifact),
        "candidate Runtime",
    )?;
    ensure!(
        std::env::current_exe()?.canonicalize()? == executable.canonicalize()?,
        "the lifecycle handoff requires the candidate Runtime"
    );
    let version = env!("CARGO_PKG_VERSION");
    ensure!(
        canonical_tag(&format!("v{version}")),
        "candidate Runtime version is not semantic"
    );
    let digest = cockpit_release::manifest::sha256_file(&executable)?;
    let record = json!({
        "schemaVersion": 1,
        "kind": "release_lifecycle_handoff",
        "state": "ready",
        "planDigest": envelope.plan_digest,
        "workflow": {
            "revision": request.head_revision,
            "runId": run_id,
            "attempt": attempt,
        },
        "runtimeIdentity": {
            "version": version,
            "digest": format!("sha256:{digest}"),
            "artifact": artifact,
        },
        "governance": {
            "workItemId": request.work_item_id,
            "contractPath": request.contract_path,
            "contractDigest": request.contract_digest,
            "baseRevision": request.base_revision,
        },
        "sourceVerification": {
            "workItemId": request.source_work_item_id,
            "contractPath": request.source_contract_path,
            "contractDigest": request.source_contract_digest,
            "baseRevision": request.base_revision,
            "releaseSourceRevision": request.source_revision,
        },
    });
    let output = tempfile::NamedTempFile::new_in(repo.join("target"))?;
    serde_json::to_writer_pretty(output.as_file(), &record)?;
    use std::io::Write;
    writeln!(output.as_file())?;
    output.persist(repo.join("target/release-lifecycle-handoff.json"))?;
    Ok(())
}

#[derive(Parser)]
#[command(name = "ai-cockpit __select-historical-gate-runner")]
struct HistoricalGateOptions {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    plan: PathBuf,
    #[arg(long)]
    route_receipt: PathBuf,
}

pub(crate) fn select_historical_gate_runner(
    arguments: impl Iterator<Item = OsString>,
) -> anyhow::Result<()> {
    use anyhow::Context;
    let options = HistoricalGateOptions::try_parse_from(
        std::iter::once(OsString::from("__select-historical-gate-runner")).chain(arguments),
    )?;
    let root = options
        .repo
        .canonicalize()
        .context("resolve historical source checkout")?;
    let plan_path =
        crate::local_repository_gates::resolve_repo_file(&root, &options.plan, "release plan")?;
    let route_path = crate::local_repository_gates::resolve_repo_file(
        &root,
        &options.route_receipt,
        "release route",
    )?;
    let envelope: ReleasePlanEnvelope =
        crate::local_repository_gates::read_json_regular(&plan_path, "release plan")?;
    validate_historical_source(&root, &envelope, &route_path)?;
    println!("native");
    Ok(())
}

fn validate_historical_source(
    root: &Path,
    envelope: &ReleasePlanEnvelope,
    route_path: &Path,
) -> anyhow::Result<cockpit_verification::gate_plan::GatePlan> {
    use anyhow::{Context, ensure};
    use cockpit_protocol::ReleaseMode;
    use cockpit_verification::gate_plan::{
        GatePlan, load_manifest, validate_full_release_inventory,
    };

    envelope.verify().context("verify historical ReleasePlan")?;
    let request = &envelope.plan.request;
    ensure!(
        request.mode == ReleaseMode::HistoricalTagRecovery
            && std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
            && std::env::var("GITHUB_SHA").as_deref() == Ok(request.head_revision.as_str())
            && std::env::var("AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST").as_deref()
                == Ok(envelope.plan_digest.as_str()),
        "historical source requires the workflow's validated historical ReleasePlan"
    );
    let tag = request
        .tag
        .as_deref()
        .filter(|tag| canonical_tag(tag) && tag.strip_prefix('v') == request.version.as_deref())
        .context("historical ReleasePlan has no valid release tag")?;
    ensure!(
        revision(&request.source_revision),
        "historical source is not a full revision"
    );
    let source_revision = request.source_revision.as_str();
    let git_source = |args: &[&str]| {
        let mut guarded = vec![
            "--no-replace-objects",
            "--no-optional-locks",
            "--literal-pathspecs",
            "-c",
            "core.fsmonitor=false",
        ];
        guarded.extend_from_slice(args);
        git(root, &guarded)
    };
    let checkout_matches = |revision: &str| {
        git_source(&["rev-parse", "--verify", revision]).is_some_and(|output| {
            output.stdout.strip_suffix(b"\n") == Some(source_revision.as_bytes())
        })
    };
    ensure!(
        checkout_matches("HEAD") && checkout_matches(&format!("refs/tags/{tag}^{{commit}}")),
        "selected historical tag and checkout must resolve to the planned source revision"
    );
    ensure!(
        git_source(&["status", "--porcelain=v1", "--untracked-files=no"])
            .is_some_and(|output| output.stdout.is_empty()),
        "historical source must have a clean tracked checkout"
    );
    let route: GatePlan =
        crate::local_repository_gates::read_json_regular(route_path, "release route")?;
    route
        .validate_receipt_digest()
        .map_err(|error| anyhow::anyhow!("invalid historical route receipt: {error:?}"))?;
    let contract_path = request
        .source_contract_path
        .as_ref()
        .or(request.contract_path.as_ref());
    let contract_digest = request
        .source_contract_digest
        .as_ref()
        .or(request.contract_digest.as_ref());
    ensure!(
        route.stage == "release"
            && route.head_revision == source_revision
            && route.base_revision == request.base_revision
            && route.contract_path.as_ref() == contract_path
            && route.contract_digest.as_deref() == contract_digest.map(Digest::as_str),
        "historical gate route is not bound to the validated source plan"
    );

    let source_blob = |relative: &str| -> anyhow::Result<Option<Vec<u8>>> {
        let listing = git_source(&["ls-tree", source_revision, "--", relative])
            .with_context(|| format!("inspect historical source path {relative}"))?;
        if listing.stdout.is_empty() {
            return Ok(None);
        }
        ensure!(
            [b"100644 blob ".as_slice(), b"100755 blob ".as_slice()]
                .into_iter()
                .any(|prefix| listing.stdout.starts_with(prefix)),
            "historical source path {relative} is not a regular blob"
        );
        let committed = git_source(&["cat-file", "blob", &format!("{source_revision}:{relative}")])
            .with_context(|| format!("read historical source blob {relative}"))?;
        let (_, checked_out) = read_regular(root, Path::new(relative))
            .with_context(|| format!("read historical checkout path {relative}"))?;
        ensure!(
            checked_out == committed.stdout,
            "historical checkout path {relative} differs from the selected source"
        );
        Ok(Some(checked_out))
    };
    let contract_path = contract_path.context("historical source requires a Contract")?;
    ensure!(
        Path::new(contract_path)
            .components()
            .all(|part| matches!(part, std::path::Component::Normal(_))),
        "historical source Contract must be repository-relative"
    );
    let contract =
        source_blob(contract_path)?.context("historical source has no selected Contract")?;
    ensure!(
        contract_digest == Some(&Digest::sha256_bytes(&contract)),
        "historical source Contract digest does not match the selected source"
    );
    let manifest = source_blob("tests/ci/repository_gate_manifest.json")?
        .context("historical source has no registered gate manifest")?;
    ensure!(
        route.manifest_digest == Digest::sha256_bytes(&manifest).as_str(),
        "historical route manifest digest does not match the selected source"
    );
    let manifest = load_manifest(&manifest)
        .map_err(|error| anyhow::anyhow!("selected source gate manifest is invalid: {error:?}"))?;
    validate_full_release_inventory(&manifest, &route).map_err(|error| {
        anyhow::anyhow!(
            "historical release route must include the complete gate inventory: {error:?}"
        )
    })?;
    ensure!(
        source_blob("tests/ci/run_repository_gates.py")?.is_none(),
        "selected source requires a retired Python gate runner; use a Rust-only source with its own validated release plan"
    );
    source_blob("Cargo.toml")?.context("historical source has no Cargo manifest")?;
    source_blob("Cargo.lock")?.context("historical source has no Cargo lockfile")?;
    Ok(route)
}

fn git(root: &Path, arguments: &[&str]) -> Option<Output> {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(root)
        .output()
        .ok()?;
    output.status.success().then_some(output)
}

fn revision(value: &str) -> bool {
    value.len() == 40
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub(crate) fn canonical_tag(tag: &str) -> bool {
    cockpit_release::published_predecessor::is_stable_tag(tag)
}

fn bool_flag(value: &str) -> Resolution<bool> {
    value.parse().map_err(|_| {
        reject(
            "invalid_boolean",
            "release mode flags must be true or false",
        )
    })
}

fn read_regular(root: &Path, path: &Path) -> Option<(String, Vec<u8>)> {
    let path = root.join(path);
    let relative = path.strip_prefix(root).ok()?;
    if relative
        .components()
        .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return None;
    }
    let mut current = root.to_owned();
    for component in relative.components() {
        current.push(component);
        if fs::symlink_metadata(&current)
            .ok()?
            .file_type()
            .is_symlink()
        {
            return None;
        }
    }
    if !fs::symlink_metadata(&path).ok()?.is_file() {
        return None;
    }
    Some((
        relative.to_str()?.replace(std::path::MAIN_SEPARATOR, "/"),
        fs::read(path).ok()?,
    ))
}

fn text<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field)?.as_str().filter(|field| !field.is_empty())
}

struct Contract {
    path: String,
    work_item_id: String,
    digest: Digest,
    metadata: Value,
    bytes: Vec<u8>,
}

fn load_contract(
    root: &Path,
    path: &Path,
    requested_id: Option<&str>,
    repository_id: &str,
    source: bool,
) -> Resolution<Contract> {
    let (path, bytes) = read_regular(root, path).ok_or_else(|| {
        if source {
            reject(
                "source_contract_not_regular",
                "source Contract must be a regular file",
            )
        } else {
            reject(
                "contract_not_regular",
                "selected Contract must be a regular file",
            )
        }
    })?;
    let invalid = |field| {
        reject(
            if source {
                "source_contract_invalid"
            } else {
                "contract_invalid"
            },
            format!("selected Contract has no {field}"),
        )
    };
    let metadata: Value = serde_json::from_slice(&bytes).map_err(|_| invalid("workItemId"))?;
    let work_item_id = text(&metadata, "workItemId")
        .ok_or_else(|| invalid("workItemId"))?
        .to_owned();
    if requested_id.is_some_and(|requested_id| requested_id != work_item_id) {
        return Err(reject(
            if source {
                "source_work_item_id_mismatch"
            } else {
                "work_item_id_mismatch"
            },
            "Contract identity does not match the requested Work Item",
        ));
    }
    if text(&metadata, "repositoryId").ok_or_else(|| invalid("repositoryId"))? != repository_id {
        return Err(reject(
            if source {
                "source_contract_repository_mismatch"
            } else {
                "contract_repository_mismatch"
            },
            "Contract belongs to another repository",
        ));
    }
    Ok(Contract {
        path,
        work_item_id,
        digest: Digest::sha256_bytes(&bytes),
        metadata,
        bytes,
    })
}

fn configured_contract(path: Option<&Path>, id: Option<&str>) -> Option<PathBuf> {
    path.map(Path::to_owned)
        .or_else(|| id.map(|id| PathBuf::from(format!(".ai/work-items/active/{id}.contract.json"))))
}

fn source_revision(root: &Path, options: &Options) -> Resolution<String> {
    if let Some(commit) = &options.release_source_revision {
        return revision(commit).then(|| commit.clone()).ok_or_else(|| {
            reject(
                "invalid_source_revision",
                "release source revision must be a full commit SHA",
            )
        });
    }
    let tag = format!("refs/tags/{}^{{}}", options.to_tag);
    let output = git(root, &["ls-remote", "origin", &tag]);
    let commit = output.as_ref().and_then(|output| {
        let stdout = std::str::from_utf8(&output.stdout).ok()?;
        let mut lines = stdout.lines();
        let (commit, reference) = lines.next()?.split_once('\t')?;
        (lines.next().is_none() && reference == tag && revision(commit)).then_some(commit)
    });
    commit.map(str::to_owned).ok_or_else(|| {
        reject(
            "release_tag_missing",
            "immutable release tag does not resolve to a commit",
        )
    })
}

fn first_release_inventory_is_empty(bytes: &[u8]) -> bool {
    use cockpit_release::published_predecessor::PublishedRelease;

    serde_json::from_slice::<Vec<Vec<PublishedRelease>>>(bytes).is_ok_and(|pages| {
        !pages.is_empty()
            && pages.iter().flatten().all(|release| {
                !release.tag_name.is_empty() && (release.draft || release.prerelease)
            })
    })
}

fn verify_fresh_repository_release_inventory(root: &Path) -> Resolution<()> {
    let unavailable = || {
        reject(
            "first_release_inventory_unverified",
            "from_tag may be omitted only when GitHub verifies that this repository has no stable published Releases",
        )
    };
    let repository = std::env::var("GITHUB_REPOSITORY").map_err(|_| unavailable())?;
    if !repository.split_once('/').is_some_and(|(owner, name)| {
        [owner, name].into_iter().all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part.bytes().all(|value| {
                    value.is_ascii_alphanumeric() || matches!(value, b'-' | b'_' | b'.')
                })
        })
    }) || !std::env::var("GH_TOKEN").is_ok_and(|token| !token.is_empty())
    {
        return Err(unavailable());
    }
    let remote = git(root, &["remote", "get-url", "origin"]).ok_or_else(&unavailable)?;
    let url = std::str::from_utf8(&remote.stdout)
        .map_err(|_| unavailable())?
        .trim();
    let expected = format!("https://github.com/{repository}");
    if url != expected && url != format!("{expected}.git") {
        return Err(unavailable());
    }
    let output = Command::new("gh")
        .current_dir(root)
        .args([
            "api",
            "--hostname",
            "github.com",
            "--paginate",
            "--slurp",
            &format!("repos/{repository}/releases"),
        ])
        .output()
        .map_err(|_| unavailable())?;
    if !output.status.success() || !first_release_inventory_is_empty(&output.stdout) {
        return Err(unavailable());
    }
    Ok(())
}

fn resolve(root: &Path, options: &Options) -> Resolution<ReleasePlanEnvelope> {
    if let (Some(pull_request), Some(ci_run)) =
        (options.source_only_pull_request, options.source_only_ci_run)
    {
        return source_provider::resolve_authenticated_dispatch(
            root,
            options,
            pull_request,
            ci_run,
        )
        .map_err(|error| reject("source_only_release_preflight_failed", format!("{error:#}")));
    }

    if !revision(&options.head) {
        return Err(reject(
            "invalid_head_revision",
            "head must be a full commit SHA",
        ));
    }
    let commit_present = |revision: &str| {
        git(root, &["cat-file", "-e", &format!("{revision}^{{commit}}")]).is_some()
    };
    if !commit_present(&options.head) {
        return Err(reject(
            "invalid_head_revision",
            "head is not present in the checkout",
        ));
    }
    for (tag, code, label) in [
        (&options.from_tag, "invalid_from_tag", "from_tag"),
        (&options.to_tag, "invalid_to_tag", "to_tag"),
    ] {
        if !(canonical_tag(tag) || label == "from_tag" && tag.is_empty()) {
            return Err(reject(
                code,
                format!("{label} must be a canonical semantic tag"),
            ));
        }
    }
    if options.from_tag == options.to_tag {
        return Err(reject(
            "invalid_release_pair",
            "from_tag and to_tag must be distinct",
        ));
    }
    let publish_existing_tag = bool_flag(&options.publish_existing_tag)?;
    if publish_existing_tag {
        return Err(reject(
            "historical_release_recovery_retired",
            "historical release recovery is retired",
        ));
    }
    let publish_candidate = bool_flag(&options.publish_candidate)?;
    let publish_selected_platform = bool_flag(&options.publish_selected_platform)?;
    let post_release_acceptance = bool_flag(&options.post_release_acceptance)?;
    let close_only = bool_flag(&options.close_only)?;
    if options.from_tag.is_empty()
        && (!publish_candidate
            || options.publish_target.is_some()
            || post_release_acceptance
            || close_only)
    {
        return Err(reject(
            "invalid_from_tag",
            "from_tag is required except for a first full release",
        ));
    }
    if publish_existing_tag && (post_release_acceptance || publish_candidate) {
        return Err(reject(
            "conflicting_release_modes",
            "publish_existing_tag cannot combine with post-release acceptance or candidate publication",
        ));
    }
    if close_only && !post_release_acceptance {
        return Err(reject(
            "invalid_close_only_mode",
            "close_only requires post_release_acceptance=true",
        ));
    }

    let identity = read_regular(root, Path::new(".ai/agent-interface.json"))
        .and_then(|(_, bytes)| serde_json::from_slice::<Value>(&bytes).ok())
        .ok_or_else(|| {
            reject(
                "repository_identity_missing",
                "repository interface has no repositoryId",
            )
        })?;
    let repository_id = text(&identity, "repositoryId").ok_or_else(|| {
        reject(
            "repository_identity_missing",
            "repository interface has no repositoryId",
        )
    })?;
    let contract = configured_contract(
        options.contract_path.as_deref(),
        options.work_item_id.as_deref(),
    )
    .map(|path| {
        load_contract(
            root,
            &path,
            options.work_item_id.as_deref(),
            repository_id,
            false,
        )
    })
    .transpose()?;
    let base_revision = if let Some(contract) = &contract {
        let base = text(&contract.metadata, "baseRevision")
            .ok_or_else(|| reject("contract_invalid", "Contract has no baseRevision"))?;
        if !revision(base) {
            return Err(reject(
                "contract_base_invalid",
                "Contract baseRevision is not a full commit SHA",
            ));
        }
        if !commit_present(base) {
            return Err(reject(
                "contract_base_missing",
                "Contract baseRevision is not present",
            ));
        }
        base
    } else {
        &options.head
    };
    if (publish_existing_tag || publish_candidate || post_release_acceptance || close_only)
        && contract.is_none()
    {
        return Err(reject(
            "work_item_id_required",
            "this release mode requires an explicit Work Item identity",
        ));
    }
    if !(publish_existing_tag || publish_candidate || post_release_acceptance)
        && options.handoff_run_id.is_none()
    {
        return Err(reject(
            "handoff_run_id_required",
            "independent public acceptance requires handoff_run_id",
        ));
    }
    if publish_existing_tag && options.recovery_evidence.is_empty() {
        return Err(reject(
            "recovery_evidence_required",
            "historical tag recovery requires archived recovery evidence",
        ));
    }
    if publish_candidate && !options.recovery_evidence.is_empty() {
        return Err(reject(
            "recovery_evidence_forbidden",
            "normal release cannot carry historical recovery evidence",
        ));
    }
    let archived_destination_binding = options.archived_destination_binding.as_ref();
    let source_revision = match archived_destination_binding {
        Some(binding) => {
            let archived = contract
                .as_ref()
                .filter(|contract| {
                    contract.path
                        == format!(
                            ".ai/work-items/archive/{}.contract.json",
                            contract.work_item_id
                        )
                })
                .ok_or_else(|| {
                    reject(
                        "archived_destination_requires_archive",
                        "archived binding requires an exact archived release Contract",
                    )
                })?;
            source_provider::bound_archive_source(
                root,
                binding,
                &options.to_tag,
                &options.head,
                &archived.work_item_id,
            )
            .map_err(|error| reject("archived_destination_changed", format!("{error:#}")))?
        }
        None => source_revision(root, options)?,
    };
    let (source_id, source_path, source_digest) = resolve_source(
        root,
        options,
        &source_revision,
        repository_id,
        contract.as_ref(),
        publish_candidate,
    )?;
    if options.from_tag.is_empty() {
        verify_fresh_repository_release_inventory(root)?;
    }
    let recovery_evidence = options
        .recovery_evidence
        .iter()
        .map(|path| {
            let (path, bytes) = read_regular(root, path).ok_or_else(|| {
                reject(
                    "recovery_evidence_not_regular",
                    "recovery evidence must be a regular file",
                )
            })?;
            Ok(ReleaseEvidenceBinding {
                class: "archived_recovery".into(),
                path,
                digest: Digest::sha256_bytes(&bytes),
            })
        })
        .collect::<Resolution<Vec<_>>>()?;
    let request = ReleaseRequestInput {
        source_release_evidence: None,
        schema_version: 1,
        repository_id: repository_id.to_owned(),
        event: options.event.clone(),
        head_revision: options.head.clone(),
        base_revision: base_revision.to_owned(),
        source_revision,
        from_tag: (!options.from_tag.is_empty()).then(|| options.from_tag.clone()),
        to_tag: Some(options.to_tag.clone()),
        version: Some(options.to_tag[1..].to_owned()),
        publish_existing_tag,
        publish_candidate,
        publish_target: options.publish_target,
        publish_selected_platform,
        post_release_acceptance,
        close_only,
        work_item_id: contract
            .as_ref()
            .map(|contract| contract.work_item_id.clone()),
        source_work_item_id: source_id,
        contract_path: contract.as_ref().map(|contract| contract.path.clone()),
        contract_digest: contract.map(|contract| contract.digest),
        source_contract_path: source_path,
        source_contract_digest: source_digest,
        handoff_run_id: options.handoff_run_id.clone(),
        reuse_run_id: options.reuse_run_id.clone(),
        reuse_acceptance_run_id: options.reuse_acceptance_run_id.clone(),
        recovery_evidence,
        requested_mode: None,
    };
    let plan = ReleasePlan::resolve_input(request)
        .map_err(|error| reject("release_plan_resolution_failed", error.to_string()))?;
    ReleasePlanEnvelope::new(plan)
        .map_err(|error| reject("release_plan_invalid", error.to_string()))
}

fn resolve_source(
    root: &Path,
    options: &Options,
    source_revision: &str,
    repository_id: &str,
    contract: Option<&Contract>,
    publish_candidate: bool,
) -> Resolution<(Option<String>, Option<String>, Option<Digest>)> {
    let path = configured_contract(
        options.source_contract_path.as_deref(),
        options.source_work_item_id.as_deref(),
    );
    if let Some(archive) = contract.filter(|contract| {
        publish_candidate
            && contract.path
                == format!(
                    ".ai/work-items/archive/{}.contract.json",
                    contract.work_item_id
                )
    }) {
        let expected = format!(
            ".ai/work-items/active/{}.contract.json",
            archive.work_item_id
        );
        if options.source_work_item_id.as_deref() != Some(archive.work_item_id.as_str())
            || path
                .as_deref()
                .is_none_or(|path| root.join(path) != root.join(&expected))
        {
            return Err(reject(
                "source_work_item_id_mismatch",
                "source and archived governance must identify the same Work Item",
            ));
        }
        let head = git(root, &["rev-parse", "HEAD"]).filter(|output| {
            std::str::from_utf8(&output.stdout).is_ok_and(|head| head.trim_end() == options.head)
        });
        if head.is_none() {
            return Err(reject(
                "workflow_head_mismatch",
                "checkout must match workflow revision",
            ));
        }
        let transition_invalid = |detail: &str| reject("release_transition_invalid", detail);
        let parent = git(
            root,
            &["rev-parse", "--verify", &format!("{source_revision}^1")],
        )
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .ok_or_else(|| transition_invalid("cannot resolve the verified finish parent"))?;
        cockpit_repository::validate_release_archive_transition(
            root,
            &archive.work_item_id,
            source_revision,
            &options.head,
            None,
        )
        .map_err(|error| transition_invalid(&error.to_string()))?;
        cockpit_repository::validate_release_archive_git_binding(
            root,
            &archive.work_item_id,
            source_revision,
            &options.head,
            parent.trim_end(),
        )
        .map_err(|error| transition_invalid(&error.to_string()))?;
        let committed = |revision: &str, path: &str| {
            git(root, &["show", &format!("{revision}:{path}")]).map(|output| output.stdout)
        };
        let archive_manifest = format!(
            ".ai/work-items/archive/{}.archive.json",
            archive.work_item_id
        );
        let manifest_matches =
            read_regular(root, Path::new(&archive_manifest)).is_some_and(|(_, bytes)| {
                committed(&options.head, &archive_manifest).is_some_and(|record| record == bytes)
            });
        if !committed(&options.head, &archive.path).is_some_and(|record| record == archive.bytes)
            || !manifest_matches
        {
            return Err(reject(
                "archive_head_mismatch",
                "archive Contract and manifest must match workflow revision",
            ));
        }
        let source = committed(source_revision, &expected)
            .ok_or_else(|| transition_invalid("committed source Contract is missing"))?;
        return Ok((
            Some(archive.work_item_id.clone()),
            Some(expected),
            Some(Digest::sha256_bytes(&source)),
        ));
    }
    if let Some(path) = path {
        let contract = load_contract(
            root,
            &path,
            options.source_work_item_id.as_deref(),
            repository_id,
            true,
        )?;
        return Ok((
            Some(contract.work_item_id),
            Some(contract.path),
            Some(contract.digest),
        ));
    }
    Ok((None, None, None))
}

#[cfg(test)]
mod first_release_inventory_tests {
    use super::first_release_inventory_is_empty;

    #[test]
    fn missing_or_incomplete_inventory_is_not_a_first_release() {
        assert!(!first_release_inventory_is_empty(b""));
        assert!(!first_release_inventory_is_empty(b"[]"));
        assert!(!first_release_inventory_is_empty(
            br#"[[{"tag_name":"v1.2.3"}]]"#
        ));
        assert!(!first_release_inventory_is_empty(
            br#"[[],[{"draft":false,"prerelease":false,"tag_name":"v1.2.3"}]]"#
        ));
    }

    #[test]
    fn verified_empty_draft_or_prerelease_inventory_has_no_published_stable_release() {
        assert!(first_release_inventory_is_empty(b"[[]]"));
        assert!(first_release_inventory_is_empty(
            br#"[[{"draft":true,"prerelease":false,"tag_name":"v1.2.3"}],[]]"#
        ));
        assert!(first_release_inventory_is_empty(
            br#"[[{"draft":false,"prerelease":true,"tag_name":"v1.2.3-rc.1"}]]"#
        ));
    }
}
