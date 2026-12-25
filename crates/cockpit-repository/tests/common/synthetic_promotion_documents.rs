use cockpit_core::Digest;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::PathBuf};

pub const WORK_ITEM: &str = "WI-990110-synthetic-document-promotion";
const PLANNING_BODY: &str = "\n# Contract-language fixture\n\nThis pre-archive planning sentence must remain byte-for-byte unchanged.\n";

pub struct PromotionDocumentFixture {
    pub files: BTreeMap<PathBuf, String>,
    pub expected_documents: BTreeMap<PathBuf, String>,
    pub write_report: Value,
}

fn formatted(value: &Value) -> String {
    format!("{}\n", serde_json::to_string_pretty(value).unwrap())
}

fn canonical_digest(value: &Value) -> String {
    cockpit_protocol::digest_json(value).unwrap().to_string()
}

pub fn fixture() -> PromotionDocumentFixture {
    let repository = Digest::sha256_bytes(b"synthetic promotion repository");
    let snapshot = Digest::sha256_bytes(b"synthetic promotion snapshot");
    let runtime = Digest::sha256_bytes(b"synthetic promotion runtime");
    let base_revision = "1".repeat(40);
    let head_revision = "2".repeat(40);
    let url = "https://example.invalid/pull/990110";
    let context = json!({
        "baseBranch": "fixture-baseline", "baseRemote": "origin",
        "branch": "fixture/promotion", "provider": "github",
        "pullRequest": url, "worktree": "/tmp/fixture-document-promotion",
    });
    let contract = formatted(&json!({
        "createdAt": "2000-02-02T00:00:00Z", "baseRevision": base_revision,
        "repositoryId": repository, "resourceContext": context,
        "state": "implementation_active", "workItemId": WORK_ITEM,
    }));
    let contract_digest = Digest::sha256_bytes(contract.as_bytes());
    let archive = format!(".ai/work-items/archive/{WORK_ITEM}.contract.json");
    let manifest = format!(".ai/work-items/archive/{WORK_ITEM}.archive.json");
    let verification = format!(".ai/evidence/{WORK_ITEM}.verification.json");
    let close = format!(".ai/decisions/{WORK_ITEM}.close.json");
    let mut files = BTreeMap::from([
        (PathBuf::from(&archive), contract),
        (
            PathBuf::from(".ai/project.json"),
            formatted(&json!({"repositoryId": repository})),
        ),
        (
            PathBuf::from(manifest),
            formatted(&json!({
                "createdAt": "2000-02-01T00:00:00Z", "protocolVersion": 1,
                "state": "archived", "workItemId": WORK_ITEM,
                "files": {"contractDigest": contract_digest, "contractPath": archive},
            })),
        ),
        (
            PathBuf::from(&verification),
            formatted(&json!({
                "evidenceSchemaVersion": 2, "passed": true,
                "receipt": {"passed": true, "repositoryId": repository, "workItemId": WORK_ITEM},
                "repositoryId": repository, "repositorySnapshotDigest": snapshot,
                "workItemId": WORK_ITEM,
            })),
        ),
    ]);
    let open = json!({"branch": "present", "pullRequest": "open", "worktree": "clean"});
    let merged = json!({"branch": "present", "pullRequest": "merged", "worktree": "clean"});
    let deleted = json!({"branch": "deleted", "pullRequest": "merged", "worktree": "removed"});
    let mut receipt = json!({
        "before": open, "after": open, "contractDigest": contract_digest, "provider": "github",
        "pullRequest": {
            "baseBranch": "fixture-baseline", "baseRemote": "origin", "baseRevision": base_revision,
            "headRevision": head_revision, "mergeCommit": null, "number": 990110, "url": url,
        },
        "repositoryId": repository, "resourceContext": context,
        "result": {"disposition": "blocked", "failureCodes": [], "unknownCodes": []},
        "runtimeDigest": runtime, "runtimeVersion": "9.9.9", "schemaVersion": 1,
        "workItemId": WORK_ITEM,
    });
    let stem = format!(".ai/decisions/{WORK_ITEM}.finalize");
    files.insert(PathBuf::from(format!("{stem}.json")), formatted(&receipt));
    let mut predecessor = canonical_digest(&receipt);
    let mut head = String::new();
    receipt["pullRequest"]["mergeCommit"] = json!("3".repeat(40));
    for (sequence, transition, disposition, after) in [
        (1, "merge-observed", "retained", merged.clone()),
        (2, "cleanup-deleted", "deleted", deleted),
    ] {
        receipt["before"] = merged.clone();
        receipt["after"] = after;
        receipt["result"]["disposition"] = json!(disposition);
        let envelope = json!({
            "schemaVersion": 1, "sequence": sequence, "transitionId": transition,
            "predecessorReceiptDigest": predecessor, "receipt": receipt,
        });
        let digest = canonical_digest(&envelope);
        head = format!("{stem}.{}.json", digest.strip_prefix("sha256:").unwrap());
        files.insert(PathBuf::from(&head), formatted(&envelope));
        predecessor = canonical_digest(&receipt);
    }
    files.insert(
        PathBuf::from(&close),
        formatted(&json!({
            "decisionState": "confirmed", "state": "closed", "humanDecision": "approved",
            "finalReport": {"bindings": {
                "evidenceRefs": [verification], "repositoryId": repository, "workItemId": WORK_ITEM,
            }},
            "repositoryId": repository, "workItemId": WORK_ITEM,
            "resourceFinalizationHeadDigest": predecessor, "resourceFinalizationHeadPath": head,
            "resourceFinalizationSequence": 2,
            "structuredDecision": {
                "actor": "human:synthetic-owner", "authoritySource": "fixture",
                "decidedAt": "2000-02-01T00:00:00Z", "decision": "approved",
                "evidenceRefs": [verification, head], "reason": "synthetic close",
            },
        })),
    );

    let mut expected_documents = BTreeMap::new();
    let mut changed_paths = Vec::new();
    for (suffix, title, before_status, status, label) in [
        (
            "",
            "fixture",
            "In progress → Implemented after verified close",
            "Implemented",
            "terminal lifecycle",
        ),
        (
            ".zh-CN",
            "fixture zh",
            "进行中 → 验证关闭后已实现",
            "已实现",
            "终态 lifecycle",
        ),
        (
            ".ja",
            "fixture ja",
            "In progress → Implemented after verified close",
            "Implemented",
            "terminal lifecycle",
        ),
    ] {
        let filename = format!("{WORK_ITEM}{suffix}.md");
        let work_document = format!("docs/work-items/{filename}");
        let parity = format!("docs/reference/reference-parity{suffix}.md");
        changed_paths.extend([work_document.clone(), parity.clone()]);
        let frontmatter =
            format!("---\nauthor: fixture\ntitle: {title}\nworkItemId: {WORK_ITEM}\n");
        let verifier = format!("lastVerifiedBy: {WORK_ITEM}\n");
        files.insert(PathBuf::from(&work_document), format!(
            "{frontmatter}status: in_progress\n{verifier}authority: canonical\n---\n{PLANNING_BODY}"
        ));
        expected_documents.insert(PathBuf::from(&work_document), format!(
            "{frontmatter}status: implemented\n{verifier}terminalArchive: {archive}\nterminalVerification: {verification}\nterminalFinalization: {head}\nterminalDecision: {close}\nauthority: canonical\n---\n{PLANNING_BODY}"
        ));
        let link = format!("[Work Item](../work-items/{filename})");
        let row = format!("| WI-990110 — {title} |");
        files.insert(
            PathBuf::from(&parity),
            format!("{row} {before_status} | {link}; future lifecycle paths. |\n"),
        );
        expected_documents.insert(PathBuf::from(parity), format!(
            "{row} {status} | {link}; {label}: archive `{archive}`; verification `{verification}`; finalization `{head}`; close `{close}`. |\n"
        ));
    }

    PromotionDocumentFixture {
        files,
        expected_documents,
        write_report: json!({
            "changedPaths": changed_paths, "mode": "write", "state": "promoted",
            "terminalEvidence": {"archive": archive, "close": close, "finalization": head, "verification": verification},
            "workItemId": WORK_ITEM,
        }),
    }
}
