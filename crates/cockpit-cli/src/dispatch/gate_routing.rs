use super::*;

#[path = "legacy_tier_replay_rule.rs"]
mod legacy_tier_replay_rule;
use legacy_tier_replay_rule::allows_legacy_tier_replay;

pub(super) struct GatePlanOptions<'a> {
    pub(super) repo: &'a Path,
    pub(super) manifest: &'a Path,
    pub(super) base: &'a Option<String>,
    pub(super) head: &'a Option<String>,
    pub(super) stage: &'a Option<String>,
    pub(super) risk: &'a Option<String>,
    pub(super) contract: Option<&'a PathBuf>,
    pub(super) receipt: &'a Path,
    pub(super) validate_receipt: bool,
    pub(super) hosted_verification_repository: Option<&'a Path>,
    pub(super) hosted_verification_orchestration: Option<&'a Path>,
    pub(super) run_hosted_workspace_packages: bool,
}

pub(super) fn run_gate_plan(options: GatePlanOptions<'_>) -> Result<()> {
    let GatePlanOptions {
        repo,
        manifest,
        base,
        head,
        stage,
        risk,
        contract,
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
    let requested_profile = if let Some(plan) = existing.as_ref()
        && let Some(requested) = plan.requested_profile.as_ref()
    {
        if !allows_legacy_tier_replay!(
            manifest_value.schema_version == 2,
            plan.schema_version == cockpit_verification::gate_plan::GATE_PLAN_SCHEMA_VERSION
        ) {
            anyhow::bail!("retired tier data is only valid in historical gate-plan receipts");
        }
        Some(requested.clone())
    } else {
        None
    };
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

pub(super) fn git_impact_changes(
    root: &Path,
    base: &str,
    head: &str,
    paths: &[String],
) -> Result<(Vec<ChangedPath>, bool)> {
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
        return Ok((
            paths
                .iter()
                .map(|path| ChangedPath {
                    path: path.clone(),
                    kind: ChangeKind::Unknown,
                })
                .collect(),
            false,
        ));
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
    Ok((
        paths
            .iter()
            .map(|path| ChangedPath {
                path: path.clone(),
                kind: kinds.get(path).copied().unwrap_or(ChangeKind::Unknown),
            })
            .collect(),
        paths.is_empty() && bytes.is_empty(),
    ))
}

pub(super) fn run_impact_plan(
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
        requested_profile: if manifest_value.schema_version == 2 {
            route.requested_profile.clone()
        } else {
            None
        },
        changed_paths: changed_paths.clone(),
        manifest_digest: format!("sha256:{}", hex::encode(sha256_bytes(&manifest_bytes))),
        contract_path: contract.as_ref().map(|fact| fact.relative_path.clone()),
        contract_digest: contract.as_ref().map(|fact| fact.digest.clone()),
        contract_risk: contract.as_ref().map(|fact| fact.risk.clone()),
    };
    validate_gate_plan(&manifest_value, &input, &route)
        .map_err(|error| anyhow::anyhow!(format_gate_plan_error(error)))?;
    let facts = git_impact_changes(&root, &base_revision, &head_revision, &changed_paths)?;
    let expected = DevelopmentImpactReceipt::derive(
        &manifest_value,
        &route,
        facts.0.clone(),
        final_candidate,
        facts.1,
    )?;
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
                !actual.selected_gate_ids.is_empty() || actual.is_verified_no_change(),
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

pub(super) fn run_release_plan(input: &Path, output: Option<&Path>) -> Result<()> {
    let request_bytes = fs::read(input).context("read ReleaseRequest")?;
    let request: ReleaseRequestInput =
        serde_json::from_slice(&request_bytes).context("parse ReleaseRequestInput JSON")?;
    write_release_plan(request, output)
}

#[derive(Parser)]
pub(super) struct ReleasePlanFields {
    #[arg(long, allow_hyphen_values = true)]
    pub(super) repository_id: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) event: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) head_revision: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) base_revision: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) source_revision: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) from_tag: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) to_tag: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) work_item_id: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) source_work_item_id: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) contract_path: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) contract_digest: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) source_contract_path: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) source_contract_digest: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) handoff_run_id: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) reuse_run_id: String,
    #[arg(long, allow_hyphen_values = true)]
    pub(super) reuse_acceptance_run_id: String,
    #[arg(long, action = clap::ArgAction::Set)]
    pub(super) publish_existing_tag: bool,
    #[arg(long, action = clap::ArgAction::Set)]
    pub(super) publish_candidate: bool,
    #[arg(long)]
    pub(super) publish_target: Option<ReleasePublishTarget>,
    #[arg(long, action = clap::ArgAction::Set, default_value_t = false)]
    pub(super) publish_selected_platform: bool,
    #[arg(long, action = clap::ArgAction::Set)]
    pub(super) post_release_acceptance: bool,
    #[arg(long, action = clap::ArgAction::Set)]
    pub(super) close_only: bool,
    #[arg(long, requires = "archive_finish_parent")]
    pub(super) archive_repository: Option<PathBuf>,
    #[arg(long, requires = "archive_repository")]
    pub(super) archive_finish_parent: Option<String>,
    #[arg(long = "recovery-evidence", num_args = 2, value_names = ["PATH", "DIGEST"], allow_hyphen_values = true)]
    pub(super) recovery_evidence_fields: Vec<String>,
    #[arg(long)]
    pub(super) output: PathBuf,
}

impl ReleasePlanFields {
    pub(super) fn resolve(self) -> Result<()> {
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

pub(super) fn write_release_plan(
    request: ReleaseRequestInput,
    output: Option<&Path>,
) -> Result<()> {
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

pub(super) struct ContractFact {
    pub(super) relative_path: String,
    pub(super) digest: String,
    pub(super) risk: String,
}

pub(super) fn load_contract_fact(root: &Path, path: &Path) -> Result<ContractFact> {
    let fact = read_route_contract(root, path)?;
    if let Some(summary) = read_active_route_summary(root, &fact.relative_path)? {
        validate_lifecycle_summary(&summary)
            .map_err(|error| anyhow::anyhow!(format_gate_plan_error(error)))?;
    }
    Ok(fact)
}

pub(super) fn read_route_contract(root: &Path, path: &Path) -> Result<ContractFact> {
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

pub(super) fn read_active_route_summary(
    root: &Path,
    relative: &str,
) -> Result<Option<serde_json::Value>> {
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

pub(super) fn resolve_repo_path(root: &Path, path: &Path) -> Result<PathBuf> {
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

pub(super) fn sha256_bytes(bytes: &[u8]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes).into()
}

pub(super) fn run_git_bytes(root: &Path, args: &[String]) -> Result<Vec<u8>> {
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

pub(super) fn resolve_git_revision(root: &Path, revision: &str) -> Result<String> {
    let selector = format!("{revision}^{{commit}}");
    let output = run_git_bytes(root, &["rev-parse".into(), "--verify".into(), selector])?;
    let value = String::from_utf8(output).context("git revision is not UTF-8")?;
    let value = value.trim();
    if value.len() != 40 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        anyhow::bail!("invalid Git commit: {revision}");
    }
    Ok(value.to_owned())
}

pub(super) struct DuplicateKeySeed;

pub(super) struct DuplicateKeyVisitor;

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
pub(super) struct HostedRouteEvidence {
    pub(super) schema_version: u32,
    pub(super) work_item_id: String,
    pub(super) runtime_digest: String,
    pub(super) execution_repository: String,
    pub(super) formal_receipt_digest: String,
    pub(super) verification_state: String,
    pub(super) failure_reason: Option<String>,
    pub(super) execution_output: Option<HostedRouteOutput>,
    pub(super) initial_actions: Vec<String>,
    pub(super) refreshed_actions: Vec<String>,
    pub(super) preflight_state: String,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct HostedRouteOutput {
    pub(super) schema_version: u32,
    pub(super) source: String,
    pub(super) file: String,
    pub(super) sha256: String,
    pub(super) provider_context: Option<HostedRouteProvider>,
    pub(super) environment_digest: String,
    pub(super) cargo_context: Option<serde_json::Value>,
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct HostedRouteProvider {
    pub(super) repository: String,
    pub(super) run_id: String,
    pub(super) run_attempt: String,
    pub(super) job: String,
    pub(super) head_sha: String,
    pub(super) runner_os: String,
}

pub(super) fn read_bounded_regular(root: &Path, path: &Path) -> Result<Vec<u8>> {
    let relative = path
        .strip_prefix(root)
        .context("hosted evidence escapes its repository")?;
    read_hosted_evidence(root, relative).context("read pinned hosted evidence")
}

pub(super) struct ValidatedHostedReceipt {
    pub(super) path: String,
    pub(super) sha256: String,
    pub(super) coverage: Option<workspace_package_runner::AuthenticatedCoverage>,
}

pub(super) fn validated_hosted_receipt_path(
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

pub(super) fn git_changed_paths(root: &Path, base: &str, head: &str) -> Result<Vec<String>> {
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

pub(super) fn format_gate_plan_error(error: GatePlanError) -> String {
    match error {
        GatePlanError::LifecycleInvalid(detail) => {
            format!("lifecycle_transition_invalid: {detail}")
        }
        GatePlanError::LifecycleStale(detail) => format!("lifecycle_transition_stale: {detail}"),
        other => other.to_string(),
    }
}
