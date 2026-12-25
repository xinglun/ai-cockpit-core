use super::*;

fn env_value(name: &str) -> Result<String> {
    std::env::var(name).with_context(|| format!("missing release native identity {name}"))
}

pub(super) const CONTRACT_REPORT: &str = "target/rust-contract-quality-gate.json";

pub(crate) fn validate_admission(
    repository: &Path,
    manifest_path: &Path,
    route: &GatePlan,
) -> Result<(ReleasePlanEnvelope, ReleaseHost, Value)> {
    let host = ReleaseHost::current().map_err(anyhow::Error::msg)?;
    let plan_path = resolve_repo_file(repository, Path::new(PLAN), "release plan")?;
    let envelope: ReleasePlanEnvelope = read_json_regular(&plan_path, "release plan")?;
    envelope.verify()?;
    let request = &envelope.plan.request;
    let actual_manifest = resolve_repo_file(repository, Path::new(MANIFEST), "release manifest")?;
    ensure!(
        manifest_path == actual_manifest,
        "release must execute the registered manifest"
    );
    let actual_head =
        git_output(repository, &["rev-parse", "HEAD"]).context("release checkout HEAD missing")?;
    let actual_tree = git_output(repository, &["rev-parse", "HEAD^{tree}"])
        .context("release checkout tree missing")?;
    let provider_repository_id: u64 = env_value("GITHUB_REPOSITORY_ID")?.parse()?;
    let run_id: u64 = env_value("GITHUB_RUN_ID")?.parse()?;
    let attempt: u64 = env_value("GITHUB_RUN_ATTEMPT")?.parse()?;
    ensure!(
        request.source_revision == actual_head
            && request.base_revision == route.base_revision
            && env_value("GITHUB_ACTIONS")? == "true"
            && env_value("GITHUB_EVENT_NAME")? == "workflow_dispatch"
            && env_value("GITHUB_SHA")? == request.head_revision
            && env_value("GITHUB_WORKFLOW_SHA")? == request.head_revision
            && provider_repository_id != 0
            && run_id != 0
            && attempt == 1
            && env_value("AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST")?
                == envelope.plan_digest.as_str()
            && env_value("AI_COCKPIT_RELEASE_NATIVE_TARGET")? == host.as_target()
            && file_digest(&actual_manifest)? == route.manifest_digest,
        "release native execution identity differs from validated run, source, manifest or host"
    );
    crate::repository_gate_inventory::validate_release_execution_receipt(
        repository,
        route,
        &actual_head,
    )?;
    let mut identity = json!({
        "repositoryId": request.repository_id, "releasePlanDigest": envelope.plan_digest,
        "routeDigest": route.receipt_digest, "sourceRevision": actual_head, "sourceTree": actual_tree,
        "manifestDigest": route.manifest_digest, "runId": run_id, "runAttempt": attempt,
    });
    match request.mode {
        ReleaseMode::SourceOnlyRelease => {
            let binding = request
                .source_release_evidence
                .as_ref()
                .and_then(|evidence| evidence.branch_binding.as_ref())
                .context("independent release branch binding missing")?;
            ensure!(
                request.repository_id == provider_repository_id.to_string()
                    && request.source_contract_path.is_none()
                    && request.contract_path.is_none()
                    && route.contract_path.is_none()
                    && route.contract_digest.is_none()
                    && request.head_revision == actual_head
                    && binding.candidate_revision == actual_head
                    && binding.candidate_tree == actual_tree
                    && binding.workflow_revision == actual_head
                    && env_value("GITHUB_REF")? == format!("refs/heads/{}", binding.branch)
                    && run_id == binding.run_id.get()
                    && binding.run_attempt.get() == attempt
                    && env_value("GITHUB_ACTOR")? == binding.actor
                    && binding.manifest_digest.as_str() == route.manifest_digest
                    && source_only_terminal_records_unavailable(repository),
                "independent release identity differs from the validated unattached source branch"
            );
        }
        ReleaseMode::NormalRelease => {
            let contract_path = request
                .source_contract_path
                .as_ref()
                .or(request.contract_path.as_ref());
            let contract_digest = request
                .source_contract_digest
                .as_ref()
                .or(request.contract_digest.as_ref());
            ensure!(
                request.source_release_evidence.is_none()
                    && request.publish_target.is_none()
                    && !request.publish_selected_platform
                    && request.work_item_id.is_some()
                    && request.contract_path.is_some()
                    && request.contract_digest.is_some()
                    && contract_path.is_some()
                    && contract_path == route.contract_path.as_ref()
                    && contract_digest.map(|digest| digest.as_str())
                        == route.contract_digest.as_deref()
                    && env_value("AI_COCKPIT_RELEASE_SOURCE_TREE")? == actual_tree,
                "managed release requires its selected full-platform source and Contract"
            );
            let digest = validate_release_contract_report(repository, route)?;
            identity["providerRepositoryId"] = json!(provider_repository_id);
            identity["contractGateReportDigest"] = json!(digest);
        }
        _ => bail!("retired or acceptance-only release mode cannot execute native release gates"),
    }
    let status = run_git(
        repository,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?;
    ensure!(status.stdout.is_empty(), "release checkout is not clean");
    Ok((envelope, host, identity))
}

fn validate_release_contract_report(repository: &Path, route: &GatePlan) -> Result<String> {
    ensure!(
        route.contract_path.is_some() && route.contract_digest.is_some(),
        "managed release requires a bound Contract route"
    );
    let report = resolve_repo_file(
        repository,
        Path::new(CONTRACT_REPORT),
        "release Contract report",
    )?;
    let receipt = resolve_repo_file(repository, Path::new(ROUTE), "release route")?;
    let (_report, digest) = cockpit_repository::validate_contract_quality_gate_report_with_digest(
        repository, &report, &receipt,
    )?;
    Ok(digest.to_string())
}
