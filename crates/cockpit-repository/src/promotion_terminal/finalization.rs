use super::{
    TerminalSubject, canonical_digest, complete_context, concrete_context, is_lower_hex,
    legacy_sequence, matching_version, nonblank, nonempty, read_promotion_json, references,
    require,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

struct Transition {
    path: String,
    envelope: Value,
}

impl Transition {
    fn receipt(&self) -> &Value {
        &self.envelope["receipt"]
    }
}

type Transitions = BTreeMap<u64, Transition>;

const CLOSE_HEAD_FIELDS: [&str; 3] = [
    "resourceFinalizationSequence",
    "resourceFinalizationHeadPath",
    "resourceFinalizationHeadDigest",
];

fn receipt_identity(
    subject: &TerminalSubject<'_>,
    receipt: &Value,
    context: Option<&Value>,
    worktree_id: Option<&Value>,
) -> Result<(), String> {
    require(
        receipt["workItemId"] == subject.id,
        "finalization Work Item identity mismatch",
    )?;
    require(
        receipt["repositoryId"] == subject.repository_id,
        "finalization repository identity mismatch",
    )?;
    require(
        receipt["contractDigest"] == subject.contract_digest,
        "finalization Contract digest mismatch",
    )?;
    let pr = &receipt["pullRequest"];
    require(pr.is_object(), "finalization pull request is missing")?;
    if let Some(context) = context {
        require(
            receipt["resourceContext"] == *context
                && receipt["provider"] == context["provider"]
                && pr["url"] == context["pullRequest"]
                && pr["baseBranch"] == context["baseBranch"]
                && pr["baseRemote"] == context["baseRemote"],
            "finalization resource context identity mismatch",
        )?;
        let branch = &receipt["branch"];
        let worktree = &receipt["worktree"];
        require(
            branch.is_object()
                && worktree.is_object()
                && branch["name"] == context["branch"]
                && branch["remote"] == context["baseRemote"]
                && worktree["branch"] == context["branch"]
                && worktree["path"] == context["worktree"]
                && nonblank(&worktree["worktreeId"])
                && worktree_id.is_none_or(|id| worktree["worktreeId"] == *id),
            "finalization concrete resource identity mismatch",
        )?;
    }
    if receipt["contractBaseRevision"].is_null() {
        require(
            pr["baseRevision"] == subject.base_revision,
            "finalization pull-request base does not match archived Contract",
        )
    } else {
        require(
            receipt["contractBaseRevision"] == subject.base_revision,
            "finalization Contract base does not match archived Contract",
        )?;
        require(
            nonempty(&pr["baseRevision"]),
            "finalization pull-request base is missing",
        )
    }
}

fn legacy_context<'a>(root: &'a Value, close: &Value) -> Result<&'a Value, String> {
    require(
        CLOSE_HEAD_FIELDS
            .iter()
            .all(|field| close[*field].is_null()),
        "no-resource legacy close contains modern finalization head fields",
    )?;
    let context = &root["resourceContext"];
    require(
        complete_context(context)
            && super::VERSIONED_CONTEXT_FIELDS
                .iter()
                .all(|field| concrete_context(&context[*field])),
        "no-resource legacy finalization context is incomplete",
    )?;
    require(
        root["schemaVersion"].as_u64() == Some(1)
            && root["before"]
                == json!({"branch":"present", "pullRequest":"unmerged", "worktree":"clean"})
            && root["after"] == root["before"]
            && root["result"] == terminal_result("blocked", &["unmerged_pull_request"])
            && root["pullRequest"].is_object()
            && root["pullRequest"]["mergeCommit"].is_null(),
        "no-resource legacy root must preserve its blocked unmerged observation",
    )?;
    Ok(context)
}

fn terminal_result(disposition: &str, failures: &[&str]) -> Value {
    json!({"disposition":disposition, "failureCodes":failures, "unknownCodes":[]})
}

fn read_transitions(
    subject: &TerminalSubject<'_>,
    paths: Vec<String>,
    root_path: &str,
    root: &Value,
    context: Option<&Value>,
) -> Result<Transitions, String> {
    let mut transitions = BTreeMap::new();
    for path in paths {
        let envelope = read_promotion_json(subject.root, &path)?;
        let sequence = envelope["sequence"]
            .as_u64()
            .filter(|value| *value > 0)
            .ok_or("finalization transition sequence is invalid")?;
        require(
            !transitions.contains_key(&sequence),
            "finalization chain is ambiguous",
        )?;
        require(
            matching_version(&path, root_path.trim_end_matches(".json"), &envelope)?,
            "finalization chain digest or filename mismatch",
        )?;
        let receipt = &envelope["receipt"];
        require(
            receipt.is_object(),
            "finalization transition receipt is missing",
        )?;
        receipt_identity(
            subject,
            receipt,
            context,
            context.map(|_| &root["worktree"]["worktreeId"]),
        )?;
        transitions.insert(sequence, Transition { path, envelope });
    }
    Ok(transitions)
}

fn ordered_pair<'a>(
    transitions: &'a Transitions,
    error: &str,
) -> Result<[&'a Transition; 2], String> {
    match (transitions.len(), transitions.get(&1), transitions.get(&2)) {
        (2, Some(one), Some(two)) => Ok([one, two]),
        _ => Err(error.into()),
    }
}

fn legacy_chain(root: &Value, transitions: &Transitions, close: &Value) -> Result<(), String> {
    let [one, two] = ordered_pair(
        transitions,
        "legacy finalization requires unique sequences 1 and 2",
    )?;
    let mut revisions = [None; 3];
    for (index, receipt) in [root, one.receipt(), two.receipt()].into_iter().enumerate() {
        let revision = &receipt["pullRequest"]["headRevision"];
        require(
            receipt["schemaVersion"].as_u64() == Some(1)
                && revision
                    .as_str()
                    .is_some_and(|revision| is_lower_hex(revision, &[40, 64]))
                && receipt["branch"]["headRevision"] == *revision
                && receipt["worktree"]["headRevision"] == *revision,
            "legacy finalization receipt schema or head revision mismatch",
        )?;
        revisions[index] = revision.as_str();
    }
    require(
        revisions[1] == revisions[2],
        "legacy cleanup source revision mismatch",
    )?;
    let mut previous = &root["after"];
    for (transition, disposition, branch, worktree) in [
        (one, "retained", "present", "clean"),
        (two, "deleted", "deleted", "removed"),
    ] {
        let receipt = transition.receipt();
        require(
            transition.envelope["schemaVersion"].as_u64() == Some(1)
                && nonblank(&transition.envelope["transitionId"])
                && receipt["before"] == *previous
                && receipt["after"]
                    == json!({"branch":branch,"pullRequest":"merged","worktree":worktree})
                && receipt["result"] == terminal_result(disposition, &[]),
            "legacy finalization transition state or result mismatch",
        )?;
        previous = &receipt["after"];
    }
    require(
        references(&close["structuredDecision"]["evidenceRefs"], &two.path),
        "legacy close must reference the exact terminal finalization envelope",
    )
}

fn state_is(state: &Value, pr: &str, branch: &str, worktree: &str) -> bool {
    state["pullRequest"] == pr && state["branch"] == branch && state["worktree"] == worktree
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_none_or(|value| value != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    }
}

fn direct_terminal(root: &Value, close: &Value, path: &str) -> Result<(), String> {
    let result = &root["result"];
    let before = &root["before"];
    let after = &root["after"];
    let merge = &root["pullRequest"]["mergeCommit"];
    require(
        result.is_object(),
        "direct terminal finalization result is missing",
    )?;
    match result["disposition"].as_str() {
        Some("deleted") => {
            require(
                state_is(before, "merged", "present", "clean"),
                "direct terminal finalization before-state is incomplete",
            )?;
            require(
                state_is(after, "merged", "deleted", "removed"),
                "direct terminal finalization after-state is incomplete",
            )?;
            require(
                nonempty(merge),
                "direct terminal finalization merge commit is missing",
            )
        }
        Some("abandoned") => {
            require(
                result["failureCodes"] == json!(["unmerged_pull_request"])
                    && result["unknownCodes"] == json!([]),
                "abandoned terminal finalization failure binding is incomplete",
            )?;
            require(
                state_is(before, "unmerged", "present", "clean"),
                "abandoned terminal finalization before-state is incomplete",
            )?;
            require(
                state_is(after, "unmerged", "deleted", "removed"),
                "abandoned terminal finalization after-state is incomplete",
            )?;
            require(
                !truthy(merge),
                "abandoned terminal finalization cannot claim a merge commit",
            )
        }
        Some("retained") => {
            let stop = "direct terminal finalization must be deleted or abandoned, or retained with a close that cites the exact head by digest";
            require(
                result["failureCodes"] == json!([])
                    && result["unknownCodes"] == json!([])
                    && matches!(before["worktree"].as_str(), Some("clean" | "dirty"))
                    && before["pullRequest"] == "merged"
                    && before["branch"] == "present"
                    && after["pullRequest"] == "merged"
                    && after["branch"] == "present"
                    && after["worktree"] == before["worktree"]
                    && nonempty(merge),
                stop,
            )?;
            let structured = &close["structuredDecision"];
            let citation = format!("{path}@{}", canonical_digest(root)?);
            require(
                matches!(
                    structured["decision"].as_str(),
                    Some("approved" | "confirmed")
                ) && references(&structured["evidenceRefs"], &citation),
                stop,
            )
        }
        _ => Err("direct terminal finalization must be deleted or abandoned".into()),
    }
}

fn close_matches(close: &Value, sequence: u64, path: &str, digest: &str) -> bool {
    legacy_sequence(&close["resourceFinalizationSequence"], sequence)
        && close["resourceFinalizationHeadPath"] == path
        && close["resourceFinalizationHeadDigest"] == digest
}

enum TerminalHead<'a> {
    Root,
    Transition(u64, &'a Transition),
    ReconciledRoot,
}

fn choose_terminal_head<'a>(
    root: &Value,
    root_path: &str,
    close: &Value,
    transitions: &'a Transitions,
) -> Result<TerminalHead<'a>, String> {
    if transitions.is_empty() {
        direct_terminal(root, close, root_path)?;
        return Ok(TerminalHead::Root);
    }
    if let Some(one) = transitions.get(&1).filter(|_| transitions.len() == 1)
        && root["result"]["disposition"] == "retained"
        && root["before"]["pullRequest"] == "merged"
        && root["after"]["pullRequest"] == "merged"
    {
        let root_digest = canonical_digest(root)?;
        let receipt = one.receipt();
        require(
            one.envelope["predecessorReceiptDigest"] == root_digest,
            "post-close reconciliation predecessor digest mismatch",
        )?;
        require(
            receipt["before"] == root["after"],
            "post-close reconciliation before-state mismatch",
        )?;
        require(
            receipt["result"]["disposition"] == "deleted",
            "post-close reconciliation must be deleted",
        )?;
        require(
            state_is(&receipt["after"], "merged", "deleted", "removed"),
            "post-close reconciliation cleanup state is incomplete",
        )?;
        if close_matches(close, 0, root_path, &root_digest) {
            return Ok(TerminalHead::ReconciledRoot);
        }
        require(
            close_matches(close, 1, &one.path, &canonical_digest(receipt)?),
            "sequence-1 close finalization head binding mismatch",
        )?;
        return Ok(TerminalHead::Transition(1, one));
    }
    let [one, two] = ordered_pair(
        transitions,
        "finalization chain must have unique sequences 1 and 2",
    )?;
    let mut previous_digest = canonical_digest(root)?;
    let mut merge_commit = None;
    for transition in [one, two] {
        require(
            transition.envelope["predecessorReceiptDigest"] == previous_digest,
            "finalization predecessor digest mismatch",
        )?;
        let receipt = transition.receipt();
        let current = receipt["pullRequest"]["mergeCommit"]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or("finalization merge commit is missing")?;
        require(
            merge_commit.is_none_or(|merge| merge == current),
            "finalization merge identity mismatch",
        )?;
        merge_commit = Some(current);
        previous_digest = canonical_digest(receipt)?;
    }
    require(
        two.receipt()["result"]["disposition"] == "deleted",
        "sequence-2 finalization is not deleted",
    )?;
    Ok(TerminalHead::Transition(2, two))
}

fn require_empty_close_head(close: &Value, kind: &str) -> Result<(), String> {
    for field in CLOSE_HEAD_FIELDS {
        require(
            close[field].is_null(),
            &format!("{kind} close contains {field}"),
        )?;
    }
    Ok(())
}

pub(super) fn validate(
    subject: &TerminalSubject<'_>,
    contract: &Value,
    close: &Value,
    handoff: Option<&Value>,
    superseded: bool,
) -> Result<Option<String>, String> {
    let root_path = subject.decision_path("finalize");
    let root_present = subject.is_present(&root_path);
    let paths = subject.versions("finalize")?;
    if superseded {
        require(
            !root_present,
            "superseded close must not contain a terminal finalization receipt",
        )?;
        require(
            paths.is_empty(),
            "superseded close must not contain finalization transitions",
        )?;
        require_empty_close_head(close, "superseded")?;
        return Ok(None);
    }

    let no_resource = contract["resourceContext"].is_null() && handoff.is_none();
    if no_resource && !root_present && paths.is_empty() {
        require_empty_close_head(close, "no-resource")?;
        return Ok(None);
    }
    let root = read_promotion_json(subject.root, &root_path)?;
    let context = if no_resource {
        Some(legacy_context(&root, close)?)
    } else {
        handoff
    };
    receipt_identity(subject, &root, context, None)?;
    let transitions = read_transitions(subject, paths, &root_path, &root, context)?;
    if no_resource {
        legacy_chain(&root, &transitions, close)?;
    }
    let terminal = choose_terminal_head(&root, &root_path, close, &transitions)?;
    if handoff.is_some() {
        require(
            close["resourceFinalizationSequence"].as_i64().is_some()
                || close["resourceFinalizationSequence"].as_u64().is_some(),
            "close finalization sequence is invalid",
        )?;
    }
    if no_resource {
        require_empty_close_head(close, "no-resource")?;
        return Ok(None);
    }
    let (sequence, path, receipt, error) = match terminal {
        TerminalHead::Root => (
            0,
            root_path.as_str(),
            &root,
            "close finalization head binding mismatch",
        ),
        TerminalHead::ReconciledRoot => (
            0,
            root_path.as_str(),
            &root,
            "close must remain bound to the retained root during reconciliation",
        ),
        TerminalHead::Transition(sequence, transition) => (
            sequence,
            transition.path.as_str(),
            transition.receipt(),
            "close finalization head binding mismatch",
        ),
    };
    require(
        close_matches(close, sequence, path, &canonical_digest(receipt)?),
        error,
    )?;
    Ok(Some(path.into()))
}
