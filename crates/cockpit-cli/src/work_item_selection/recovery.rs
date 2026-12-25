use std::{fs, path::Path};

use serde_json::Value;

use super::{
    Context, Failure, SelectionResult, canonical_digest, contract_id, is_hex, is_work_item,
    json_value, regular, text,
};

fn invalid(message: &'static str) -> Failure {
    Failure::new("recovery_binding_invalid", message)
}

pub(super) fn validate_pr_successor(
    ctx: &Context<'_>,
    predecessor_path: &Path,
    successor_path: &Path,
) -> SelectionResult<()> {
    let repository_id = ctx.repository_id()?;
    let predecessor_id = contract_id(predecessor_path);
    let successor_id = contract_id(successor_path);
    if !is_work_item(predecessor_id)
        || !is_work_item(successor_id)
        || predecessor_id == successor_id
    {
        return Err(Failure::new(
            "work_item_contract_ambiguous",
            "shared PR has no distinct safe predecessor and successor identities",
        ));
    }
    ctx.validate_archive(
        predecessor_path,
        predecessor_id,
        Some(successor_id),
        &repository_id,
    )?;
    if successor_path.parent() == Some(ctx.archive.as_path()) {
        ctx.validate_archive(successor_path, successor_id, None, &repository_id)?;
    }
    if !regular(successor_path) {
        return Err(invalid(
            "successor Contract must be a regular non-symlink file",
        ));
    }

    let same_pr = |contract: &Value, id: &str| {
        contract["workItemId"] == id
            && contract["repositoryId"] == repository_id
            && contract["resourceContext"]["branch"] == ctx.options.pr_head_ref
            && contract["resourceContext"]["pullRequest"] == ctx.options.pr_url
    };
    let predecessor = json_value(predecessor_path)
        .filter(|contract| {
            same_pr(contract, predecessor_id) && contract["predecessorWorkItemId"] != successor_id
        })
        .ok_or_else(|| {
            invalid("archived predecessor identity, repository or PR binding is inconsistent")
        })?;
    let predecessor_digest = canonical_digest(&predecessor);
    let successor = json_value(successor_path)
        .filter(|contract| {
            same_pr(contract, successor_id)
                && contract["predecessorWorkItemId"] == predecessor_id
                && contract["predecessorContractDigest"] == predecessor_digest
        })
        .ok_or_else(|| {
            invalid("successor does not bind the exact archived predecessor Contract and PR")
        })?;
    let decision_relative = text(&successor["recoveryDecisionPath"]);
    if decision_relative.is_empty() {
        return Err(invalid("successor has no recovery decision path"));
    }
    if [".ai", ".ai/decisions"].into_iter().any(|path| {
        fs::symlink_metadata(ctx.root.join(path))
            .is_ok_and(|metadata| metadata.file_type().is_symlink())
    }) {
        return Err(invalid(
            "recovery decision directories must not be symlinks",
        ));
    }
    let prefix = format!(".ai/decisions/{predecessor_id}.recovery");
    let required_digest = if decision_relative == format!("{prefix}.json") {
        None
    } else {
        let suffix = decision_relative
            .strip_prefix(&format!("{prefix}."))
            .and_then(|suffix| suffix.strip_suffix(".json"))
            .ok_or_else(|| invalid("successor recovery decision path is not the exact repository-local predecessor path"))?;
        if !is_hex(suffix, 64) {
            return Err(invalid(
                "recovery decision suffix is not a canonical digest",
            ));
        }
        Some(format!("sha256:{suffix}"))
    };
    let decision_path = ctx.root.join(decision_relative);
    if !regular(&decision_path) {
        return Err(invalid(
            "recovery decision must be a regular non-symlink file",
        ));
    }
    let invalid_decision = || {
        invalid(
            "recovery decision does not bind the unique repository-local predecessor and successor",
        )
    };
    let decision = json_value(&decision_path).ok_or_else(invalid_decision)?;
    if required_digest.is_some_and(|digest| canonical_digest(&decision) != digest) {
        return Err(invalid("recovery decision digest does not match its path"));
    }
    if decision["schemaVersion"] != 1
        || decision["decision"] != "successor"
        || decision["workItemId"] != predecessor_id
        || decision["repositoryId"] != repository_id
        || decision["predecessorWorkItemId"] != predecessor_id
        || decision["predecessorContractDigest"] != predecessor_digest
        || decision["successorWorkItemId"] != successor_id
    {
        return Err(invalid_decision());
    }
    Ok(())
}
