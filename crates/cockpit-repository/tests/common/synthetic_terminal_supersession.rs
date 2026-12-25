use cockpit_core::Digest;
use serde_json::{Map, Value, json};
use std::{fs, path::Path};

pub const REPOSITORY_ID: &str =
    "sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
pub const SUCCESSOR_VERIFICATION: &str =
    ".ai/evidence/WI-990105-synthetic-terminal-successor.verification.json";
const PREDECESSOR: &str = "WI-990104-synthetic-terminal-predecessor";
const SUCCESSOR: &str = "WI-990105-synthetic-terminal-successor";
const VERIFIER: &str = "WI-990106-synthetic-terminal-verifier";

fn write(root: &Path, relative: &str, bytes: &[u8]) -> Digest {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
    Digest::sha256_bytes(bytes)
}

fn record(root: &Path, relative: &str, body: &Value) -> Digest {
    write(root, relative, &serde_json::to_vec_pretty(body).unwrap())
}

fn digest(body: &Value) -> Digest {
    cockpit_protocol::digest_json(body).unwrap()
}

fn archived_file(files: &mut Map<String, Value>, label: &str, path: String, raw: Digest) {
    files.insert(format!("{label}Path"), json!(path));
    files.insert(format!("{label}Digest"), json!(raw));
}

pub fn populate(root: &Path) {
    record(
        root,
        ".ai/project.json",
        &json!({"repositoryId": REPOSITORY_ID}),
    );
    let predecessor_prefix = format!(".ai/work-items/archive/{PREDECESSOR}");
    let predecessor_archive = format!("{predecessor_prefix}.archive.json");
    let successor_prefix = format!(".ai/work-items/archive/{SUCCESSOR}");
    let successor_close = format!(".ai/decisions/{SUCCESSOR}.close.json");
    let mut predecessor_files = Map::new();
    let mut recovery = json!({
        "schemaVersion": 1, "workItemId": PREDECESSOR, "repositoryId": REPOSITORY_ID,
        "decision": "supersede", "predecessorWorkItemId": PREDECESSOR,
        "successorWorkItemId": SUCCESSOR, "reason": "synthetic terminal fixture",
        "evidenceRefs": [predecessor_archive, successor_close, SUCCESSOR_VERIFICATION]
    });
    for (label, key, body) in [
        (
            "contract",
            "predecessorContractDigest",
            json!({
                "workItemId": PREDECESSOR, "repositoryId": REPOSITORY_ID,
                "scope": ["crates/example/src/lib.rs"]
            }),
        ),
        (
            "summary",
            "predecessorSummaryDigest",
            json!({"workItemId": PREDECESSOR}),
        ),
        (
            "outcome",
            "predecessorOutcomeDigest",
            json!({"workItemId": PREDECESSOR, "state": "recovered"}),
        ),
    ] {
        let path = format!("{predecessor_prefix}.{label}.json");
        let raw = record(root, &path, &body);
        archived_file(&mut predecessor_files, label, path, raw);
        recovery[key] = json!(digest(&body));
    }
    let events = format!("{predecessor_prefix}.events.jsonl");
    let raw = write(
        root,
        &events,
        format!("{}\n", json!({"workItemId": PREDECESSOR})).as_bytes(),
    );
    recovery["predecessorEventsDigest"] = json!(raw);
    archived_file(&mut predecessor_files, "events", events, raw);
    recovery["predecessorArchiveManifestDigest"] = json!(record(
        root,
        &predecessor_archive,
        &json!({"state": "archived", "workItemId": PREDECESSOR, "files": predecessor_files}),
    ));
    let recovery_digest = digest(&recovery).to_string();
    let recovery_path = format!(
        ".ai/decisions/{PREDECESSOR}.recovery.{}.json",
        recovery_digest.strip_prefix("sha256:").unwrap()
    );
    record(root, &recovery_path, &recovery);
    record(
        root,
        &format!(".ai/decisions/{PREDECESSOR}.close.json"),
        &json!({
            "workItemId": PREDECESSOR, "repositoryId": REPOSITORY_ID, "state": "closed",
            "decisionState": "confirmed", "humanDecision": "approved"
        }),
    );

    let contract = json!({
        "baseRevision": "1111111111111111111111111111111111111111",
        "predecessorWorkItemId": PREDECESSOR, "recoveryDecisionPath": recovery_path,
        "repositoryId": REPOSITORY_ID, "workItemId": SUCCESSOR
    });
    let contract_digest = digest(&contract);
    let snapshot = Digest::sha256_bytes(b"synthetic terminal repository snapshot");
    let mut successor_files = Map::new();
    for (label, body) in [
        ("contract", contract),
        (
            "summary",
            json!({
                "workItemId": SUCCESSOR, "repositoryId": REPOSITORY_ID,
                "checkpointContractDigest": contract_digest, "preflightContractDigest": contract_digest,
                "checkpointRepositorySnapshotDigest": snapshot, "preflightRepositorySnapshotDigest": snapshot
            }),
        ),
        (
            "outcome",
            json!({"workItemId": SUCCESSOR, "state": "finish_ready"}),
        ),
    ] {
        let path = format!("{successor_prefix}.{label}.json");
        let raw = record(root, &path, &body);
        archived_file(&mut successor_files, label, path, raw);
    }
    record(
        root,
        &format!("{successor_prefix}.archive.json"),
        &json!({
            "state": "archived", "workItemId": SUCCESSOR, "files": successor_files
        }),
    );
    let receipt = json!({
        "passed": true, "repositoryId": REPOSITORY_ID, "workItemId": SUCCESSOR,
        "planReceipt": {"passed": true, "repositoryId": REPOSITORY_ID,
            "workItemId": SUCCESSOR, "repositorySnapshotDigest": snapshot}
    });
    record(
        root,
        SUCCESSOR_VERIFICATION,
        &json!({
            "passed": true, "repositoryId": REPOSITORY_ID, "workItemId": SUCCESSOR,
            "contractDigest": contract_digest, "repositorySnapshotDigest": snapshot,
            "receiptDigest": digest(&receipt), "receipt": receipt
        }),
    );
    let final_report = json!({
        "status": "verified", "humanStatusColor": "green",
        "bindings": {"workItemId": SUCCESSOR, "repositoryId": REPOSITORY_ID,
            "repositorySnapshotDigest": snapshot, "evidenceRefs": [SUCCESSOR_VERIFICATION]}
    });
    record(
        root,
        &successor_close,
        &json!({
            "workItemId": SUCCESSOR, "repositoryId": REPOSITORY_ID, "state": "closed",
            "decisionState": "confirmed", "humanDecision": "approved",
            "finalReportDigest": digest(&final_report), "finalReport": final_report,
            "structuredDecision": {"decision": "approved", "actor": "synthetic-human",
                "authoritySource": "synthetic-policy", "decidedAt": "2000-01-01T00:00:00Z",
                "reason": "synthetic terminal fixture", "evidenceRefs": [SUCCESSOR_VERIFICATION]}
        }),
    );
    record(
        root,
        &format!(".ai/work-items/archive/{VERIFIER}.contract.json"),
        &json!({
            "workItemId": VERIFIER, "repositoryId": REPOSITORY_ID
        }),
    );
    for (suffix, status) in [
        ("", "In progress → Implemented after verified close"),
        (".ja", "In progress → verified close 後 Implemented"),
        (".zh-CN", "进行中 → 验证关闭后已实现"),
    ] {
        write(root, &format!("docs/work-items/{PREDECESSOR}{suffix}.md"), format!(
            "---\nauthor: fixture\ntitle: fixture\ndescription: fixture\naudience:\n  - reviewer\nstatus: implemented\nauthority: canonical\nlastVerifiedBy: {VERIFIER}\nworkItemId: {PREDECESSOR}\n---\n\n"
        ).as_bytes());
        write(root, &format!("docs/reference/reference-parity{suffix}.md"), format!(
            "| {PREDECESSOR} — fixture | {status} | `.ai/decisions/{PREDECESSOR}.recovery.json` |\n"
        ).as_bytes());
    }
}
