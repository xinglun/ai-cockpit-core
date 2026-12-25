use super::*;
use serde_json::json;

fn reject<T>(code: &str, message: &str) -> SelectionResult<T> {
    Err(Failure::new(code, message))
}

fn numeric_id(id: &str) -> bool {
    id.as_bytes()
        .first()
        .is_some_and(|first| (b'1'..=b'9').contains(first))
        && id.bytes().all(|byte| byte.is_ascii_digit())
}

struct Modes {
    existing: bool,
    candidate: bool,
    post: bool,
    close: bool,
}

impl Modes {
    fn parse(options: &Options) -> SelectionResult<Self> {
        let flag = |value: &str, code: &str, flag: &str| {
            value
                .parse::<bool>()
                .map_err(|_| Failure::new(code, format!("{flag} must be true or false")))
        };
        Ok(Self {
            existing: flag(
                &options.publish_existing_tag,
                "invalid_publish_mode",
                "publish_existing_tag",
            )?,
            candidate: flag(
                &options.publish_candidate,
                "invalid_publish_candidate_mode",
                "publish_candidate",
            )?,
            post: flag(
                &options.post_release_acceptance,
                "invalid_post_release_mode",
                "post_release_acceptance",
            )?,
            close: flag(&options.close_only, "invalid_close_only_mode", "close_only")?,
        })
    }

    fn governed(&self) -> bool {
        self.existing || self.candidate || self.post
    }
}

pub(super) fn prevalidate(ctx: &Context<'_>) -> SelectionResult<Option<Value>> {
    let o = ctx.options;
    if o.event != "workflow_dispatch" {
        return Ok(None);
    }
    if !is_semver_tag(&o.to_tag) {
        return reject(
            "invalid_to_tag",
            "to_tag must be a canonical semantic Release tag",
        );
    }
    if !o.from_tag.is_empty() {
        if !is_semver_tag(&o.from_tag) {
            return reject(
                "invalid_from_tag",
                "from_tag must be a canonical semantic Release tag",
            );
        }
        if o.from_tag == o.to_tag {
            return reject(
                "invalid_release_pair",
                "from_tag and to_tag must be distinct",
            );
        }
    }
    let modes = Modes::parse(o)?;
    for (conflict, message) in [
        (
            modes.existing && modes.post,
            "publish_existing_tag and post_release_acceptance cannot both be true",
        ),
        (
            modes.existing && modes.candidate,
            "publish_existing_tag and publish_candidate cannot both be true",
        ),
        (
            modes.candidate && modes.post,
            "publish_candidate and post_release_acceptance cannot both be true",
        ),
        (
            modes.close && modes.existing,
            "close-only recovery cannot publish or recover publication",
        ),
    ] {
        if conflict {
            return reject("conflicting_release_modes", message);
        }
    }
    let explicit_contract = !o.work_item_id.is_empty() || !o.contract_path.is_empty();
    if modes.close {
        if !modes.post {
            return reject(
                "invalid_close_only_mode",
                "close-only recovery requires post_release_acceptance=true",
            );
        }
        if !numeric_id(&o.reuse_acceptance_run_id) {
            return reject(
                "reuse_acceptance_run_id_required",
                "close-only recovery requires an explicit prior acceptance run",
            );
        }
        if !explicit_contract {
            return reject(
                "work_item_id_required",
                "close-only recovery requires an explicit Work Item identity",
            );
        }
    } else if modes.post {
        if !numeric_id(&o.reuse_run_id) {
            return reject(
                "reuse_run_id_required",
                "post-release-only acceptance requires an explicit successful helper run",
            );
        }
        if !explicit_contract {
            return reject(
                "work_item_id_required",
                "post-release-only acceptance requires an explicit Work Item identity",
            );
        }
    } else if !modes.governed() {
        if !numeric_id(&o.handoff_run_id) {
            return reject(
                "handoff_run_id_required",
                "independent public acceptance requires a completed handoff_run_id",
            );
        }
        return Ok(Some(json!({
            "schemaVersion":1,"kind":"work_item_selection","state":"ready","event":o.event,
            "mode":"public_acceptance","headRevision":o.head,"fromTag":o.from_tag,"toTag":o.to_tag,
            "handoffRunId":o.handoff_run_id,"contractPath":null,"workItemId":null,
            "baseRevision":null,"releaseSourceRevision":null,"selectionMethod":"explicit_public_handoff",
        })));
    }
    if !explicit_contract {
        return reject(
            "work_item_id_required",
            "recovery requires an explicit work_item_id or contract path",
        );
    }
    if (modes.existing || modes.candidate || !modes.close)
        && o.source_work_item_id.is_empty()
        && o.source_contract_path.is_empty()
    {
        return reject(
            "source_identity_required",
            "publication and post-release acceptance require an explicit source Work Item or Contract identity",
        );
    }
    Ok(None)
}

fn source_revision(ctx: &Context<'_>, tag: &str) -> SelectionResult<String> {
    let requested = &ctx.options.release_source_revision;
    let revision = if requested.is_empty() {
        ctx.git(&["ls-remote", "origin", &format!("refs/tags/{tag}^{{}}")])
            .and_then(|output| output.split_whitespace().next().map(str::to_owned))
            .unwrap_or_default()
    } else {
        requested.clone()
    };
    if !is_hex(&revision, 40) {
        return reject(
            "release_tag_missing",
            "immutable release tag does not resolve to a commit",
        );
    }
    Ok(revision)
}

fn check_resource(contract: &Contract) -> SelectionResult<()> {
    let resource = &contract.value["resourceContext"];
    if resource.is_null() {
        return reject(
            "release_resource_context_missing",
            "publication requires a bound resourceContext before build or public acceptance",
        );
    }
    if !resource.is_object() {
        return reject(
            "release_resource_context_invalid",
            "publication requires resourceContext to be an object",
        );
    }
    let pull = text(&resource["pullRequest"]);
    if pull == "pending" || pull.starts_with("pending:") {
        return reject(
            "release_resource_context_provisional",
            "publication cannot use a provisional resourceContext",
        );
    }
    for field in [
        "baseBranch",
        "baseRemote",
        "branch",
        "pullRequest",
        "provider",
        "worktree",
    ] {
        if text(&resource[field]).is_empty() {
            return Err(Failure::new(
                "release_resource_context_incomplete",
                format!("publication resourceContext is missing {field}"),
            ));
        }
    }
    Ok(())
}

fn archive_source(ctx: &Context<'_>, contract: &Contract) -> SelectionResult<PathBuf> {
    let o = ctx.options;
    if o.source_work_item_id != contract.id || !o.source_contract_path.is_empty() {
        return reject(
            "source_work_item_id_mismatch",
            "archive and source must identify the same Work Item",
        );
    }
    let revision = source_revision(ctx, &o.to_tag)?;
    if ctx.git(&["rev-parse", "HEAD"]).as_deref() != Some(o.head.as_str()) {
        return reject(
            "workflow_head_mismatch",
            "checkout must match workflow revision",
        );
    }
    cockpit_repository::validate_release_archive_transition(
        &ctx.root,
        &contract.id,
        &revision,
        &o.head,
        None,
    )
    .map_err(|error| Failure::new("release_transition_invalid", error.to_string()))?;
    let manifest = ctx.archive.join(format!("{}.archive.json", contract.id));
    for path in [&contract.path, &manifest] {
        let relative = ctx.relative(path);
        if !regular(path)
            || ctx
                .git_bytes(&["show", &format!("{}:{relative}", o.head)])
                .zip(std::fs::read(path).ok())
                .is_none_or(|(committed, current)| committed != current)
        {
            return reject(
                "archive_head_mismatch",
                "archive Contract and manifest must match workflow revision",
            );
        }
    }
    Ok(ctx.active.join(format!("{}.contract.json", contract.id)))
}

fn recovery_lineage(ctx: &Context<'_>, contract: &Contract) -> SelectionResult<&'static str> {
    let predecessor = text(&contract.value["predecessorWorkItemId"]);
    let digest = text(&contract.value["predecessorContractDigest"]);
    let decision = text(&contract.value["recoveryDecisionPath"]);
    if [predecessor, digest, decision]
        .iter()
        .all(|field| field.is_empty())
    {
        return Ok("standalone_retry");
    }
    if [predecessor, digest, decision]
        .iter()
        .any(|field| field.is_empty())
    {
        return reject(
            "recovery_binding_missing",
            "recovery Contract has no complete predecessor binding",
        );
    }
    let decisions = ctx.root.join(".ai/decisions");
    let path = ctx.root.join(decision);
    if !path.parent().is_some_and(|parent| {
        parent
            .canonicalize()
            .ok()
            .is_some_and(|parent| parent.starts_with(&decisions))
    }) || !regular(&path)
    {
        return reject(
            "recovery_binding_invalid",
            "recovery decision must be a regular file in the repository decision directory",
        );
    }
    let binding = json_value(&path).unwrap_or_default();
    if binding["decision"] != "successor"
        || binding["predecessorWorkItemId"] != predecessor
        || binding["successorWorkItemId"] != contract.id
    {
        return reject(
            "recovery_binding_invalid",
            "recovery decision does not bind the selected predecessor and successor",
        );
    }
    Ok("successor")
}

pub(super) fn complete(
    ctx: &Context<'_>,
    contract: &Contract,
    method: &str,
    archived: bool,
    repository_id: &str,
) -> SelectionResult<Value> {
    let o = ctx.options;
    let dispatch = o.event == "workflow_dispatch";
    let modes = if dispatch {
        Modes::parse(o)?
    } else {
        Modes {
            existing: false,
            candidate: false,
            post: false,
            close: false,
        }
    };
    if dispatch && modes.governed() {
        check_resource(contract)?;
    }
    let mut source_path = contract.path.clone();
    let mut source = None;
    let source_method = if archived && method == "archived_candidate_governance" {
        source_path = archive_source(ctx, contract)?;
        "archive_bound_source_revision"
    } else if !o.source_work_item_id.is_empty() || !o.source_contract_path.is_empty() {
        if !o.source_work_item_id.is_empty() && !is_work_item(&o.source_work_item_id) {
            return reject(
                "invalid_source_work_item_id",
                "source_work_item_id is not a safe Work Item identifier",
            );
        }
        let method = if o.source_contract_path.is_empty() {
            source_path = ctx
                .active
                .join(format!("{}.contract.json", o.source_work_item_id));
            "explicit_source_work_item_id"
        } else {
            let input = ctx.root.join(&o.source_contract_path);
            let parent = input
                .parent()
                .and_then(|path| path.canonicalize().ok())
                .ok_or_else(|| {
                    Failure::new(
                        "source_contract_path_missing",
                        "source Contract path parent directory does not exist",
                    )
                })?;
            let name = input
                .file_name()
                .filter(|name| {
                    name.to_str()
                        .is_some_and(|name| name.ends_with(".contract.json"))
                })
                .ok_or_else(|| {
                    Failure::new(
                        "source_contract_path_out_of_scope",
                        "source Contract path must point into the active Work Item directory",
                    )
                })?;
            if !parent.starts_with(&ctx.active) {
                return reject(
                    "source_contract_path_out_of_scope",
                    "source Contract path must point into the active Work Item directory",
                );
            }
            source_path = parent.join(name);
            "explicit_source_contract_path"
        };
        source = Some(ctx.validate_contract(
            &source_path,
            &o.source_work_item_id,
            "source_contract",
            false,
            repository_id,
        )?);
        method
    } else {
        "same_as_governance"
    };
    let source = source.as_ref().unwrap_or(contract);
    let lineage = if dispatch && modes.governed() {
        Some(recovery_lineage(ctx, contract)?)
    } else {
        None
    };
    let tagged = ctx.is_release_tag_push();
    let resolved = if dispatch || tagged {
        let tag = if o.to_tag.is_empty() {
            std::env::var("GITHUB_REF_NAME").unwrap_or_default()
        } else {
            o.to_tag.clone()
        };
        if !is_semver_tag(&tag) {
            return reject("invalid_release_tag", "release tag must be canonical");
        }
        source_revision(ctx, &tag)?
    } else {
        String::new()
    };
    let mode = if dispatch && modes.governed() {
        if modes.close {
            "close_only"
        } else if modes.post {
            "post_release_acceptance"
        } else {
            "release_recovery"
        }
    } else if o.event == "pull_request" {
        "pull_request"
    } else if tagged {
        "tag_release"
    } else {
        "merge"
    };
    let nonempty = |value: &str| (!value.is_empty()).then(|| value.to_owned());
    Ok(json!({
        "schemaVersion":1,"kind":"work_item_selection","state":"ready","event":o.event,
        "mode":mode,"headRevision":o.head,"releaseSourceRevision":resolved,
        "workItemId":contract.id,"contractPath":ctx.relative(&contract.path),
        "contractDigest":contract.digest,"baseRevision":contract.base,
        "sourceWorkItemId":source.id,"sourceContractPath":ctx.relative(&source_path),
        "sourceContractDigest":source.digest,"sourceBaseRevision":source.base,
        "sourceSelectionMethod":source_method,"selectionMethod":method,"recoveryLineage":lineage,
        "reuseRunId":nonempty(&o.reuse_run_id),"reuseAcceptanceRunId":nonempty(&o.reuse_acceptance_run_id),
        "closeOnly":o.close_only == "true","fromTag":nonempty(&o.from_tag),"toTag":nonempty(&o.to_tag),
    }))
}
