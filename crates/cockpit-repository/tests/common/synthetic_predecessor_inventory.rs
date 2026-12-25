use cockpit_core::Digest;
use serde_json::{Map, Value, json};
use std::{fs, path::Path};

pub const PREDECESSOR: &str = "WI-990111-synthetic-inventory-predecessor-v9-9-9";
const SUCCESSOR: &str = "WI-990112-synthetic-inventory-successor-v9-9-9";
const CONTINUATION: &str = "WI-990113-synthetic-continuation";
const FOREIGN: &str = "WI-990114-synthetic-foreign";
const VERIFIER: &str = "WI-990115-synthetic-independent-verifier";
const RECORDED_AT: &str = "2000-01-02T00:00:00Z";
const VERSION: &str = "9.9.9";
const LANGUAGES: [&str; 3] = ["", ".zh-CN", ".ja"];
const LEDGER_HEADER: &str = "| Work Item | Status | Evidence |\n| --- | --- | --- |\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Context {
    WrongReportDigest,
    RejectedDecision,
    FailedVerification,
    MismatchedVerificationSnapshot,
    DifferentSuccessorSnapshot,
    ForeignRetirementRepository,
    ForeignRetirementItem,
    WrongRetirementManifestDigest,
    VerifiedRetirementClaim,
    ForeignPredecessorContract,
    WrongRecoverySummaryPath,
    WrongOutcomeDigest,
    CompetingClose,
}

impl Context {
    fn is_retirement(self) -> bool {
        matches!(
            self,
            Self::ForeignRetirementRepository
                | Self::ForeignRetirementItem
                | Self::WrongRetirementManifestDigest
                | Self::VerifiedRetirementClaim
                | Self::ForeignPredecessorContract
                | Self::WrongRecoverySummaryPath
                | Self::WrongOutcomeDigest
                | Self::CompetingClose
        )
    }
}

pub const CASES: [Context; 13] = [
    Context::WrongReportDigest,
    Context::RejectedDecision,
    Context::FailedVerification,
    Context::MismatchedVerificationSnapshot,
    Context::DifferentSuccessorSnapshot,
    Context::ForeignRetirementRepository,
    Context::ForeignRetirementItem,
    Context::WrongRetirementManifestDigest,
    Context::VerifiedRetirementClaim,
    Context::ForeignPredecessorContract,
    Context::WrongRecoverySummaryPath,
    Context::WrongOutcomeDigest,
    Context::CompetingClose,
];

fn digest(value: &Value) -> Digest {
    cockpit_protocol::digest_json(value).unwrap()
}

fn write(root: &Path, path: &str, contents: &[u8]) -> Digest {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
    Digest::sha256_bytes(contents)
}

fn record(root: &Path, path: &str, value: &Value) -> Digest {
    write(root, path, &serde_json::to_vec_pretty(value).unwrap())
}

fn archive(item: &str, record: &str) -> String {
    format!(".ai/work-items/archive/{item}.{record}")
}

fn decision(item: &str, record: &str) -> String {
    format!(".ai/decisions/{item}.{record}.json")
}

fn verification(item: &str) -> String {
    format!(".ai/evidence/{item}.verification.json")
}

fn work_document(item: &str, language: &str) -> String {
    format!("docs/work-items/{item}{language}.md")
}

fn parity(language: &str) -> String {
    format!("docs/reference/reference-parity{language}.md")
}

fn write_documents(root: &Path, retired: bool) {
    let lifecycle = |item: &str| {
        [
            archive(item, "contract.json"),
            verification(item),
            decision(item, "finalize"),
            decision(item, "close"),
        ]
        .map(|path| format!("`{path}`"))
        .join("; ")
    };
    let predecessor_evidence = format!(
        "{}; `{}`",
        lifecycle(PREDECESSOR),
        decision(PREDECESSOR, "recovery")
    );
    let successor_evidence = lifecycle(SUCCESSOR);
    for (language, recovered, implemented, pending, replaced) in [
        (
            "",
            "Recovered",
            "Implemented",
            "In progress → Implemented after verified close",
            "Replaced",
        ),
        (
            ".zh-CN",
            "已恢复",
            "已实现",
            "进行中 → 验证关闭后已实现",
            "已替代",
        ),
        (
            ".ja",
            "Recovered",
            "Implemented",
            "In progress → verified close 後 Implemented",
            "Replaced",
        ),
    ] {
        let (status, verifier) = if retired {
            ("implemented", PREDECESSOR)
        } else {
            ("recovered", SUCCESSOR)
        };
        for (item, status, verifier) in [
            (PREDECESSOR, status, verifier),
            (SUCCESSOR, "in_progress", SUCCESSOR),
        ] {
            write(
                root,
                &work_document(item, language),
                format!(
                    "---\nworkItemId: {item}\nstatus: {status}\nlastVerifiedBy: {verifier}\n---\n"
                )
                .as_bytes(),
            );
        }
        let predecessor_status = if retired { implemented } else { recovered };
        let successor_row = if retired {
            format!(
                "| {SUCCESSOR} — retired child | {replaced} | `{}`; not_verified |\n",
                decision(SUCCESSOR, "retirement")
            )
        } else {
            format!("| {SUCCESSOR} — fixture | {pending} | {successor_evidence} |\n")
        };
        write(root, &parity(language), format!(
            "{LEDGER_HEADER}| {PREDECESSOR} — fixture | {predecessor_status} | {predecessor_evidence} |\n{successor_row}"
        ).as_bytes());
    }
}

struct Inventory {
    repository: Digest,
    runtime: Digest,
    close_runtime: Digest,
    snapshot: Digest,
    base: String,
}

impl Inventory {
    fn new() -> Self {
        Self {
            repository: Digest::sha256_bytes(b"synthetic inventory repository"),
            runtime: Digest::sha256_bytes(b"synthetic inventory runtime"),
            close_runtime: Digest::sha256_bytes(b"synthetic inventory close runtime"),
            snapshot: Digest::sha256_bytes(b"synthetic inventory snapshot"),
            base: "1".repeat(40),
        }
    }

    fn item(&self, root: &Path, item: &str, contract: &Value, context: Option<Context>) -> Value {
        let contract_digest = digest(contract);
        let alternate_snapshot = Digest::sha256_bytes(b"synthetic alternate inventory snapshot");
        let snapshot = if context == Some(Context::DifferentSuccessorSnapshot) {
            &alternate_snapshot
        } else {
            &self.snapshot
        };
        let mut summary = json!({
            "workItemId": item, "repositoryId": self.repository, "state": "finish_ready",
            "checkpointCount": 1, "preflightState": "green", "preflightContractDigest": contract_digest,
            "checkpointContractDigest": contract_digest, "checkpointRepositorySnapshotDigest": snapshot,
            "preflightRepositorySnapshotDigest": snapshot,
        });
        for key in [
            "predecessorWorkItemId",
            "predecessorContractDigest",
            "recoveryDecisionPath",
        ] {
            if let Some(value) = contract.get(key) {
                summary[key] = value.clone();
            }
        }
        let outcome = json!({
            "workItemId": item, "decisionState": "green", "verification": {"status": "verified"},
        });
        let mut archived = Map::new();
        let mut artifacts = Map::new();
        for (kind, value) in [
            ("contract", contract),
            ("summary", &summary),
            ("outcome", &outcome),
        ] {
            let path = archive(item, &format!("{kind}.json"));
            let raw = record(root, &path, value);
            archived.insert(format!("{kind}Path"), json!(path));
            archived.insert(format!("{kind}Digest"), json!(raw));
            artifacts.insert(kind.to_owned(), json!({"path": path, "digest": raw}));
        }
        let events = archive(item, "events.jsonl");
        let event_digest = write(root, &events, b"{}\n");
        archived.insert("eventsPath".into(), json!(events));
        archived.insert("eventsDigest".into(), json!(event_digest));
        let mut manifest = json!({
            "state": "archived", "workItemId": item, "repositoryId": self.repository,
            "files": archived, "runtimeDigest": self.runtime,
        });

        let verification_receipt = json!({
            "workItemId": item, "repositoryId": self.repository, "passed": true,
            "runtimeDigest": self.runtime, "planReceipt": {
                "workItemId": item, "repositoryId": self.repository, "repositorySnapshotDigest": snapshot,
            },
        });
        let verification_snapshot = if context == Some(Context::MismatchedVerificationSnapshot) {
            &alternate_snapshot
        } else {
            snapshot
        };
        record(
            root,
            &verification(item),
            &json!({
                "evidenceSchemaVersion": 1, "workItemId": item, "repositoryId": self.repository,
                "passed": context != Some(Context::FailedVerification), "contractDigest": contract_digest,
                "repositorySnapshotDigest": verification_snapshot, "runtimeDigest": self.runtime,
                "receiptDigest": digest(&verification_receipt), "receipt": verification_receipt,
            }),
        );

        let mut close_manifest = manifest.clone();
        if context == Some(Context::DifferentSuccessorSnapshot) {
            let mut original_summary = summary.clone();
            original_summary["checkpointRepositorySnapshotDigest"] = json!(self.snapshot);
            original_summary["preflightRepositorySnapshotDigest"] = json!(self.snapshot);
            let bytes = serde_json::to_vec_pretty(&original_summary).unwrap();
            close_manifest["files"]["summaryDigest"] = json!(Digest::sha256_bytes(&bytes));
        }
        let retired = context.is_some_and(Context::is_retirement);
        if retired {
            let retirement = decision(item, "retirement");
            manifest["state"] = json!("replaced");
            manifest["retirementDisposition"] = json!("replaced");
            manifest["retirementReceiptPath"] = json!(retirement);
            manifest["closeRequired"] = json!(false);
            manifest["historicalEvidence"] = json!(true);
            manifest["successorWorkItemId"] = json!(CONTINUATION);
            let mut receipt = json!({
                "schemaVersion": 1, "decisionId": "work-item-retirement", "workItemId": item,
                "repositoryId": self.repository, "disposition": "replaced", "successorWorkItemId": CONTINUATION,
                "originalBytesPreserved": true, "verificationClaim": "not_verified",
                "actor": "agent:synthetic-fixture", "authoritySource": "fixture:synthetic-retirement",
                "reason": "synthetic retirement context", "recordedAt": RECORDED_AT,
                "runtimeDigest": self.runtime, "runtimeVersion": VERSION, "contractDigest": contract_digest,
                "summaryDigest": digest(&summary), "archiveManifestDigest": digest(&manifest), "artifacts": artifacts,
            });
            match context {
                Some(Context::ForeignRetirementRepository) => {
                    receipt["repositoryId"] =
                        json!(Digest::sha256_bytes(b"synthetic foreign repository"));
                }
                Some(Context::ForeignRetirementItem) => receipt["workItemId"] = json!(FOREIGN),
                Some(Context::WrongRetirementManifestDigest) => {
                    receipt["archiveManifestDigest"] =
                        json!(Digest::sha256_bytes(b"synthetic off-chain manifest"));
                }
                Some(Context::VerifiedRetirementClaim) => {
                    receipt["verificationClaim"] = json!("verified")
                }
                Some(Context::WrongOutcomeDigest) => {
                    manifest["files"]["outcomeDigest"] =
                        json!(Digest::sha256_bytes(b"synthetic wrong outcome"));
                }
                _ => {}
            }
            record(root, &retirement, &receipt);
        }
        record(root, &archive(item, "archive.json"), &manifest);
        if !retired || context == Some(Context::CompetingClose) {
            self.close(root, item, &contract_digest, &close_manifest, context);
        }
        json!({
            "contract": contract_digest, "summary": digest(&summary), "outcome": digest(&outcome),
            "events": event_digest,
        })
    }

    fn close(
        &self,
        root: &Path,
        item: &str,
        contract: &Digest,
        manifest: &Value,
        context: Option<Context>,
    ) {
        let evidence = [verification(item)];
        let final_report = json!({
            "workItemId": item, "status": "verified", "humanStatusColor": "green",
            "bindings": {"workItemId": item, "repositoryId": self.repository,
                "repositorySnapshotDigest": self.snapshot, "evidenceRefs": evidence},
        });
        let final_digest = if context == Some(Context::WrongReportDigest) {
            Digest::sha256_bytes(b"synthetic mismatched final report")
        } else {
            digest(&final_report)
        };
        let human_decision = if context == Some(Context::RejectedDecision) {
            "rejected"
        } else {
            "approved"
        };
        let cleanup = json!({
            "schemaVersion": 1, "workItemId": item, "repositoryId": self.repository,
            "contractDigest": contract, "archiveManifestDigest": digest(manifest),
            "headRevision": self.base, "branch": "fixture-branch", "branchRef": "refs/heads/fixture-branch",
            "capturedAt": RECORDED_AT, "worktreeGitDir": "/fixture/git", "worktreeId": "fixture-worktree",
            "worktreePath": "/fixture/worktree", "runtimeVersion": VERSION, "runtimeDigest": self.close_runtime,
        });
        record(
            root,
            &decision(item, "close"),
            &json!({
                "workItemId": item, "repositoryId": self.repository, "state": "closed", "decisionState": "confirmed",
                "humanDecision": "approved", "runtimeVersion": VERSION, "runtimeDigest": self.close_runtime,
                "structuredDecision": {"actor": "human:synthetic-test-owner", "authoritySource": "fixture",
                    "reason": "synthetic close", "decidedAt": RECORDED_AT, "decision": human_decision,
                    "evidenceRefs": evidence, "policyRefs": []},
                "finalReport": final_report, "finalReportDigest": final_digest,
                "ordinaryCleanupBinding": cleanup, "ordinaryCleanupBindingDigest": digest(&cleanup),
            }),
        );
    }
}

pub fn populate(root: &Path, context: Context) {
    let inventory = Inventory::new();
    let repository = &inventory.repository;
    for (path, value) in [
        (".ai/project.json", json!({"repositoryId": repository})),
        (
            ".ai/project/capabilities.json",
            json!({"repositoryId": repository, "operationMappings": {}}),
        ),
        (
            ".ai/project/documentation-policy.json",
            json!({
                "schemaVersion": 1, "repositoryId": repository, "defaultProjection": "required",
                "requiredModes": [], "requiredOperations": [], "preserveExistingRegistrations": true,
            }),
        ),
        (
            "cargo-metadata.json",
            json!({"packages": [{"name": "fixture", "version": VERSION, "source": null}]}),
        ),
        (
            "docs/reference/pending-parity-registry.json",
            json!({"schemaVersion": 1, "entries": []}),
        ),
    ] {
        record(root, path, &value);
    }
    let predecessor = inventory.item(
        root,
        PREDECESSOR,
        &json!({
            "workItemId": PREDECESSOR, "repositoryId": repository, "baseRevision": inventory.base,
            "createdAt": "2000-01-01T00:00:00Z", "scope": ["src/predecessor.rs"],
        }),
        None,
    );
    let recovery = decision(PREDECESSOR, "recovery");
    record(
        root,
        &recovery,
        &json!({
            "schemaVersion": 1, "decisionId": "work-item-recovery", "decision": "successor",
            "workItemId": PREDECESSOR, "predecessorWorkItemId": PREDECESSOR, "repositoryId": repository,
            "predecessorContractDigest": predecessor["contract"], "predecessorSummaryDigest": predecessor["summary"],
            "predecessorOutcomeDigest": predecessor["outcome"], "predecessorEventsDigest": predecessor["events"],
            "successorWorkItemId": SUCCESSOR, "runtimeVersion": VERSION, "runtimeDigest": inventory.runtime,
            "actor": "agent:synthetic-fixture", "authoritySource": "fixture",
            "reason": "synthetic inventory lineage", "decidedAt": RECORDED_AT,
            "resumeCondition": "bounded docs and actual close required", "policyRefs": [],
            "evidenceRefs": [archive(PREDECESSOR, "archive.json"), decision(PREDECESSOR, "close")],
        }),
    );
    let scope = LANGUAGES
        .map(parity)
        .into_iter()
        .chain(
            [PREDECESSOR, SUCCESSOR]
                .into_iter()
                .flat_map(|item| LANGUAGES.map(|lang| work_document(item, lang))),
        )
        .collect::<Vec<_>>();
    let contract = json!({
        "workItemId": SUCCESSOR, "repositoryId": repository, "baseRevision": inventory.base,
        "createdAt": "2000-01-03T00:00:00Z", "scope": scope,
        "predecessorWorkItemId": PREDECESSOR, "predecessorContractDigest": predecessor["contract"],
        "recoveryDecisionPath": recovery,
    });
    record(root, "untrusted-contract.json", &contract);
    inventory.item(root, SUCCESSOR, &contract, Some(context));
    match context {
        Context::ForeignPredecessorContract => {
            let mut mismatched_contract = contract;
            mismatched_contract["predecessorWorkItemId"] = json!(FOREIGN);
            record(
                root,
                &archive(SUCCESSOR, "contract.json"),
                &mismatched_contract,
            );
        }
        Context::WrongRecoverySummaryPath => {
            let path = archive(SUCCESSOR, "summary.json");
            let mut summary: Value =
                serde_json::from_slice(&fs::read(root.join(&path)).unwrap()).unwrap();
            summary["recoveryDecisionPath"] = json!(decision(FOREIGN, "recovery"));
            record(root, &path, &summary);
        }
        _ => {}
    }
    let retired = context.is_retirement();
    if retired {
        record(
            root,
            &archive(VERIFIER, "contract.json"),
            &json!({"workItemId": VERIFIER, "repositoryId": repository}),
        );
    }
    write_documents(root, retired);
}
