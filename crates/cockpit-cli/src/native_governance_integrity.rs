use anyhow::{Context, Result, bail, ensure};
use clap::{Parser, ValueEnum};
use cockpit_protocol::{ReleaseMode, ReleasePlanEnvelope, ReleaseRequest};
use cockpit_repository::{
    PromotionRead, hosted_ordinary_archived_governance_inventory,
    is_source_only_governance_repository, ordinary_archived_governance_inventory,
    ordinary_local_active_governance_inventory, pending_parity::source_only_registry_findings,
    source_only_governance_ledger_findings,
};
use cockpit_verification::gate_plan::{
    GatePlan, SOURCE_GOVERNANCE_GATE_COMMAND, SOURCE_GOVERNANCE_GATE_ID,
    SOURCE_GOVERNANCE_REPORT as REPORT, SOURCE_GOVERNANCE_RUNTIME_COMMAND as COMMAND,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) mod adapter_integrity;
mod source_only;
use source_only::ObservedSourceOnlyRoot;

#[derive(Parser)]
#[command(name = "ai-cockpit __governance-integrity-source-only")]
struct Options {
    #[arg(long)]
    repo: PathBuf,
    #[arg(long)]
    report: PathBuf,
    #[arg(long, value_enum, default_value = "source-only")]
    scope: Scope,
    #[arg(long)]
    route_receipt: Option<PathBuf>,
    #[arg(long, requires = "route_receipt")]
    contract_gate_report: Option<PathBuf>,
    #[arg(long, requires = "route_receipt")]
    release_plan: Option<PathBuf>,
}

#[derive(Clone, Copy, ValueEnum)]
pub(crate) enum Scope {
    SourceOnly,
    IncompleteAttachment,
    ActiveAttached,
    ActiveProblemCatalog,
    #[value(alias = "closed-attached")]
    ArchivedAttached,
    HostedOrdinary,
    HostedDevelopment,
}

#[derive(Deserialize)]
struct GovernanceRecords {
    findings: Vec<Value>,
    inventory: Vec<Value>,
    problems: Vec<Value>,
}

#[cfg(target_os = "linux")]
pub(crate) fn observed_source_only_locked_governance(
    root: &Path,
    metadata: &[u8],
    lock: &[u8],
) -> Result<(String, usize, cockpit_core::Digest)> {
    let (workspace, records) = source_only::ObservedSourceOnlyRoot::observe(root)?
        .read_registry()
        .complete_with_locked_metadata(metadata, lock)?;
    ensure!(
        !records
            .findings
            .iter()
            .any(crate::repository_gate_report::governance_finding_blocks),
        "registered source-governance observation has blocking findings"
    );
    let digest = cockpit_core::Digest::sha256_bytes(&serde_json::to_vec(&records.findings)?);
    Ok((workspace.version, workspace.package_count, digest))
}

pub(crate) fn is_registered_gate(id: &str, command: &[String]) -> bool {
    id == SOURCE_GOVERNANCE_GATE_ID && command == SOURCE_GOVERNANCE_GATE_COMMAND
}

pub(crate) fn registered_arguments(scope: Scope) -> [&'static str; 7] {
    let scope = match scope {
        Scope::SourceOnly => "source-only",
        Scope::IncompleteAttachment => "incomplete-attachment",
        Scope::ActiveAttached => "active-attached",
        Scope::ActiveProblemCatalog => "active-problem-catalog",
        Scope::ArchivedAttached => "archived-attached",
        Scope::HostedOrdinary => "hosted-ordinary",
        Scope::HostedDevelopment => "hosted-development",
    };
    [COMMAND, "--repo", ".", "--report", REPORT, "--scope", scope]
}

pub(crate) fn local_scope(repository: &Path) -> Result<Scope> {
    use cockpit_repository::DirectAttachedGovernanceScope;

    if let Some(scope) = unattached_scope(repository) {
        return Ok(scope);
    }
    match cockpit_repository::direct_attached_governance_scope(repository)
        .map_err(anyhow::Error::msg)?
    {
        DirectAttachedGovernanceScope::Active => Ok(Scope::ActiveAttached),
        DirectAttachedGovernanceScope::ActiveWithProblems => Ok(Scope::ActiveProblemCatalog),
        DirectAttachedGovernanceScope::Archives => Ok(Scope::ArchivedAttached),
    }
}

pub(crate) fn unattached_scope(repository: &Path) -> Option<Scope> {
    if !repository.is_dir() {
        return None;
    }
    if is_source_only_governance_repository(repository) {
        return Some(Scope::SourceOnly);
    }
    use std::io::ErrorKind;
    let governance = repository.join(".ai");
    if !fs::symlink_metadata(&governance).is_ok_and(|metadata| metadata.is_dir()) {
        return None;
    }
    match fs::symlink_metadata(governance.join("project.json")) {
        Err(error) if error.kind() == ErrorKind::PermissionDenied => {
            return Some(Scope::IncompleteAttachment);
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        _ => return None,
    }
    let work_items = governance.join("work-items");
    match fs::symlink_metadata(&work_items) {
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Ok(metadata) if metadata.is_dir() => {
            for location in ["active", "archive"] {
                let path = work_items.join(location);
                match fs::symlink_metadata(&path) {
                    Err(error) if error.kind() == ErrorKind::NotFound => {}
                    Ok(metadata) if metadata.is_dir() => {
                        if fs::read_dir(&path).ok()?.next().is_some() {
                            return None;
                        }
                    }
                    _ => return None,
                }
            }
        }
        _ => return None,
    }
    Some(Scope::IncompleteAttachment)
}

pub(crate) fn run(arguments: impl IntoIterator<Item = OsString>) -> i32 {
    match execute(arguments) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{error:#}");
            1
        }
    }
}

fn active_hosted_receipt(
    repository: &Path,
    route: &GatePlan,
    path: &Path,
) -> Result<crate::ValidatedHostedReceipt> {
    let execution_repository = std::env::var_os("AI_COCKPIT_VERIFICATION_REPOSITORY")
        .filter(|value| !value.is_empty())
        .context("hosted active governance requires its verification repository")?;
    let orchestration = std::env::var_os("AI_COCKPIT_VERIFICATION_ORCHESTRATION")
        .filter(|value| !value.is_empty())
        .context("hosted active governance requires its same-job orchestration")?;
    let receipt = std::env::var_os("AI_COCKPIT_VERIFICATION_RECEIPT")
        .context("hosted active governance requires its same-job receipt")?;
    ensure!(
        repository.join(receipt) == repository.join("target/hosted-runtime-verification.json"),
        "hosted active governance requires the canonical same-job receipt"
    );
    let contract = crate::load_contract_fact(repository, path)?;
    ensure!(
        route.contract_digest.as_deref() == Some(contract.digest.as_str()),
        "hosted active governance Contract changed after route validation"
    );
    crate::validated_hosted_receipt_path(
        repository,
        Path::new(&execution_repository),
        &repository.join(orchestration),
        &contract,
        route,
        (&route.base_revision, &route.head_revision),
        false,
    )?
    .context("hosted active governance requires a validated same-job receipt")
}

fn execute(arguments: impl IntoIterator<Item = OsString>) -> Result<i32> {
    let options = Options::try_parse_from(
        std::iter::once(OsString::from(
            "ai-cockpit __governance-integrity-source-only",
        ))
        .chain(arguments),
    )
    .context("parse native governance integrity request")?;
    let repository = options
        .repo
        .canonicalize()
        .context("resolve governance integrity repository")?;
    let hosted_route = match (options.scope, options.route_receipt.as_deref()) {
        (Scope::HostedOrdinary | Scope::HostedDevelopment, Some(path)) => {
            let path = crate::local_repository_gates::resolve_repo_file(
                &repository,
                path,
                "hosted governance route",
            )?;
            let route: GatePlan =
                crate::local_repository_gates::read_json_regular(&path, "hosted governance route")?;
            route
                .validate_receipt_digest()
                .map_err(|error| anyhow::anyhow!("{error:?}"))?;
            if std::env::var("AI_COCKPIT_GATE_ROUTE_RECEIPT_DIGEST").as_deref()
                != Ok(route.receipt_digest.as_str())
            {
                bail!("hosted governance requires the executor's validated route binding");
            }
            ensure!(
                matches!(options.scope, Scope::HostedDevelopment) == (route.stage == "pre_ci"),
                "governance scope does not match the validated route stage"
            );
            match (
                route.contract_path.as_deref(),
                options.contract_gate_report.as_deref(),
            ) {
                (Some(contract), Some(report))
                    if (route.stage == "pull_request"
                        && (contract.starts_with(".ai/work-items/archive/")
                            || contract.starts_with(".ai/work-items/active/")))
                        || (route.stage == "release" && options.release_plan.is_some()) =>
                {
                    let (_, digest) =
                        cockpit_repository::validate_contract_quality_gate_report_with_digest(
                            &repository,
                            report,
                            &path,
                        )?;
                    if std::env::var("AI_COCKPIT_GOVERNANCE_CONTRACT_REPORT_DIGEST").as_deref()
                        != Ok(digest.as_str())
                        || crate::local_repository_gates::read_json_regular::<GatePlan>(
                            &path,
                            "hosted governance route",
                        )? != route
                    {
                        bail!(
                            "hosted governance Contract report or route changed after validation"
                        );
                    }
                }
                (None, None) => {}
                _ => bail!("hosted governance requires its matching Contract report"),
            }
            Some(route)
        }
        (Scope::HostedOrdinary | Scope::HostedDevelopment, None) | (_, Some(_)) => {
            bail!("hosted governance requires its bound route receipt")
        }
        (_, None) => None,
    };
    let active_receipt = match hosted_route.as_ref() {
        Some(route) if route.stage == "pull_request" => route
            .contract_path
            .as_deref()
            .filter(|path| path.starts_with(".ai/work-items/active/"))
            .map(|path| active_hosted_receipt(&repository, route, Path::new(path)))
            .transpose()?,
        _ => None,
    };
    let release_request = match (
        hosted_route
            .as_ref()
            .filter(|route| route.stage == "release"),
        options.release_plan.as_deref(),
    ) {
        (Some(route), Some(path)) => Some(selected_release_request(&repository, path, route)?),
        (None, None) => None,
        _ => bail!("hosted release governance requires its selected release plan"),
    };
    let source_only_release = release_request.as_ref().is_some_and(|request| {
        matches!(
            request.mode,
            ReleaseMode::SourceOnlyRelease | ReleaseMode::SourceOnlyPreview
        )
    });
    let verified_source_only = (matches!(options.scope, Scope::SourceOnly) || source_only_release)
        .then(|| ObservedSourceOnlyRoot::observe(&repository))
        .transpose()?;
    let source_only = match options.scope {
        Scope::HostedOrdinary if source_only_release => verified_source_only,
        Scope::SourceOnly => verified_source_only,
        _ => None,
    }
    .map(ObservedSourceOnlyRoot::read_registry);
    let unattached = match options.scope {
        Scope::IncompleteAttachment => {
            ensure!(
                matches!(
                    unattached_scope(&repository),
                    Some(Scope::IncompleteAttachment)
                ),
                "incomplete-attachment governance requires a repository without a readable attachment record"
            );
            let mut findings = source_only_registry_findings(&repository);
            findings.push(json!({
                "workItemId": "repository",
                "code": "invalid_documentation_policy",
                "path": ".ai/project/documentation-policy.json",
                "severity": "error",
            }));
            Some(("invalid", findings))
        }
        Scope::SourceOnly
        | Scope::ActiveAttached
        | Scope::ActiveProblemCatalog
        | Scope::ArchivedAttached
        | Scope::HostedOrdinary
        | Scope::HostedDevelopment => None,
    };
    let report_path =
        crate::local_repository_gates::resolve_target_output(&repository, &options.report)?;
    let active_records = if matches!(
        options.scope,
        Scope::ActiveAttached | Scope::ActiveProblemCatalog
    ) {
        match ordinary_local_active_governance_inventory(&repository).map_err(|error| {
            anyhow::anyhow!("read attached active governance inventory: {error}")
        })? {
            PromotionRead::Legacy(reason) => {
                bail!("active attached governance integrity requires a complete report: {reason}");
            }
            PromotionRead::Native(mut projection) => Some((
                serde_json::from_value(projection["documentationPolicyState"].take())
                    .context("decode active governance policy state")?,
                serde_json::from_value(projection["ordinaryAttachedReport"].take())
                    .context("decode active governance problem report")?,
            )),
        }
    } else {
        None
    };
    let (current_release, metadata_error) = source_only.as_ref().map_or_else(
        || observe_workspace_version(&repository),
        source_only::SourceOnlyObservation::workspace_version,
    );
    if let Some(request) = &release_request
        && metadata_error.is_none()
    {
        ensure!(
            request.version.as_deref() == Some(current_release.as_str()),
            "selected release version does not match the source workspace version"
        );
    }
    let mut cycle_start = None;
    let source_only_records_complete = source_only.is_some();
    let (policy_state, mut records) = match (source_only, unattached, active_records) {
        (Some(observed), _, _) => (
            "not_applicable_unattached".to_owned(),
            observed.complete(metadata_error.is_some())?,
        ),
        (None, Some((policy_state, mut findings)), _) => {
            findings.extend(
                source_only_governance_ledger_findings(&repository)
                    .map_err(|error| anyhow::anyhow!("read governance parity rows: {error}"))?,
            );
            (
                policy_state.to_owned(),
                GovernanceRecords {
                    findings,
                    inventory: Vec::new(),
                    problems: Vec::new(),
                },
            )
        }
        (None, None, Some(active)) => active,
        (None, None, None) if metadata_error.is_some() => (
            "checked".to_owned(),
            GovernanceRecords {
                findings: Vec::new(),
                inventory: Vec::new(),
                problems: Vec::new(),
            },
        ),
        (None, None, None) => {
            let observed = match hosted_route.as_ref() {
                Some(route) => hosted_ordinary_archived_governance_inventory(
                    &repository,
                    &current_release,
                    route,
                    release_request.as_ref(),
                    active_receipt.as_ref().map(|receipt| receipt.path.as_str()),
                ),
                None => ordinary_archived_governance_inventory(&repository, &current_release),
            };
            match observed.map_err(|error| {
                anyhow::anyhow!("read attached archive governance inventory: {error}")
            })? {
                PromotionRead::Native(mut projection) => {
                    cycle_start = serde_json::from_value(projection["currentCycleStart"].take())
                        .context("decode governance cycle start")?;
                    (
                        serde_json::from_value(projection["documentationPolicyState"].take())
                            .context("decode attached archive governance policy state")?,
                        serde_json::from_value(projection["ordinaryAttachedReport"].take())
                            .context("decode attached archive governance integrity report")?,
                    )
                }
                PromotionRead::Legacy(reason) => (
                    "checked".into(),
                    GovernanceRecords {
                        findings: vec![json!({
                            "workItemId": "repository",
                            "code": "archive_evidence_unavailable",
                            "path": ".ai/work-items/archive",
                            "severity": "error",
                            "message": reason,
                        })],
                        inventory: Vec::new(),
                        problems: Vec::new(),
                    },
                ),
            }
        }
    };
    if let Some(receipt) = active_receipt {
        let current = crate::read_bounded_regular(&repository, &repository.join(receipt.path))?;
        ensure!(
            cockpit_core::Digest::sha256_bytes(&current).to_string() == receipt.sha256,
            "hosted active verification receipt changed during governance observation"
        );
    }
    if !source_only_records_complete {
        extend_workspace_and_adapter_findings(
            &repository,
            &mut records.findings,
            metadata_error.is_some(),
        )?;
    }
    crate::repository_gate_report::finalize_governance_integrity_report(
        crate::repository_gate_report::GovernanceIntegrityRequest {
            report_path,
            repository: None,
            documentation_policy_state: policy_state,
            current_cycle_start: cycle_start,
            current_release,
            findings: records.findings,
            inventory: records.inventory,
            problems: records.problems,
            metadata_error,
        },
    )
}

fn selected_release_request(
    repository: &Path,
    path: &Path,
    route: &GatePlan,
) -> Result<ReleaseRequest> {
    let path = crate::local_repository_gates::resolve_repo_file(
        repository,
        path,
        "selected release plan",
    )?;
    let envelope: ReleasePlanEnvelope =
        crate::local_repository_gates::read_json_regular(&path, "selected release plan")?;
    envelope.verify().context("verify selected release plan")?;
    ensure!(
        std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
            && std::env::var("AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST").as_deref()
                == Ok(envelope.plan_digest.as_str()),
        "release governance requires the workflow's validated release plan"
    );
    let request = envelope.plan.request;
    if request.mode == ReleaseMode::HistoricalTagRecovery {
        bail!(
            "historical tag recovery governance must run the registered gates from immutable source {}",
            request.source_revision
        );
    }
    let contract_path = request
        .source_contract_path
        .as_ref()
        .or(request.contract_path.as_ref());
    let contract_digest = request
        .source_contract_digest
        .as_ref()
        .or(request.contract_digest.as_ref());
    let source_binding_matches = match request.mode {
        ReleaseMode::NormalRelease => contract_path.is_some(),
        ReleaseMode::SourceOnlyRelease | ReleaseMode::SourceOnlyPreview => {
            request.source_release_evidence.is_some() && contract_path.is_none()
        }
        _ => false,
    };
    ensure!(
        source_binding_matches
            && std::env::var("GITHUB_SHA").as_deref() == Ok(request.head_revision.as_str())
            && request.source_revision == route.head_revision
            && request.base_revision == route.base_revision
            && contract_path == route.contract_path.as_ref()
            && contract_digest.map(|digest| digest.as_str()) == route.contract_digest.as_deref()
            && request.tag.as_deref().is_some_and(|tag| {
                crate::release_plan_resolution::canonical_tag(tag)
                    && tag.strip_prefix('v') == request.version.as_deref()
            }),
        "release governance source, tag or Contract does not match the validated release route"
    );
    crate::repository_gate_inventory::validate_release_execution_receipt(
        repository,
        route,
        &request.source_revision,
    )?;
    Ok(request)
}

fn observe_workspace_version(repository: &Path) -> (String, Option<String>) {
    match current_release(repository) {
        Ok(version) => (version, None),
        Err(error) => ("unknown".to_owned(), Some(format!("{error:#}"))),
    }
}

fn extend_workspace_and_adapter_findings(
    repository: &Path,
    findings: &mut Vec<Value>,
    metadata_unavailable: bool,
) -> Result<()> {
    if metadata_unavailable {
        findings.push(json!({
            "workItemId": "repository",
            "code": "unknown_problem",
            "path": "cargo-metadata",
            "severity": "error",
        }));
    }
    findings.extend(adapter_integrity::findings(repository)?);
    Ok(())
}

fn current_release(repository: &Path) -> Result<String> {
    let fixture = repository.join("cargo-metadata.json");
    let metadata = if fixture.is_file() {
        serde_json::from_slice::<Value>(&fs::read(&fixture).context("read cargo metadata fixture")?)
            .context("parse cargo metadata fixture")?
    } else {
        let output = Command::new("cargo")
            .args(["metadata", "--locked", "--format-version", "1", "--no-deps"])
            .current_dir(repository)
            .output()
            .context("run cargo metadata for governance report")?;
        if !output.status.success() {
            bail!(
                "cargo metadata exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )
        }
        serde_json::from_slice::<Value>(&output.stdout).context("parse cargo metadata output")?
    };
    let versions = metadata
        .get("packages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|package| package.get("source").is_none_or(Value::is_null))
        .filter_map(|package| package.get("version").and_then(Value::as_str))
        .collect::<std::collections::BTreeSet<_>>();
    if versions.len() != 1 {
        bail!("workspace versions are not singular: {versions:?}")
    }
    Ok(versions.into_iter().next().unwrap().to_owned())
}

#[cfg(test)]
pub(crate) mod release_cli_tests {
    use super::*;

    #[test]
    fn governance_release_plan_with_no_contract_still_requires_route_receipt() {
        assert_release_plan_with_no_contract();
    }

    pub(crate) fn assert_release_plan_with_no_contract() {
        let arguments = [
            "governance",
            "--repo",
            ".",
            "--report",
            "governance.json",
            "--scope",
            "hosted-ordinary",
            "--release-plan",
            "plan.json",
        ];
        assert!(Options::try_parse_from(arguments).is_err());
        let options = Options::try_parse_from(
            arguments
                .into_iter()
                .chain(["--route-receipt", "route.json"]),
        )
        .unwrap();
        assert_eq!(
            options.release_plan.as_deref(),
            Some(Path::new("plan.json"))
        );
        assert!(options.contract_gate_report.is_none());
    }
}
