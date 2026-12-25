use crate::synthetic_promotion_documents::{WORK_ITEM, fixture};
use cockpit_core::Digest;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    NullResourceContext,
    AbsentResourceContext,
    ForeignRootRepository,
    ForeignMergeWorkItem,
    ForeignCleanupContract,
    ForeignMergeProvider,
    ForeignCleanupWorktree,
    RootDeleted,
    MergeBlocked,
    CleanupRetained,
    MergeBeforeAlreadyMerged,
    MissingCloseReference,
    MissingRoot,
    MissingMerge,
    WrongPredecessor,
    WrongSequence,
    BooleanSequence,
    DuplicateSequence,
    BooleanSchema,
    MissingTransitionId,
    UnconfirmedClose,
    RootAlreadyMerged,
    RootUnknown,
    MissingCleanup,
    RevisionMismatch(usize, &'static str),
    ReceiptSchema(usize, Option<bool>),
    UnsupportedReceiptSchema(usize),
    ChangedCleanupHead,
    RootHeadAdvances,
}

impl Case {
    pub fn accepts(self) -> bool {
        matches!(
            self,
            Self::NullResourceContext | Self::AbsentResourceContext | Self::RootHeadAdvances
        )
    }
}

pub fn cases() -> Vec<Case> {
    use Case::*;
    let mut cases = vec![
        NullResourceContext,
        AbsentResourceContext,
        ForeignRootRepository,
        ForeignMergeWorkItem,
        ForeignCleanupContract,
        ForeignMergeProvider,
        ForeignCleanupWorktree,
        RootDeleted,
        MergeBlocked,
        CleanupRetained,
        MergeBeforeAlreadyMerged,
        MissingCloseReference,
        MissingRoot,
        MissingMerge,
        WrongPredecessor,
        WrongSequence,
        BooleanSequence,
        DuplicateSequence,
        BooleanSchema,
        MissingTransitionId,
        UnconfirmedClose,
        RootAlreadyMerged,
        RootUnknown,
        MissingCleanup,
    ];
    for stage in 0..3 {
        cases.extend(
            ["pullRequest", "branch", "worktree"].map(|field| RevisionMismatch(stage, field)),
        );
        cases.extend([
            ReceiptSchema(stage, None),
            ReceiptSchema(stage, Some(true)),
            UnsupportedReceiptSchema(stage),
        ]);
    }
    cases.extend([ChangedCleanupHead, RootHeadAdvances]);
    cases
}

fn digest(value: &Value) -> Digest {
    cockpit_protocol::digest_json(value).unwrap()
}

fn document(value: &Value) -> String {
    format!("{}\n", serde_json::to_string_pretty(value).unwrap())
}

fn transition_path(stem: &str, envelope: &Value) -> PathBuf {
    let digest = digest(envelope).to_string();
    PathBuf::from(format!(
        "{stem}.{}.json",
        digest.strip_prefix("sha256:").unwrap()
    ))
}

pub fn materialize(case: Case) -> (BTreeMap<PathBuf, String>, Value) {
    use Case::*;
    let seed = fixture();
    let mut files = seed.files;
    for path in seed.expected_documents.keys() {
        assert!(files.remove(path).is_some());
    }
    let evidence = &seed.write_report["terminalEvidence"];
    let contract_path = PathBuf::from(evidence["archive"].as_str().unwrap());
    let archive_path = PathBuf::from(format!(".ai/work-items/archive/{WORK_ITEM}.archive.json"));
    let verification = evidence["verification"].as_str().unwrap();
    let close_path = evidence["close"].as_str().unwrap();
    let stem = format!(".ai/decisions/{WORK_ITEM}.finalize");
    let root_path = PathBuf::from(format!("{stem}.json"));
    let mut contract: Value = serde_json::from_str(&files[&contract_path]).unwrap();
    let mut archive: Value = serde_json::from_str(&files[&archive_path]).unwrap();
    let mut close: Value = serde_json::from_str(&files[&PathBuf::from(close_path)]).unwrap();
    let mut root: Value = serde_json::from_str(&files[&root_path]).unwrap();
    let mut merged: Value = Value::Null;
    let mut cleanup: Value = Value::Null;
    files.retain(|path, raw| {
        if !path.to_string_lossy().starts_with(&format!("{stem}.")) || path == &root_path {
            return true;
        }
        let transition: Value = serde_json::from_str(raw).unwrap();
        match transition["sequence"].as_u64().unwrap() {
            1 => merged = transition["receipt"].clone(),
            2 => cleanup = transition["receipt"].clone(),
            _ => unreachable!("only two synthetic transitions"),
        }
        false
    });

    if case == AbsentResourceContext {
        contract.as_object_mut().unwrap().remove("resourceContext");
    } else {
        contract["resourceContext"] = Value::Null;
    }
    let contract_bytes = document(&contract);
    let contract_digest = Digest::sha256_bytes(contract_bytes.as_bytes());
    archive["files"]["contractDigest"] = json!(contract_digest);
    files.insert(contract_path.clone(), contract_bytes);
    files.insert(archive_path, document(&archive));
    let context = &root["resourceContext"];
    let branch =
        json!({"name": context["branch"], "remote": "origin", "headRevision": "2".repeat(40)});
    let worktree = json!({
        "branch": context["branch"], "path": context["worktree"],
        "worktreeId": "synthetic-legacy-worktree", "headRevision": "2".repeat(40),
    });
    for receipt in [&mut root, &mut merged, &mut cleanup] {
        receipt["contractDigest"] = json!(contract_digest);
        receipt["branch"] = branch.clone();
        receipt["worktree"] = worktree.clone();
    }
    root["before"]["pullRequest"] = json!("unmerged");
    root["after"]["pullRequest"] = json!("unmerged");
    root["result"]["failureCodes"] = json!(["unmerged_pull_request"]);
    merged["before"]["pullRequest"] = json!("unmerged");

    let mut receipts = [root, merged, cleanup];
    match case {
        ForeignRootRepository => {
            receipts[0]["repositoryId"] = json!("synthetic-foreign-repository")
        }
        ForeignMergeWorkItem => receipts[1]["workItemId"] = json!("WI-990116-synthetic-foreign"),
        ForeignCleanupContract => {
            receipts[2]["contractDigest"] =
                json!(Digest::sha256_bytes(b"synthetic foreign contract"));
        }
        ForeignMergeProvider => {
            receipts[1]["resourceContext"] = json!({"provider": "synthetic-foreign"})
        }
        ForeignCleanupWorktree => {
            receipts[2]["worktree"] = json!({"worktreeId": "synthetic-foreign"})
        }
        RootDeleted => {
            receipts[0]["result"]["disposition"] = json!("deleted");
            receipts[0]["result"]["failureCodes"] = json!([]);
        }
        MergeBlocked => receipts[1]["result"]["disposition"] = json!("blocked"),
        CleanupRetained => {
            receipts[2]["after"]["branch"] = json!("present");
            receipts[2]["after"]["worktree"] = json!("clean");
        }
        MergeBeforeAlreadyMerged => receipts[1]["before"]["pullRequest"] = json!("merged"),
        RootAlreadyMerged => receipts[0]["pullRequest"]["mergeCommit"] = json!("3".repeat(40)),
        RootUnknown => receipts[0]["result"]["unknownCodes"] = json!(["unknown"]),
        RevisionMismatch(stage, field) => {
            receipts[stage][field]["headRevision"] = json!("4".repeat(40))
        }
        ReceiptSchema(stage, None) => {
            receipts[stage]
                .as_object_mut()
                .unwrap()
                .remove("schemaVersion");
        }
        ReceiptSchema(stage, Some(value)) => receipts[stage]["schemaVersion"] = json!(value),
        UnsupportedReceiptSchema(stage) => receipts[stage]["schemaVersion"] = json!(999),
        RootHeadAdvances | ChangedCleanupHead => {
            let stage = if case == RootHeadAdvances { 0 } else { 2 };
            for field in ["branch", "worktree", "pullRequest"] {
                receipts[stage][field]["headRevision"] = json!("4".repeat(40));
            }
        }
        _ => {}
    }

    let [root, merged, cleanup] = receipts;
    let mut first = json!({
        "schemaVersion": 1, "sequence": 1, "transitionId": "synthetic-merge",
        "predecessorReceiptDigest": digest(&root), "receipt": merged,
    });
    let mut second = json!({
        "schemaVersion": 1, "sequence": 2, "transitionId": "synthetic-cleanup",
        "predecessorReceiptDigest": digest(&merged), "receipt": cleanup,
    });
    match case {
        WrongPredecessor => {
            second["predecessorReceiptDigest"] =
                json!(Digest::sha256_bytes(b"synthetic off-chain transition"))
        }
        WrongSequence => second["sequence"] = json!(3),
        BooleanSequence => first["sequence"] = json!(true),
        BooleanSchema => first["schemaVersion"] = json!(true),
        MissingTransitionId => {
            second.as_object_mut().unwrap().remove("transitionId");
        }
        _ => {}
    }
    if case == DuplicateSequence {
        let mut duplicate = first.clone();
        duplicate["transitionId"] = json!("synthetic-duplicate");
        files.insert(transition_path(&stem, &duplicate), document(&duplicate));
    }
    let second_path = transition_path(&stem, &second);
    for (path, value, absent) in [
        (root_path.clone(), &root, MissingRoot),
        (transition_path(&stem, &first), &first, MissingMerge),
        (second_path.clone(), &second, MissingCleanup),
    ] {
        if case != absent {
            files.insert(path, document(value));
        } else {
            files.remove(&path);
        }
    }
    for key in [
        "resourceFinalizationHeadDigest",
        "resourceFinalizationHeadPath",
        "resourceFinalizationSequence",
    ] {
        close.as_object_mut().unwrap().remove(key);
    }
    close["structuredDecision"]["evidenceRefs"] = if case == MissingCloseReference {
        json!([verification])
    } else {
        json!([verification, second_path])
    };
    if case == UnconfirmedClose {
        close["decisionState"] = json!("pending");
    }
    let expected = json!({
        "workItemId": WORK_ITEM, "repositoryId": close["repositoryId"],
        "archivePath": contract_path, "evidencePath": verification,
        "finalizationPath": null, "closePath": close_path, "recoveryPath": null,
    });
    files.insert(PathBuf::from(close_path), document(&close));
    (files, expected)
}
