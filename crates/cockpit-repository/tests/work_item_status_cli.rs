#[cfg(unix)]
#[path = "common/synthetic_predecessor_inventory.rs"]
mod synthetic_predecessor_inventory;

#[cfg(unix)]
#[path = "common/synthetic_terminal_supersession.rs"]
mod synthetic_terminal_supersession;

#[path = "common/promotion_files.rs"]
mod promotion_files;
use promotion_files::regular_file_bytes;

use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

fn write_json(root: &Path, relative: &str, value: serde_json::Value) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}

fn projection_batch(root: &Path, requests: serde_json::Value) -> serde_json::Value {
    projection_batch_in(root, requests, |_| {})
}

fn projection_batch_in(
    root: &Path,
    requests: serde_json::Value,
    configure: impl FnOnce(&mut Command),
) -> serde_json::Value {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cockpit-retirement-projection"));
    configure(&mut command);
    let output = command
        .args(["--repo", root.to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = output;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(requests.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn governance_inventory_batches_pending_parity_row_links() {
    use cockpit_verification::parity_inputs::PARITY_PAGES;
    use serde_json::json;

    let rows_for = |id: &str, registration_id: &str| {
        PARITY_PAGES
            .into_iter()
            .zip(["In progress", "进行中", "In progress"])
            .map(|(path, status)| {
                json!({
                    "path": path,
                    "row": format!(
                        "| {registration_id} | {status} | .ai/evidence/{id}.verification.json | .ai/decisions/{id}.finalize.json |"
                    ),
                })
            })
            .collect::<Vec<_>>()
    };
    let valid = rows_for("WI-801a-pending-parity", "WI-801A");
    let full_id = rows_for("WI-807-full-id", "WI-807-full-id");
    let mut wrong_order = rows_for("WI-802-wrong-order", "WI-802");
    wrong_order.swap(0, 1);
    let mut wrong_status = rows_for("WI-803-wrong-status", "WI-803");
    wrong_status[1]["row"] = json!(
        wrong_status[1]["row"]
            .as_str()
            .unwrap()
            .replace("进行中", "已实现")
    );
    let mut wrong_evidence = rows_for("WI-804-wrong-evidence", "WI-804");
    wrong_evidence[0]["row"] = json!(wrong_evidence[0]["row"].as_str().unwrap().replace(
        "WI-804-wrong-evidence.verification",
        "WI-801a-pending-parity.verification"
    ));
    let mut extra_field = rows_for("WI-805-extra-field", "WI-805");
    extra_field[2]["other"] = json!("unexpected");
    let mut missing_page = rows_for("WI-806-missing-page", "WI-806");
    missing_page.pop().unwrap();
    let mut wrong_finalize = rows_for("WI-810-wrong-finalize", "WI-810");
    wrong_finalize[2]["row"] = json!(
        wrong_finalize[2]["row"]
            .as_str()
            .unwrap()
            .replace("WI-810-wrong-finalize.finalize", "WI-807-full-id.finalize",)
    );

    let repo = tempfile::tempdir().unwrap();
    let response = projection_batch(
        repo.path(),
        json!({
            "governanceInventory": {
                "currentRelease": "1.1.4",
                "pendingParityRowsJson": {
                    "WI-801a-pending-parity": serde_json::to_string(&valid).unwrap(),
                    "WI-802-wrong-order": serde_json::to_string(&wrong_order).unwrap(),
                    "WI-803-wrong-status": serde_json::to_string(&wrong_status).unwrap(),
                    "WI-804-wrong-evidence": serde_json::to_string(&wrong_evidence).unwrap(),
                    "WI-805-extra-field": serde_json::to_string(&extra_field).unwrap(),
                    "WI-806-missing-page": serde_json::to_string(&missing_page).unwrap(),
                    "WI-807-full-id": serde_json::to_string(&full_id).unwrap(),
                    "WI-808-legacy-number": "NaN",
                    "WI-809-legacy-text": r#"["\ud800"]"#,
                    "WI-810-wrong-finalize": serde_json::to_string(&wrong_finalize).unwrap(),
                }
            }
        }),
    );
    assert_eq!(
        response["governanceInventory"]["pendingParityRowValidity"],
        json!({
            "WI-801a-pending-parity": true,
            "WI-802-wrong-order": false,
            "WI-803-wrong-status": false,
            "WI-804-wrong-evidence": false,
            "WI-805-extra-field": false,
            "WI-806-missing-page": false,
            "WI-807-full-id": true,
            "WI-810-wrong-finalize": false,
        })
    );
}

#[test]
fn governance_inventory_reads_pending_registry_and_binds_archive_receipts() {
    use cockpit_core::Digest;
    use serde_json::{Value, json};

    const ID: &str = "WI-830-v1-1-4-pending";
    const REGISTRY: &str = "docs/reference/pending-parity-registry.json";
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let repository_id = "synthetic-repository";
    let base = "a".repeat(40);
    let head = "b".repeat(40);
    let archive = format!(".ai/work-items/archive/{ID}.contract.json");
    let finalize = format!(".ai/decisions/{ID}.finalize.json");
    let verification = format!(".ai/evidence/{ID}.verification.json");
    let pr = "https://github.com/example/repository/pull/42";
    let runtime = Digest::sha256_bytes(b"ordinary fixture runtime");
    let context = json!({
        "branch": "fixture/pending", "worktree": "/tmp/ordinary-fixture",
        "baseBranch": "main", "baseRemote": "origin", "provider": "github",
        "pullRequest": pr,
    });
    write_json(
        root,
        ".ai/project.json",
        json!({"repositoryId": repository_id}),
    );
    write_json(
        root,
        &archive,
        json!({
            "workItemId": ID, "repositoryId": repository_id, "baseRevision": base,
            "createdAt": "2026-04-01T00:00:00Z", "resourceContext": context,
        }),
    );
    write_json(
        root,
        &verification,
        json!({
            "workItemId": ID, "repositoryId": repository_id,
            "runtimeVersion": "1.1.4", "runtimeDigest": runtime, "passed": true,
        }),
    );
    let finalization = json!({
        "workItemId": ID, "repositoryId": repository_id, "provider": "github",
        "runtimeVersion": "1.1.4", "runtimeDigest": runtime,
        "contractDigest": Digest::sha256_bytes(&fs::read(root.join(&archive)).unwrap()),
        "resourceContext": context,
        "pullRequest": {
            "number": 42, "url": pr, "headRevision": head,
            "baseRevision": base, "baseBranch": "main", "baseRemote": "origin",
        },
        "branch": { "name": "fixture/pending", "remote": "origin", "headRevision": head },
        "worktree": {
            "worktreeId": ID, "branch": "fixture/pending", "path": "/tmp/ordinary-fixture",
            "headRevision": head,
        },
        "after": { "branch": "present", "worktree": "clean", "pullRequest": "unmerged" },
        "result": {
            "disposition": "blocked",
            "failureCodes": ["unmerged_pull_request"],
            "unknownCodes": [],
        },
        "reason": "fixture PR is unmerged",
    });
    write_json(root, &finalize, finalization.clone());
    let parity_rows = cockpit_verification::parity_inputs::PARITY_PAGES
        .into_iter()
        .zip(["In progress", "进行中", "In progress"])
        .map(|(path, status)| {
            json!({
                "path": path, "row": format!("| {ID} | {status} | {verification} | {finalize} |"),
            })
        })
        .collect::<Vec<_>>();
    let registration = json!({
        "repositoryId": repository_id, "workItemId": ID, "provider": "github",
        "pullRequest": {"number": 42, "url": pr},
        "baseRevision": base, "headRevision": head, "registryBaseRevision": head,
        "createdAt": "2026-04-01T00:00:00Z", "state": "in_progress",
        "expectedRecords": {"contract": archive, "finalize": finalize, "verification": verification},
        "parityRows": parity_rows,
    });
    let ledger =
        || {
            projection_batch(root, json!({
            "governanceInventory": {"currentRelease": "1.1.4", "includePendingParity": true},
        }))["governanceInventory"]["pendingParity"].clone()
        };
    assert_eq!(ledger(), json!({"state": "checked", "entries": []}));
    write_json(
        root,
        REGISTRY,
        json!({"schemaVersion": 1, "entries": [registration]}),
    );
    let mut ordinary = ledger();
    let local = ordinary["entries"][0]
        .as_object_mut()
        .unwrap()
        .remove("localLifecycle")
        .expect("local registration lifecycle projection");
    if !local.is_null() {
        assert_eq!(local["byLifecycleState"]["awaiting_merge_close"], "invalid");
    }
    assert_eq!(
        ordinary,
        json!({
            "state": "checked",
            "entries": [{
                "binding": {"state": "bound", "baseBranch": "main"},
                "rowLinksValid": true, "entry": registration,
            }],
        })
    );

    let mut changed = finalization.clone();
    changed["runtimeDigest"] = json!(Digest::sha256_bytes(b"different fixture runtime"));
    write_json(root, &finalize, changed);
    assert_eq!(ledger()["entries"][0]["binding"]["state"], "invalid");

    let mut legacy = finalization.clone();
    legacy["pullRequest"]["optionalHistoricalField"] = Value::Null;
    write_json(root, &finalize, legacy.clone());
    assert_eq!(
        ledger()["entries"][0]["binding"],
        json!({"state": "bound", "baseBranch": "main"})
    );
    let entries = cockpit_repository::pending_parity::read_registry(root).unwrap();
    assert!(
        cockpit_repository::pending_parity::Bindings::read(root, &entries[0], || Ok(())).is_err()
    );

    legacy["pullRequest"]["baseRevision"] = json!("b".repeat(40));
    write_json(root, &finalize, legacy);
    assert_eq!(ledger()["entries"][0]["binding"]["state"], "invalid");

    write_json(root, &finalize, finalization);
    let path = root.join(archive);
    let mut content = fs::read(&path).unwrap();
    content.push(b'\n');
    fs::write(path, content).unwrap();
    assert_eq!(ledger()["entries"][0]["binding"]["state"], "invalid");

    write_json(
        root,
        REGISTRY,
        json!({"schemaVersion": 1, "entries": [registration, registration]}),
    );
    assert_eq!(ledger(), json!({"state": "invalid"}));
    for wire_version in [json!(true), json!(1.0)] {
        write_json(
            root,
            REGISTRY,
            json!({"schemaVersion": wire_version, "entries": []}),
        );
        assert_eq!(ledger(), json!({"state": "checked", "entries": []}));
        assert!(cockpit_repository::pending_parity::source_only_registry_findings(root).is_empty());
        assert!(cockpit_repository::pending_parity::read_registry(root).is_err());
    }
    fs::write(
        root.join(REGISTRY),
        br#"{"schemaVersion":1,"schemaVersion":1,"entries":[]}"#,
    )
    .unwrap();
    assert_eq!(ledger(), json!({"state": "invalid"}));
}

#[test]
fn governance_inventory_reports_ordinary_missing_and_malformed_work_item_documents() {
    use serde_json::json;

    const REPOSITORY: &str = "synthetic-work-item-document-issues";
    const WORK_ITEM: &str = "WI-9309-document-issues";

    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    write_json(
        root,
        ".ai/project.json",
        json!({"repositoryId": REPOSITORY}),
    );
    write_json(
        root,
        ".ai/project/documentation-policy.json",
        json!({
            "schemaVersion": 1,
            "repositoryId": REPOSITORY,
            "defaultProjection": "required",
            "requiredModes": ["documentation"],
            "requiredOperations": ["documentation.modify"],
            "preserveExistingRegistrations": true
        }),
    );
    write_json(
        root,
        ".ai/project/capabilities.json",
        json!({
            "repositoryId": REPOSITORY,
            "operationMappings": {"documentation.modify": ["docs"]}
        }),
    );
    write_json(
        root,
        ".ai/work-items/active/WI-9309-document-issues.contract.json",
        json!({
            "workItemId": WORK_ITEM,
            "repositoryId": REPOSITORY,
            "createdAt": "2026-03-01T00:00:00Z",
            "mode": "documentation",
            "scope": [],
            "acceptanceCriteria": []
        }),
    );
    const ARCHIVED_WORK_ITEM: &str = "WI-9312-release-v1-1-4";
    write_json(
        root,
        ".ai/work-items/archive/WI-9312-release-v1-1-4.contract.json",
        json!({
            "workItemId": ARCHIVED_WORK_ITEM,
            "createdAt": "2026-04-01T00:00:00Z",
            "mode": "code",
            "scope": [],
            "acceptanceCriteria": []
        }),
    );
    write_json(
        root,
        "docs/reference/pending-parity-registry.json",
        json!({"schemaVersion": 1, "entries": []}),
    );
    for relative in [
        "docs/reference/reference-parity.md",
        "docs/reference/reference-parity.zh-CN.md",
        "docs/reference/reference-parity.ja.md",
    ] {
        let path = root.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    write_json(
        root,
        ".ai/problems/problem-open.json",
        json!({"id": "problem-open", "state": "open", "workItemId": WORK_ITEM}),
    );
    write_json(
        root,
        ".ai/problems/problem-unknown.json",
        json!({"id": "problem-unknown", "state": "unknown", "workItemId": "WI-9310"}),
    );
    write_json(
        root,
        ".ai/problems/problem-complex.json",
        json!({"id": ["problem-complex"], "state": "open", "workItemId": "WI-9311"}),
    );
    fs::write(root.join(".ai/problems/problem-broken.json"), "{").unwrap();

    let requests = serde_json::json!({
        "governanceInventory": {"currentRelease": "1.1.4"}
    });
    let missing = projection_batch(root, requests.clone());
    assert_eq!(
        missing["governanceInventory"]["workItemDocumentIssues"][WORK_ITEM],
        json!([
            {"code": "missing_work_item_document", "path": "docs/work-items/WI-9309-document-issues.md"},
            {"code": "missing_work_item_document", "path": "docs/work-items/WI-9309-document-issues.zh-CN.md"},
            {"code": "missing_work_item_document", "path": "docs/work-items/WI-9309-document-issues.ja.md"}
        ])
    );
    assert_eq!(
        missing["governanceInventory"]["workItemRecordFindings"],
        json!([
            {
                "workItemId": WORK_ITEM,
                "code": "missing_summary",
                "path": ".ai/work-items/active/WI-9309-document-issues.summary.json",
                "severity": "error"
            },
            {
                "workItemId": ARCHIVED_WORK_ITEM,
                "code": "missing_summary",
                "path": ".ai/work-items/archive/WI-9312-release-v1-1-4.summary.json",
                "severity": "error"
            },
            {
                "workItemId": ARCHIVED_WORK_ITEM,
                "code": "missing_archive",
                "path": ".ai/work-items/archive/WI-9312-release-v1-1-4.archive.json",
                "severity": "error"
            },
            {
                "workItemId": ARCHIVED_WORK_ITEM,
                "code": "missing_outcome",
                "path": ".ai/work-items/archive/WI-9312-release-v1-1-4.outcome.json",
                "severity": "error"
            }
        ])
    );
    assert_eq!(
        missing["governanceInventory"]["problemCatalog"]["problems"],
        json!([
            {
                "id": "problem-open",
                "state": "open",
                "workItemId": WORK_ITEM
            },
            {
                "id": "problem-unknown",
                "state": "unknown",
                "workItemId": "WI-9310"
            }
        ])
    );
    assert_eq!(
        missing["governanceInventory"]["problemCatalog"]["findings"],
        json!([
            {
                "workItemId": "repository",
                "code": "unknown_problem",
                "path": ".ai/problems/problem-broken.json"
            },
            {
                "workItemId": "WI-9310",
                "code": "unknown_problem",
                "path": ".ai/problems/problem-unknown.json"
            }
        ])
    );
    assert_eq!(
        missing["governanceInventory"]["problemCatalog"]["fallbackEntries"],
        json!([{
            "path": ".ai/problems/problem-complex.json",
            "value": {"id": ["problem-complex"], "state": "open", "workItemId": "WI-9311"}
        }])
    );

    fs::create_dir_all(root.join("docs/work-items")).unwrap();
    for (suffix, content) in [
        ("", "---\nworkItemId: WI-9309-document-issues\n---\n"),
        (".zh-CN", "---\nworkItemId: WI-9309-document-issues\n---\n"),
        (".ja", "---\nworkItemId: WI-9309-document-issues\n---\n"),
    ] {
        fs::write(
            root.join(format!("docs/work-items/{WORK_ITEM}{suffix}.md")),
            content,
        )
        .unwrap();
    }
    fs::write(
        root.join(format!("docs/work-items/{WORK_ITEM}.zh-CN.md")),
        "---\nworkItemId: WI-9309-other-item\n---\n",
    )
    .unwrap();
    write_json(
        root,
        ".ai/work-items/active/WI-9309-document-issues.summary.json",
        json!({"changedPaths": []}),
    );
    for suffix in ["summary", "archive", "outcome"] {
        write_json(
            root,
            &format!(".ai/work-items/archive/{ARCHIVED_WORK_ITEM}.{suffix}.json"),
            json!({}),
        );
    }
    let malformed = projection_batch(root, requests);
    assert_eq!(
        malformed["governanceInventory"]["workItemRecordFindings"],
        json!([])
    );
    assert_eq!(
        malformed["governanceInventory"]["workItemDocumentIssues"][WORK_ITEM],
        json!([{
            "code": "invalid_work_item_document",
            "path": "docs/work-items/WI-9309-document-issues.zh-CN.md"
        }])
    );
}

#[test]
fn governance_projection_batch_selects_current_items_and_distinguishes_policy_states() {
    use serde_json::json;

    const REPOSITORY: &str = "synthetic-governance-projection";
    const DOCS: &str = "WI-9301-projection-docs";
    const CODE: &str = "WI-9302-projection-code";
    const CHANGE: &str = "WI-9303-projection-changed-path";
    const ACCEPTANCE: &str = "WI-9304-projection-acceptance";
    const REGISTERED: &str = "WI-9305-projection-registered";
    const BEFORE: &str = "WI-9306-projection-before-cutoff";
    const AT_CUTOFF: &str = "WI-9307-projection-at-cutoff";
    const INVALID_SCOPE: &str = "WI-9308-projection-invalid-scope";

    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    write_json(
        root,
        ".ai/project.json",
        json!({"repositoryId": REPOSITORY}),
    );
    write_json(
        root,
        ".ai/project/documentation-policy.json",
        json!({
            "schemaVersion": 2,
            "repositoryId": REPOSITORY,
            "defaultProjection": "derived",
            "requiredModes": ["documentation"],
            "requiredOperations": ["documentation.modify"],
            "preserveExistingRegistrations": true,
            "effectiveFromContractCreatedAt": "2026-01-01T00:00:00Z"
        }),
    );
    write_json(
        root,
        ".ai/project/capabilities.json",
        json!({
            "repositoryId": REPOSITORY,
            "operationMappings": {"documentation.modify": ["docs"]}
        }),
    );
    let requests = json!({
        "retirementReceipts": [],
        "ordinarySuccessors": [],
        "documentationProjectionCandidates": [
            {"workItemId": DOCS, "contract": {"createdAt": "2026-01-01T00:00:00Z", "mode": "documentation", "scope": []}, "additionalPaths": [], "acceptanceCriteria": [], "hasExistingRegistration": false},
            {"workItemId": CODE, "contract": {"createdAt": "2026-01-01T00:00:00Z", "mode": "code", "scope": []}, "additionalPaths": [], "acceptanceCriteria": [], "hasExistingRegistration": false},
            {"workItemId": CHANGE, "contract": {"createdAt": "2026-01-01T00:00:00Z", "mode": "code", "scope": []}, "additionalPaths": ["docs/reference/reference-parity.md"], "acceptanceCriteria": [], "hasExistingRegistration": false},
            {"workItemId": ACCEPTANCE, "contract": {"createdAt": "2026-01-01T00:00:00Z", "mode": "code", "scope": []}, "additionalPaths": [], "acceptanceCriteria": ["Update the parity ledger"], "hasExistingRegistration": false},
            {"workItemId": REGISTERED, "contract": {"createdAt": "2026-01-01T00:00:00Z", "mode": "code", "scope": []}, "additionalPaths": [], "acceptanceCriteria": [], "hasExistingRegistration": true},
            {"workItemId": BEFORE, "contract": {"createdAt": "2025-12-31T23:59:59Z", "mode": "documentation", "scope": []}, "additionalPaths": [], "acceptanceCriteria": [], "hasExistingRegistration": false},
            {"workItemId": AT_CUTOFF, "contract": {"createdAt": "2025-12-31T19:00:00-05:00", "mode": "documentation", "scope": []}, "additionalPaths": [], "acceptanceCriteria": [], "hasExistingRegistration": false},
            {"workItemId": INVALID_SCOPE, "contract": {"createdAt": "2026-01-01T00:00:00Z", "mode": "code", "scope": [""]}, "additionalPaths": [], "acceptanceCriteria": [], "hasExistingRegistration": false}
        ]
    });
    let result = projection_batch(root, requests.clone());
    assert_eq!(result["documentationProjection"]["state"], "checked");
    assert_eq!(result["documentationProjection"]["required"][DOCS], true);
    assert_eq!(result["documentationProjection"]["required"][CODE], false);
    assert_eq!(result["documentationProjection"]["required"][CHANGE], true);
    assert_eq!(
        result["documentationProjection"]["required"][ACCEPTANCE],
        true
    );
    assert_eq!(
        result["documentationProjection"]["required"][REGISTERED],
        true
    );
    assert_eq!(result["documentationProjection"]["required"][BEFORE], false);
    assert_eq!(
        result["documentationProjection"]["required"][AT_CUTOFF],
        true
    );
    assert_eq!(
        result["documentationProjection"]["required"][INVALID_SCOPE],
        true
    );
    assert_eq!(
        result["documentationProjection"]["invalidWorkItems"],
        json!([INVALID_SCOPE])
    );

    fs::remove_file(root.join(".ai/project/documentation-policy.json")).unwrap();
    fs::remove_file(root.join(".ai/project/capabilities.json")).unwrap();
    let default_policy = projection_batch(root, requests.clone());
    assert_eq!(
        default_policy["documentationProjection"]["state"],
        "checked"
    );
    assert_eq!(
        default_policy["documentationProjection"]["required"][DOCS],
        true
    );
    assert_eq!(
        default_policy["documentationProjection"]["required"][CODE],
        false
    );

    write_json(
        root,
        ".ai/project/documentation-policy.json",
        json!({"schemaVersion": 1, "repositoryId": "foreign"}),
    );
    let invalid = projection_batch(
        root,
        json!({
            "retirementReceipts": [],
            "ordinarySuccessors": [],
            "documentationProjectionCandidates": [
                {"workItemId": CODE, "contract": {"mode": "code", "scope": []}, "additionalPaths": [], "acceptanceCriteria": [], "hasExistingRegistration": false}
            ]
        }),
    );
    assert_eq!(invalid["documentationProjection"]["state"], "invalid");
    assert_eq!(invalid["documentationProjection"]["required"][CODE], true);
}

fn governance_inventory_batch(root: &Path) -> serde_json::Value {
    projection_batch(
        root,
        serde_json::json!({
            "governanceInventory": {"currentRelease": "1.1.4", "includePendingParity": true},
        }),
    )["governanceInventory"]
        .take()
}

fn has_missing_work_item_document(report: &serde_json::Value, work_item: &str) -> bool {
    report["workItemDocumentIssues"][work_item]
        .as_array()
        .is_some_and(|issues| {
            issues
                .iter()
                .any(|issue| issue["code"] == "missing_work_item_document")
        })
}

#[test]
fn governance_inventory_batch_projects_current_item_policy_and_parity() {
    use cockpit_verification::parity_inputs::PARITY_PAGES;
    use serde_json::json;

    const REPOSITORY: &str = "synthetic-governance-entry";
    const CHANGED: &str = "WI-9401-rust-changed-path";
    const ACCEPTANCE: &str = "WI-9402-rust-acceptance";
    const DERIVED: &str = "WI-9403-rust-derived-code";

    let setup_repository = |root: &Path| {
        write_json(
            root,
            "cargo-metadata.json",
            json!({"packages": [{"source": null, "version": "1.1.4"}]}),
        );
        write_json(
            root,
            ".ai/project.json",
            json!({"repositoryId": REPOSITORY}),
        );
        write_json(
            root,
            ".ai/project/documentation-policy.json",
            json!({
                "schemaVersion": 1,
                "repositoryId": REPOSITORY,
                "defaultProjection": "derived",
                "requiredModes": ["docs", "documentation"],
                "requiredOperations": ["documentation.modify", "release.publish"],
                "preserveExistingRegistrations": true,
            }),
        );
        write_json(
            root,
            ".ai/project/capabilities.json",
            json!({
                "repositoryId": REPOSITORY,
                "operationMappings": {
                    "documentation.modify": ["docs"],
                    "release.publish": ["release"]
                }
            }),
        );
        for path in [
            "docs/reference/reference-parity.md",
            "docs/reference/reference-parity.zh-CN.md",
            "docs/reference/reference-parity.ja.md",
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        for (work_item, acceptance_criteria, changed_paths) in [
            (
                CHANGED,
                json!([]),
                json!(["docs/reference/reference-parity.md"]),
            ),
            (ACCEPTANCE, json!(["Update parity ledger"]), json!([])),
            (DERIVED, json!([]), json!([])),
        ] {
            write_json(
                root,
                &format!(".ai/work-items/active/{work_item}.contract.json"),
                json!({
                    "workItemId": work_item,
                    "createdAt": "2026-02-01T00:00:00Z",
                    "mode": "code",
                    "scope": [],
                    "acceptanceCriteria": acceptance_criteria,
                }),
            );
            write_json(
                root,
                &format!(".ai/work-items/active/{work_item}.summary.json"),
                json!({"changedPaths": changed_paths}),
            );
        }
    };

    let attached = tempfile::tempdir().unwrap();
    setup_repository(attached.path());
    let report = governance_inventory_batch(attached.path());
    assert_eq!(report["documentationPolicyState"], "checked");
    for work_item in [CHANGED, ACCEPTANCE] {
        assert!(
            has_missing_work_item_document(&report, work_item),
            "{report}"
        );
    }
    assert!(
        !has_missing_work_item_document(&report, DERIVED),
        "{report}"
    );
    assert_eq!(
        report["activeParity"][DERIVED]["lifecycleState"],
        "active_non_parity"
    );

    let missing_summary = attached
        .path()
        .join(format!(".ai/work-items/active/{DERIVED}.summary.json"));
    fs::remove_file(&missing_summary).unwrap();
    let record_report = governance_inventory_batch(attached.path());
    let record_finding = record_report["workItemRecordFindings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|finding| finding["workItemId"] == DERIVED && finding["code"] == "missing_summary")
        .unwrap();
    assert_eq!(
        record_finding,
        &json!({
            "workItemId": DERIVED,
            "code": "missing_summary",
            "path": format!(".ai/work-items/active/{DERIVED}.summary.json"),
            "severity": "error"
        })
    );
    write_json(
        attached.path(),
        &format!(".ai/work-items/active/{DERIVED}.summary.json"),
        json!({"changedPaths": []}),
    );

    write_json(
        attached.path(),
        ".ai/project/documentation-policy.json",
        json!({"schemaVersion": 1, "repositoryId": "foreign"}),
    );
    let invalid_report = governance_inventory_batch(attached.path());
    assert_eq!(invalid_report["documentationPolicyState"], "invalid");
    assert!(
        has_missing_work_item_document(&invalid_report, DERIVED),
        "{invalid_report}"
    );

    let unattached = tempfile::tempdir().unwrap();
    write_json(
        unattached.path(),
        "cargo-metadata.json",
        json!({"packages": [{"source": null, "version": "1.1.4"}]}),
    );
    for path in [
        "docs/reference/reference-parity.md",
        "docs/reference/reference-parity.zh-CN.md",
        "docs/reference/reference-parity.ja.md",
    ] {
        let path = unattached.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    let unattached_report = governance_inventory_batch(unattached.path());
    assert_eq!(unattached_report["ledgerFindings"], json!([]));
    assert_eq!(
        unattached_report["documentationPolicyState"],
        "not_applicable_unattached"
    );

    let active = tempfile::tempdir().unwrap();
    setup_repository(active.path());
    let records = |work_item: &str| {
        format!(
            "`.ai/work-items/archive/{work_item}.contract.json` `.ai/evidence/{work_item}.verification.json` `.ai/decisions/{work_item}.finalize.json` `.ai/decisions/{work_item}.close.json`"
        )
    };
    for (page, status) in PARITY_PAGES.into_iter().zip([
        "In progress → Implemented after verified close",
        "进行中 → 验证关闭后已实现",
        "In progress → verified close 後 Implemented",
    ]) {
        let mut rows = format!("| WI-9401 — Fixture | {status} | {} |\n", records(CHANGED));
        if page == PARITY_PAGES[0] {
            rows.push_str(&format!(
                "| {ACCEPTANCE} — Fixture | Implemented | {status} {} |\n",
                records(ACCEPTANCE),
            ));
        } else if page == PARITY_PAGES[2] {
            rows.push_str(&format!(
                "| {ACCEPTANCE} — Fixture | 進行中 → 検証済みクローズ後に実装済み | {} |\n",
                records(ACCEPTANCE).replace(
                    &format!("`.ai/decisions/{ACCEPTANCE}.close.json`"),
                    &format!(".ai/decisions/{ACCEPTANCE}.close.json"),
                ),
            ));
        }
        fs::write(active.path().join(page), rows).unwrap();
    }
    let rust = governance_inventory_batch(active.path());
    assert_eq!(
        rust["activeParity"][CHANGED],
        json!({"lifecycleState":"prearchive_parity_registered","findings":[]})
    );
    assert_eq!(
        rust["activeParity"][DERIVED],
        json!({"lifecycleState":"active_non_parity","findings":[]})
    );
    assert_eq!(
        rust["activeParity"][ACCEPTANCE],
        json!({
            "lifecycleState": "prearchive_parity_incomplete",
            "findings": [
                {"workItemId":ACCEPTANCE,"code":"invalid_prearchive_parity_registration","path":PARITY_PAGES[0],"severity":"error"},
                {"workItemId":ACCEPTANCE,"code":"missing_prearchive_parity_entry","path":PARITY_PAGES[1],"severity":"error"},
                {"workItemId":ACCEPTANCE,"code":"invalid_prearchive_parity_registration","path":PARITY_PAGES[2],"severity":"error"},
            ],
        })
    );
}

#[test]
fn governance_integrity_native_inventory_reports_active_archive_and_empty_repositories() {
    use cockpit_core::Digest;
    use serde_json::{Value, json};

    const REPOSITORY_ID: &str = "synthetic-attached-inventory";
    const ACTIVE: &str = "WI-740-active-inventory";
    const ARCHIVE: &str = "WI-901-release-v1-1-4";

    let setup_attached = |root: &Path| {
        write_json(
            root,
            "cargo-metadata.json",
            json!({"packages": [{"source": null, "version": "1.1.4"}]}),
        );
        write_json(
            root,
            ".ai/project.json",
            json!({"repositoryId": REPOSITORY_ID}),
        );
        write_json(
            root,
            ".ai/project/documentation-policy.json",
            json!({
                "schemaVersion": 1,
                "repositoryId": REPOSITORY_ID,
                "defaultProjection": "required",
                "requiredModes": ["docs", "documentation"],
                "requiredOperations": ["documentation.modify", "release.publish"],
                "preserveExistingRegistrations": true,
            }),
        );
        write_json(
            root,
            ".ai/project/capabilities.json",
            json!({
                "repositoryId": REPOSITORY_ID,
                "operationMappings": {
                    "documentation.modify": ["docs"],
                    "release.publish": ["release"]
                }
            }),
        );
        write_json(
            root,
            "docs/reference/pending-parity-registry.json",
            json!({"schemaVersion": 1, "entries": []}),
        );
        for path in [
            "docs/reference/reference-parity.md",
            "docs/reference/reference-parity.zh-CN.md",
            "docs/reference/reference-parity.ja.md",
        ] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
    };

    let attached = tempfile::tempdir().unwrap();
    setup_attached(attached.path());
    write_json(
        attached.path(),
        &format!(".ai/work-items/active/{ACTIVE}.contract.json"),
        json!({
            "workItemId": ACTIVE,
            "createdAt": "2026-03-01T00:00:00Z",
            "mode": "code",
            "scope": [],
            "acceptanceCriteria": [],
        }),
    );
    write_json(
        attached.path(),
        &format!(".ai/work-items/active/{ACTIVE}.summary.json"),
        json!({"changedPaths": []}),
    );
    write_json(
        attached.path(),
        &format!(".ai/work-items/archive/{ARCHIVE}.contract.json"),
        json!({
            "workItemId": ARCHIVE,
            "createdAt": "2026-03-04T10:00:00.1+02:00",
            "mode": "code",
            "scope": [],
            "acceptanceCriteria": [],
        }),
    );
    write_json(
        attached.path(),
        &format!(".ai/work-items/archive/{ARCHIVE}.summary.json"),
        json!({}),
    );
    write_json(
        attached.path(),
        &format!(".ai/work-items/archive/{ARCHIVE}.archive.json"),
        json!({"createdAt": "2026-03-04T10:00:00.1+02:00"}),
    );
    write_json(
        attached.path(),
        &format!(".ai/work-items/archive/{ARCHIVE}.outcome.json"),
        json!({"workItemId": ARCHIVE, "decisionState": "green"}),
    );
    write_json(
        attached.path(),
        ".ai/problems/problem-open.json",
        json!({"id": "problem-open", "state": "open", "workItemId": "WI-700"}),
    );
    write_json(
        attached.path(),
        ".ai/problems/problem-unknown.json",
        json!({"id": "problem-unknown", "state": "unknown", "workItemId": "WI-701"}),
    );
    write_json(
        attached.path(),
        ".ai/problems/problem-complex.json",
        json!({"id": ["problem-complex"], "state": "open", "workItemId": "WI-702"}),
    );
    fs::write(
        attached.path().join(".ai/problems/problem-broken.json"),
        "{",
    )
    .unwrap();
    let report = governance_inventory_batch(attached.path());
    assert_eq!(report["documentationPolicyState"], "checked");
    assert_eq!(report["currentCycleStart"], "2026-03-04T08:00:00.100000Z");
    let items: BTreeMap<String, Value> = report["inventory"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["workItemId"].as_str().unwrap().to_owned(),
                item.clone(),
            )
        })
        .collect();
    assert_eq!(items[ACTIVE]["classification"], "current_active");
    assert_eq!(items[ACTIVE]["location"], "active");
    assert_eq!(items[ARCHIVE]["classification"], "current_release_cycle");
    assert_eq!(items[ARCHIVE]["location"], "archive");
    let catalog = &report["problemCatalog"];
    assert_eq!(
        catalog["problems"],
        json!([
            {"id": "[\"problem-complex\"]", "state": "open", "workItemId": "WI-702"},
            {"id": "problem-open", "state": "open", "workItemId": "WI-700"},
            {"id": "problem-unknown", "state": "unknown", "workItemId": "WI-701"},
        ])
    );
    assert_eq!(catalog["fallbackEntries"], json!([]));
    assert!(has_missing_work_item_document(&report, ACTIVE), "{report}");
    assert_eq!(
        catalog["findings"],
        json!([
            {"workItemId": "repository", "code": "unknown_problem", "path": ".ai/problems/problem-broken.json"},
            {"workItemId": "WI-701", "code": "unknown_problem", "path": ".ai/problems/problem-unknown.json"},
        ])
    );

    let manifest = format!(".ai/work-items/archive/{ARCHIVE}.archive.json");
    let root = attached.path();
    let native_digest_result = || {
        cockpit_repository::governance_integrity_inventory(root, "1.1.4")
            .expect("Rust governance inventory")["archiveDigestFindings"]
            .get(ARCHIVE)
            .expect("archive digest decision")
            .clone()
    };
    assert_eq!(native_digest_result(), Value::Null);
    let mut files = serde_json::Map::new();
    for record in ["contract", "summary", "outcome"] {
        let path = root.join(format!(".ai/work-items/archive/{ARCHIVE}.{record}.json"));
        let digest = Digest::sha256_bytes(&fs::read(path).unwrap());
        files.insert(format!("{record}Digest"), json!(digest.as_str()));
    }
    write_json(root, &manifest, json!({"files": files}));
    assert_eq!(native_digest_result(), Value::Null);
    let outcome_path = root.join(format!(".ai/work-items/archive/{ARCHIVE}.outcome.json"));
    let mut outcome = fs::read(&outcome_path).unwrap();
    outcome.push(b'\n');
    fs::write(outcome_path, outcome).unwrap();
    let expected = json!({
        "workItemId": ARCHIVE,
        "code": "archive_digest_mismatch",
        "path": manifest,
        "severity": "error",
    });
    assert_eq!(native_digest_result(), expected);
    let short_id = "| WI-740 — Legacy registration | Implemented |";
    let orphan = "| WI-741-unregistered | Implemented |";
    let full_id = format!("| {ARCHIVE} | Implemented |");
    let english = "docs/reference/reference-parity.md";
    let japanese = "docs/reference/reference-parity.ja.md";
    let chinese = "docs/reference/reference-parity.zh-CN.md";
    fs::write(root.join(english), format!("{orphan}\n{short_id}\n")).unwrap();
    fs::write(root.join(japanese), format!("{orphan}\n{full_id}\n")).unwrap();
    fs::remove_file(root.join(chinese)).unwrap();
    fs::copy(
        root.join(format!(".ai/work-items/active/{ACTIVE}.contract.json")),
        root.join(format!(".ai/work-items/archive/{ACTIVE}.contract.json")),
    )
    .unwrap();
    let ledger_findings = json!([
        {
            "workItemId": "repository",
            "code": "missing_parity_document",
            "path": chinese,
            "severity": "error",
        },
        {
            "workItemId": "WI-741-unregistered",
            "code": "missing_work_item",
            "path": japanese,
            "severity": "error",
        },
        {
            "workItemId": ACTIVE,
            "code": "duplicate_work_item",
            "path": ".ai/work-items",
            "severity": "error",
        }
    ]);
    let inventory = governance_inventory_batch(root);
    assert_eq!(inventory["ledgerFindings"], ledger_findings);
    assert_eq!(inventory["archiveDigestFindings"][ARCHIVE], expected);

    let empty = tempfile::tempdir().unwrap();
    setup_attached(empty.path());
    let requests = json!({
        "governanceInventory": {"currentRelease": "1.1.4", "includePendingParity": true},
    });
    for (name, value) in [
        ("GITHUB_ACTIONS", "true"),
        ("GITHUB_EVENT_NAME", "pull_request"),
    ] {
        let hosted = projection_batch_in(empty.path(), requests.clone(), |command| {
            command.env_clear().env(name, value);
        });
        assert!(
            hosted["governanceInventory"]
                .get("ordinaryAttachedReport")
                .is_none(),
            "{name}: {hosted}"
        );
    }
    let report = projection_batch_in(empty.path(), requests, |command| {
        command.env_clear();
    })["governanceInventory"]
        .take();
    assert_eq!(report["documentationPolicyState"], "checked");
    assert_eq!(report["currentCycleStart"], Value::Null);
    assert_eq!(report["inventory"], json!([]));
    assert_eq!(report["ordinaryAttachedReport"]["findings"], json!([]));
}

#[test]
fn repository_projection_batch_returns_no_match_for_selected_ordinary_lineage() {
    use cockpit_core::Digest;
    use serde_json::{Value, json};

    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let predecessor = "WI-990103-synthetic-predecessor";
    let repository_id = Digest::sha256_bytes(b"synthetic lineage repository").to_string();
    let prefix = format!(".ai/work-items/archive/{predecessor}");
    let mut files = serde_json::Map::new();
    let archived_record = json!({"workItemId": predecessor, "repositoryId": repository_id});
    for (label, suffix, bytes) in [
        (
            "contract",
            "contract.json",
            serde_json::to_vec(&archived_record).unwrap(),
        ),
        (
            "summary",
            "summary.json",
            serde_json::to_vec(&archived_record).unwrap(),
        ),
        (
            "outcome",
            "outcome.json",
            serde_json::to_vec(&archived_record).unwrap(),
        ),
        (
            "events",
            "events.jsonl",
            format!("{archived_record}\n").into_bytes(),
        ),
    ] {
        let path = root.join(format!("{prefix}.{suffix}"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &bytes).unwrap();
        files.insert(
            format!("{label}Digest"),
            json!(Digest::sha256_bytes(&bytes)),
        );
    }
    write_json(
        root,
        &format!("{prefix}.archive.json"),
        json!({
            "state": "archived",
            "workItemId": predecessor,
            "repositoryId": repository_id,
            "files": files,
        }),
    );
    let recovery_path = PathBuf::from(format!(".ai/decisions/{predecessor}.recovery.json"));
    let before = regular_file_bytes(root);
    let request = json!({
        "retirementReceipts": [],
        "ordinarySuccessors": [{
            "workItemId": predecessor,
            "repositoryId": repository_id,
            "recoveryPath": recovery_path,
            "recovery": {},
        }]
    });
    let mut child = Command::new(env!("CARGO_BIN_EXE_cockpit-retirement-projection"))
        .args(["--repo", repo.path().to_str().unwrap()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stderr.is_empty(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        serde_json::json!({
            "retirementReceipts": {},
            "ordinarySuccessors": {
                (predecessor): null
            }
        })
    );
    let error = cockpit_repository::ordinary_successor_state::read_direct_lineage(
        repo.path(),
        predecessor,
        &repository_id,
        &recovery_path,
    )
    .expect_err("synthetic event omits its required schema version");
    assert!(
        error.contains("invalid Task Outcome event")
            && error.contains("missing field `schemaVersion`"),
        "{error}"
    );
    compare_checked_successor_observations(0, &json!([null]));
    assert_eq!(regular_file_bytes(repo.path()), before);
}

fn compare_checked_successor_observations(index: usize, expected: &serde_json::Value) {
    use cockpit_repository::ordinary_successor_state::{
        CloseRecord, OrdinarySuccessorState, PredecessorBinding, SuccessorEvidence, Verification,
        classify,
    };

    let predecessor = Some(PredecessorBinding::IndependentlyClosed);
    let (binding, evidence) = match index {
        0 | 1 => (
            if index == 0 { None } else { predecessor },
            SuccessorEvidence::Active {
                terminal_markers: false,
                verification: Verification::Absent,
                close: CloseRecord::Absent,
            },
        ),
        19 | 20 => (
            predecessor,
            SuccessorEvidence::Archived {
                archive_bound: true,
                verification: Verification::BoundPassed,
                close: if index == 19 {
                    CloseRecord::Absent
                } else {
                    CloseRecord::BoundVerified
                },
            },
        ),
        103 => (
            predecessor,
            SuccessorEvidence::Retired {
                retirement_and_archive_bound: true,
                close: CloseRecord::Absent,
            },
        ),
        _ => return,
    };
    let actual = classify(binding, evidence).map(|state| match state {
        OrdinarySuccessorState::Pending => "pending",
        OrdinarySuccessorState::Retired => "retired",
        OrdinarySuccessorState::Closed => "closed",
    });
    assert_eq!(
        actual,
        expected.get(0).and_then(serde_json::Value::as_str),
        "case {index}"
    );
}

#[cfg(unix)]
#[test]
fn governance_gate_selected_retirement_route_preserves_legacy_projection() {
    use serde_json::{Value, json};

    let work_item = "WI-990107-synthetic-retirement";
    let repo = tempfile::tempdir().unwrap();
    let mut receipt = synthetic_retirement_projection(repo.path(), work_item);
    let relative = format!(".ai/decisions/{work_item}.retirement.json");
    let receipt_path = repo.path().join(&relative);
    receipt["artifacts"]["extensionMetadata"] =
        json!({"businessNote": "preserved legacy metadata"});
    let query = |receipt: &Value, expected: bool| {
        fs::write(&receipt_path, serde_json::to_vec(receipt).unwrap()).unwrap();
        let digest = cockpit_protocol::digest_json(receipt).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_cockpit-retirement-projection"))
            .arg("--repo")
            .arg(repo.path())
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("run the native selected retirement projection");
        serde_json::to_writer(
            child.stdin.take().unwrap(),
            &json!([{
                "workItemId": work_item, "receiptPath": relative, "receiptDigest": digest,
            }]),
        )
        .unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success() && output.stderr.is_empty(),
            "{output:?}"
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            json!({(work_item): expected}),
        );
    };
    query(&receipt, true);

    let manifest_path = repo
        .path()
        .join(format!(".ai/work-items/archive/{work_item}.archive.json"));
    let mut manifest: Value = serde_json::from_slice(&fs::read(&manifest_path).unwrap()).unwrap();
    manifest["protocolVersion"] = json!(2);
    fs::write(manifest_path, serde_json::to_vec(&manifest).unwrap()).unwrap();
    receipt["archiveManifestDigest"] = json!(cockpit_protocol::digest_json(&manifest).unwrap());
    query(&receipt, false);
}

#[cfg(unix)]
fn synthetic_retirement_projection(root: &Path, work_item: &str) -> serde_json::Value {
    use serde_json::json;

    let successor = "WI-990108-synthetic-retirement-successor";
    let repository_id = "sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
    let digest = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    write_json(
        root,
        ".ai/project.json",
        json!({"repositoryId": repository_id}),
    );

    let contract = json!({
        "protocolVersion": 1,
        "repositoryId": repository_id,
        "workItemId": work_item,
        "intent": "preserve legacy retirement as nonverified",
        "goal": "keep historical status readable",
        "scope": [],
        "outOfScope": [],
        "risk": "low",
        "authority": "fixture",
        "acceptanceCriteria": [],
        "requiredEvidenceClasses": [],
        "baseRevision": "dddddddddddddddddddddddddddddddddddddddd",
        "projectProfileDigest": digest,
        "repositorySnapshotDigest": digest
    });
    let summary = json!({"workItemId": work_item, "repositoryId": repository_id});
    let outcome = json!({"workItemId": work_item, "repositoryId": repository_id});
    let mut artifact_metadata = serde_json::Map::new();
    let mut archive_files = serde_json::Map::new();
    for (suffix, value) in [
        ("contract", &contract),
        ("summary", &summary),
        ("outcome", &outcome),
    ] {
        let relative = format!(".ai/work-items/archive/{work_item}.{suffix}.json");
        let bytes = serde_json::to_vec_pretty(value).unwrap();
        let path = root.join(&relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, &bytes).unwrap();
        let raw_digest = cockpit_core::Digest::sha256_bytes(&bytes).to_string();
        artifact_metadata.insert(
            suffix.to_owned(),
            json!({"path": relative, "digest": raw_digest}),
        );
        archive_files.insert(format!("{suffix}Path"), json!(relative));
        archive_files.insert(format!("{suffix}Digest"), json!(raw_digest));
    }

    let receipt_relative = format!(".ai/decisions/{work_item}.retirement.json");
    let manifest = json!({
        "schemaVersion": 1,
        "workItemId": work_item,
        "repositoryId": repository_id,
        "state": "replaced",
        "files": archive_files,
        "runtimeDigest": digest,
        "retirementDisposition": "replaced",
        "retirementReceiptPath": receipt_relative,
        "closeRequired": false,
        "historicalEvidence": true,
        "successorWorkItemId": successor
    });
    let manifest_digest = cockpit_protocol::digest_json(&manifest)
        .unwrap()
        .to_string();
    write_json(
        root,
        &format!(".ai/work-items/archive/{work_item}.archive.json"),
        manifest,
    );
    let receipt = json!({
        "schemaVersion": 1,
        "decisionId": "work-item-retirement",
        "workItemId": work_item,
        "repositoryId": repository_id,
        "disposition": "replaced",
        "successorWorkItemId": successor,
        "originalBytesPreserved": true,
        "verificationClaim": "not_verified",
        "actor": "agent:fixture",
        "authoritySource": "fixture:legacy-retirement",
        "reason": "preserve ordinary historical status",
        "recordedAt": "2000-01-04T00:00:00Z",
        "runtimeDigest": digest,
        "runtimeVersion": "1.0.1",
        "contractDigest": cockpit_protocol::digest_json(&contract).unwrap().to_string(),
        "summaryDigest": cockpit_protocol::digest_json(&summary).unwrap().to_string(),
        "archiveManifestDigest": manifest_digest,
        "artifacts": artifact_metadata
    });
    write_json(root, &receipt_relative, receipt.clone());
    receipt
}

#[cfg(unix)]
#[test]
fn native_documentation_status_keeps_legacy_retirement_out_of_its_contract() {
    let repo = tempfile::tempdir().unwrap();
    let work_item = "WI-990109-synthetic-retirement-document";
    synthetic_retirement_projection(repo.path(), work_item);
    let documents = repo.path().join("docs/work-items");
    let ledgers = repo.path().join("docs/reference");
    fs::create_dir_all(&documents).unwrap();
    fs::create_dir_all(&ledgers).unwrap();
    for suffix in ["", ".zh-CN", ".ja"] {
        fs::write(
            documents.join(format!("{work_item}{suffix}.md")),
            format!("---\nworkItemId: {work_item}\nstatus: in_progress\n---\n"),
        )
        .unwrap();
        fs::write(
            ledgers.join(format!("reference-parity{suffix}.md")),
            "| Work Item | Status |\n| --- | --- |\n",
        )
        .unwrap();
    }
    let before = regular_file_bytes(repo.path());
    let error = cockpit_repository::check_documentation_status_consistency(repo.path())
        .expect_err("the native documentation status contract remains current-protocol-only");
    assert!(
        error.contains(&format!(
            "{work_item}: missing, corrupt, or unbound retirement receipt"
        )),
        "{error}"
    );
    assert_eq!(regular_file_bytes(repo.path()), before);
}

#[cfg(unix)]
#[test]
fn native_legacy_cutoff_does_not_replace_missing_terminal_evidence() {
    let repo = tempfile::tempdir().unwrap();
    synthetic_terminal_supersession::populate(repo.path());
    fs::remove_file(
        repo.path()
            .join(synthetic_terminal_supersession::SUCCESSOR_VERIFICATION),
    )
    .unwrap();
    let repository_id = synthetic_terminal_supersession::REPOSITORY_ID;
    let project = repo.path().join(".ai/project");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("capabilities.json"),
        serde_json::to_vec(&serde_json::json!({
            "repositoryId": repository_id,
            "operationMappings": {}
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        project.join("documentation-policy.json"),
        serde_json::to_vec(&serde_json::json!({
            "schemaVersion": 2,
            "repositoryId": repository_id,
            "defaultProjection": "derived",
            "requiredModes": [],
            "requiredOperations": [],
            "preserveExistingRegistrations": true,
            "effectiveFromContractCreatedAt": "9999-01-01T00:00:00Z"
        }))
        .unwrap(),
    )
    .unwrap();
    let before = regular_file_bytes(repo.path());
    let error = cockpit_repository::check_documentation_status_consistency(repo.path())
        .expect_err("missing terminal verification cannot be replaced by a date cutoff");
    assert!(error.contains("decisionId"), "{error}");
    assert!(!error.contains("createdAt"), "{error}");
    assert_eq!(regular_file_bytes(repo.path()), before);
}

#[cfg(unix)]
#[test]
fn governance_integrity_rejects_invalid_predecessor_evidence() {
    use synthetic_predecessor_inventory::{CASES, PREDECESSOR, populate};

    assert_eq!(CASES.len(), 13);
    for case in CASES {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path().canonicalize().unwrap();
        populate(&root, case);
        let before = promotion_files::promotion_files(&root);
        assert!(before.links.is_empty(), "{case:?}");
        let expected_event = format!(".ai/work-items/archive/{PREDECESSOR}.events.jsonl");
        let observation =
            cockpit_repository::ordinary_archived_governance_inventory(&root, "9.9.9");
        let Err(error) = observation else {
            panic!("invalid archive reached a report or compatibility path: {case:?}");
        };
        assert!(error.contains(&expected_event), "{case:?}: {error}");
        assert!(
            error.contains("missing field `schemaVersion`"),
            "{case:?}: {error}"
        );
        let after = promotion_files::promotion_files(&root);
        assert_eq!(after.regular, before.regular, "{case:?}");
        assert_eq!(after.links, before.links, "{case:?}");
    }
}

#[test]
fn document_permissions_do_not_create_a_projection_but_exact_ledger_targets_do() {
    let id = "WI-1001-document-boundary";
    let cases = [
        ("src/**/*.rs", false),
        ("docs/**", false),
        ("docs/reference/**", false),
        ("docs/work-items/**", false),
        ("docs/reference/reference-parity*", false),
        ("docs/reference/commands.md", false),
        ("docs/reference/reference-parity.ja.md", true),
        ("docs/work-items/WI-1001-document-boundary.zh-CN.md", true),
        ("docs/work-items/WI-1002-foreign.md", false),
    ];
    for (entry, required) in cases {
        assert_eq!(
            cockpit_repository::documentation_scope_requires_projection(&[entry.to_owned()], id),
            required,
            "{entry}",
        );
    }
    assert!(!cockpit_repository::documentation_scope_requires_projection(&[], id));
}

#[test]
fn exact_ledger_intent_remains_required_in_a_mixed_product_document_scope() {
    let paths = [
        "docs/reference/**".to_owned(),
        "docs/reference/commands.md".to_owned(),
        "docs/reference/reference-parity.md".to_owned(),
    ];
    let item = "WI-1001-document-boundary";
    assert!(!cockpit_repository::documentation_scope_requires_projection(&paths[..2], item));
    assert!(cockpit_repository::documentation_scope_requires_projection(
        &paths, item
    ));
    assert!(cockpit_repository::documentation_scope_requires_projection(
        &paths[2..],
        item
    ));
}

#[test]
fn document_parity_preserves_full_ids_with_or_without_row_labels() {
    use cockpit_verification::parity_inputs::status_rows;

    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    fs::create_dir_all(root.join("docs/reference")).unwrap();
    let first = "WI-990102-synthetic-primary";
    let second = "WI-990102-synthetic-successor";
    for (suffix, state) in [("", "Recovered"), (".zh-CN", "已恢复"), (".ja", "復旧済み")] {
        fs::write(
            root.join(format!("docs/reference/reference-parity{suffix}.md")),
            format!("| {first} | {state} | fixture |\n| {second} | {state} | fixture |\n"),
        )
        .unwrap();
    }
    for with_labels in [false, true] {
        if with_labels {
            for suffix in ["", ".zh-CN", ".ja"] {
                let path = root.join(format!("docs/reference/reference-parity{suffix}.md"));
                let text = fs::read_to_string(&path)
                    .unwrap()
                    .replace(&format!("{first} |"), &format!("{first} — fixture |"))
                    .replace(
                        &format!("{second} |"),
                        &format!("{second} — independent recovery |"),
                    );
                fs::write(path, text).unwrap();
            }
        }
        let before = regular_file_bytes(root);
        let (rows, errors) = status_rows(root).unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        for id in [first, second] {
            assert_eq!(rows[id], ["recovered", "recovered", "recovered"]);
        }
        assert_eq!(regular_file_bytes(root), before);
    }

    let relative = "docs/reference/reference-parity.ja.md";
    let path = root.join(relative);
    let original = fs::read_to_string(&path).unwrap();
    let row = original
        .lines()
        .find(|line| line.contains(&format!("{first} — fixture |")))
        .expect("labeled Japanese parity row");
    fs::write(&path, format!("{original}\n{row}\n")).unwrap();
    let before = regular_file_bytes(root);
    let (rows, errors) = status_rows(root).unwrap();
    assert_eq!(
        errors,
        [format!("{relative}: duplicate parity row for {first}")]
    );
    assert_eq!(rows[first], ["recovered", "recovered", "recovered"]);
    assert_eq!(regular_file_bytes(root), before);

    fs::remove_file(path).unwrap();
    let before = regular_file_bytes(root);
    let (rows, errors) = status_rows(root).unwrap();
    assert_eq!(
        errors,
        [format!(
            "{relative}: parity document must be a regular file"
        )]
    );
    assert_eq!(rows[first], ["recovered", "recovered"]);
    assert_eq!(regular_file_bytes(root), before);
}
