#[path = "common/synthetic_legacy_terminal_matrix.rs"]
mod synthetic_legacy_terminal_matrix;
#[path = "common/synthetic_promotion_documents.rs"]
mod synthetic_promotion_documents;

#[path = "common/promotion_files.rs"]
mod promotion_files;
use promotion_files::regular_file_bytes;

use cockpit_core::Digest;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Component, Path},
    process::{Command, Output},
};

const ITEM: &str = "WI-987a-promotion-input";
const REPOSITORY: &str = "synthetic-repository";

fn put(root: &Path, path: &str, value: Value) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, serde_json::to_vec_pretty(&value).unwrap()).unwrap();
}

fn fixture() -> tempfile::TempDir {
    let repo = tempfile::tempdir().unwrap();
    let root = repo.path();
    let contract = format!(".ai/work-items/archive/{ITEM}.contract.json");
    put(
        root,
        ".ai/project.json",
        json!({"repositoryId": REPOSITORY}),
    );
    put(
        root,
        &contract,
        json!({
            "repositoryId": REPOSITORY,
            "workItemId": ITEM,
            "baseRevision": "synthetic-base"
        }),
    );
    let digest = Digest::sha256_bytes(&fs::read(root.join(&contract)).unwrap());
    put(
        root,
        &format!(".ai/work-items/archive/{ITEM}.archive.json"),
        json!({
            "state": "archived",
            "workItemId": ITEM,
            "files": {"contractPath": contract, "contractDigest": digest}
        }),
    );
    put(
        root,
        &format!(".ai/evidence/{ITEM}.verification.json"),
        json!({
            "repositoryId": REPOSITORY,
            "workItemId": ITEM,
            "passed": true,
            "receipt": {"repositoryId": REPOSITORY, "workItemId": ITEM, "passed": true}
        }),
    );
    put(root, &format!(".ai/decisions/{ITEM}.close.json"), json!({}));
    repo
}

fn validate(root: &Path, item: &str) -> Output {
    let binary = env!("CARGO_BIN_EXE_cockpit-promotion-evidence-input");
    Command::new(binary).arg(root).arg(item).output().unwrap()
}

fn assert_rejected(root: &Path, item: &str, diagnostic: &str) {
    let output = validate(root, item);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains(diagnostic),
        "{output:?}"
    );
}

#[test]
fn returns_only_validated_input_bindings_and_keeps_close_bytes_for_later_validation() {
    let repo = fixture();
    let root = repo.path();
    let contract = format!(".ai/work-items/archive/{ITEM}.contract.json");
    let close = format!(".ai/decisions/{ITEM}.close.json");
    let before = fs::read_to_string(root.join(&close)).unwrap();
    let output = validate(root, ITEM);
    assert!(output.status.success(), "{output:?}");
    let input: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        input,
        json!({
            "repositoryId": REPOSITORY,
            "baseRevision": "synthetic-base",
            "contractPath": contract,
            "contractDigest": Digest::sha256_bytes(&fs::read(root.join(&contract)).unwrap()),
            "contractJson": fs::read_to_string(root.join(&contract)).unwrap(),
            "evidencePath": format!(".ai/evidence/{ITEM}.verification.json"),
            "closePath": close,
            "closeJson": before
        })
    );
    assert_eq!(fs::read_to_string(root.join(&close)).unwrap(), before);
}

#[test]
fn rejects_invalid_identifiers_and_preserves_input_failure_order() {
    let repo = fixture();
    let root = repo.path();
    let archive = format!(".ai/work-items/archive/{ITEM}.archive.json");
    let close = format!(".ai/decisions/{ITEM}.close.json");
    assert_rejected(root, "WI-987a", "invalid Work Item ID");
    put(root, &archive, json!({"state": "pending"}));
    fs::remove_file(root.join(&close)).unwrap();
    assert_rejected(
        root,
        ITEM,
        &format!("{close}: must be a regular non-symlink file"),
    );
    put(root, &close, json!({}));
    assert_rejected(root, ITEM, "archive identity or state mismatch");
}

#[test]
fn rejects_duplicate_fields_and_preserves_raw_contract_digest_binding() {
    let repo = fixture();
    let root = repo.path();
    let relative = format!(".ai/work-items/archive/{ITEM}.contract.json");
    let path = root.join(relative);
    let mut bytes = fs::read(&path).unwrap();
    bytes.push(b'\n');
    fs::write(&path, bytes).unwrap();
    assert_rejected(root, ITEM, "archive Contract digest mismatch");
    let close = format!(".ai/decisions/{ITEM}.close.json");
    fs::write(root.join(&close), br#"{"nested":{"field":1,"field":2}}"#).unwrap();
    assert_rejected(root, ITEM, "duplicate");
}

#[test]
fn rejects_nonpassing_or_foreign_verification_receipts() {
    let repo = fixture();
    let root = repo.path();
    let relative = format!(".ai/evidence/{ITEM}.verification.json");
    put(
        root,
        &relative,
        json!({
            "repositoryId": REPOSITORY,
            "workItemId": ITEM,
            "passed": true,
            "receipt": {"repositoryId": "foreign", "workItemId": ITEM, "passed": true}
        }),
    );
    assert_rejected(
        root,
        ITEM,
        "verification receipt identity or result mismatch",
    );
    put(
        root,
        &relative,
        json!({
            "repositoryId": REPOSITORY,
            "workItemId": ITEM,
            "passed": "true"
        }),
    );
    assert_rejected(root, ITEM, "verification evidence is not passing");
}

fn close_candidates(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-promotion-evidence-input"))
        .arg(root)
        .arg("--closed-candidates")
        .env("PATH", "")
        .output()
        .unwrap()
}

#[test]
fn discovers_regular_close_candidates_in_name_order_without_certifying_them() {
    let repository = tempfile::tempdir().unwrap();
    let root = repository.path();
    let missing = close_candidates(root);
    assert!(missing.status.success(), "{missing:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&missing.stdout).unwrap(),
        json!([])
    );

    let decisions = root.join(".ai/decisions");
    fs::create_dir_all(&decisions).unwrap();
    for name in [
        "WI-2-second.close.json",
        "WI-11a-earlier.close.json",
        "WI-12-invalid-UPPER.close.json",
        "WI-11a-earlier.recovery.json",
        "unrelated.close.json",
    ] {
        fs::write(decisions.join(name), "not JSON or evidence\n").unwrap();
    }
    let found = close_candidates(root);
    assert!(found.status.success(), "{found:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&found.stdout).unwrap(),
        json!(["WI-11a-earlier", "WI-2-second"])
    );
    assert_eq!(
        fs::read_to_string(decisions.join("WI-2-second.close.json")).unwrap(),
        "not JSON or evidence\n"
    );
}

#[test]
fn rejects_first_nonregular_candidate_even_if_its_identifier_is_invalid() {
    let repository = tempfile::tempdir().unwrap();
    let decisions = repository.path().join(".ai/decisions");
    fs::create_dir_all(decisions.join("WI-3-later.close.json")).unwrap();
    fs::create_dir(decisions.join("WI-1-INVALID.close.json")).unwrap();
    let output = close_candidates(repository.path());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    let diagnostic = String::from_utf8(output.stderr).unwrap();
    assert!(
        diagnostic.contains("WI-1-INVALID.close.json"),
        "{diagnostic}"
    );
    assert!(
        diagnostic.contains("must be a regular non-symlink file"),
        "{diagnostic}"
    );
}

fn select_closed(root: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cockpit-promotion-evidence-input"))
        .arg(root)
        .arg("--closed-selection")
        .env("PATH", "")
        .output()
        .unwrap()
}

fn closed_selection_fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    put(
        root.path(),
        ".ai/project.json",
        json!({"repositoryId": REPOSITORY}),
    );
    for (id, contract) in [
        ("WI-2-ordinary", Some(json!({"scope": ["src/**"]}))),
        ("WI-11-docs", Some(json!({"mode": "docs"}))),
        (
            "WI-3-scope",
            Some(json!({"scope": ["./docs/**/reference-parity.?a.md"]})),
        ),
        ("WI-7-missing-contract", None),
        ("WI-8-registered", Some(json!({}))),
    ] {
        put(
            root.path(),
            &format!(".ai/decisions/{id}.close.json"),
            json!({}),
        );
        if let Some(contract) = contract {
            put(
                root.path(),
                &format!(".ai/work-items/archive/{id}.contract.json"),
                contract,
            );
        }
    }
    let parity = root.path().join("docs/reference");
    fs::create_dir_all(&parity).unwrap();
    fs::write(
        parity.join("reference-parity.md"),
        "| WI-8 | Implemented |\n",
    )
    .unwrap();
    root
}

#[test]
fn selects_projects_ordinary_archives_in_sorted_order() {
    let root = closed_selection_fixture();
    let before = regular_file_bytes(root.path());
    let output = select_closed(root.path());
    assert_eq!(regular_file_bytes(root.path()), before);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({
            "state": "native", "value": {
                "workItems": ["WI-11-docs", "WI-3-scope", "WI-7-missing-contract", "WI-8-registered"],
                "excludedBeforePolicyEffectiveAt": 0
            }
        })
    );
}

#[test]
fn closed_selection_accepts_python_non_finite_metadata_without_legacy_fallback() {
    let root = tempfile::tempdir().unwrap();
    let decisions = root.path().join(".ai/decisions");
    fs::create_dir_all(&decisions).unwrap();
    fs::write(
        root.path().join(".ai/project.json"),
        r#"{"repositoryId":"synthetic-repository","legacyMetadata":NaN}"#,
    )
    .unwrap();
    fs::write(decisions.join("WI-1-current.close.json"), "{}\n").unwrap();

    let output = select_closed(root.path());
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({
            "state": "native",
            "value": {
                "workItems": ["WI-1-current"],
                "excludedBeforePolicyEffectiveAt": 0
            }
        })
    );
}

#[test]
fn projection_policy_diagnostics_stay_ahead_of_candidate_contract_errors() {
    let root = closed_selection_fixture();
    put(
        root.path(),
        ".ai/project/documentation-policy.json",
        json!({"schemaVersion": 3}),
    );
    put(
        root.path(),
        ".ai/work-items/archive/WI-11-docs.contract.json",
        json!({"mode": 1}),
    );
    let output = select_closed(root.path());
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(output.stdout.is_empty(), "{output:?}");
    assert_eq!(
        String::from_utf8(output.stderr).unwrap(),
        ".ai/project/documentation-policy.json: unsupported schemaVersion\n"
    );
}

#[test]
fn selection_excludes_bound_recovery_before_counting_policy_dates() {
    let root = closed_selection_fixture();
    let old = "2025-12-31T23:59:59Z";
    let current = "2026-01-01T00:00:00Z";
    put(
        root.path(),
        ".ai/project/documentation-policy.json",
        json!({
            "schemaVersion": 2, "repositoryId": REPOSITORY, "defaultProjection": "required",
            "requiredModes": [], "requiredOperations": [], "preserveExistingRegistrations": false,
            "effectiveFromContractCreatedAt": current
        }),
    );
    put(
        root.path(),
        ".ai/project/capabilities.json",
        json!({
            "repositoryId": REPOSITORY, "operationMappings": {}
        }),
    );
    for (id, date) in [
        ("WI-11-docs", old),
        ("WI-2-ordinary", old),
        ("WI-3-scope", current),
        ("WI-8-registered", current),
    ] {
        put(
            root.path(),
            &format!(".ai/work-items/archive/{id}.contract.json"),
            json!({"createdAt": date}),
        );
    }
    put(
        root.path(),
        ".ai/decisions/WI-11-docs.recovery.json",
        json!({
            "schemaVersion": 1, "workItemId": "WI-11-docs", "predecessorWorkItemId": "WI-11-docs",
            "successorWorkItemId": "WI-5-inert", "repositoryId": REPOSITORY,
            "decision": "successor", "reason": "selection-only fixture", "evidenceRefs": ["unavailable"]
        }),
    );
    let output = select_closed(root.path());
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({
            "state": "native", "value": {
                "workItems": ["WI-3-scope", "WI-7-missing-contract", "WI-8-registered"],
                "excludedBeforePolicyEffectiveAt": 1
            }
        })
    );
}

#[test]
fn selects_scope_with_legacy_character_class() {
    let root = closed_selection_fixture();
    put(
        root.path(),
        ".ai/work-items/archive/WI-3-scope.contract.json",
        json!({
            "scope": ["docs/reference/reference-parity.[jz]a.md"]
        }),
    );
    let output = select_closed(root.path());
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({"state": "native", "value": {
            "workItems": ["WI-11-docs", "WI-3-scope", "WI-7-missing-contract", "WI-8-registered"],
            "excludedBeforePolicyEffectiveAt": 0
        }})
    );
}

#[test]
fn selects_on_legacy_iso_effective_date_and_rejects_naive_timestamps() {
    let root = closed_selection_fixture();
    let path = ".ai/project/documentation-policy.json";
    let mut policy = json!({
        "schemaVersion": 2, "repositoryId": REPOSITORY, "defaultProjection": "required",
        "requiredModes": [], "requiredOperations": [], "preserveExistingRegistrations": false,
        "effectiveFromContractCreatedAt": "2026W011T000000Z"
    });
    put(root.path(), path, policy.clone());
    put(
        root.path(),
        ".ai/project/capabilities.json",
        json!({
            "repositoryId": REPOSITORY, "operationMappings": {}
        }),
    );
    for (id, date) in [
        ("WI-11-docs", "20251228T235959,9999999Z"),
        ("WI-2-ordinary", "2025-12-29T00:00:00Z"),
        ("WI-3-scope", "2025-12-29🌿01:00+0100"),
        ("WI-8-registered", "2025-12-29T00Z"),
    ] {
        put(
            root.path(),
            &format!(".ai/work-items/archive/{id}.contract.json"),
            json!({"createdAt": date}),
        );
    }
    let output = select_closed(root.path());
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({
            "state": "native", "value": {
                "workItems": ["WI-2-ordinary", "WI-3-scope", "WI-7-missing-contract", "WI-8-registered"],
                "excludedBeforePolicyEffectiveAt": 1
            }
        })
    );
    policy["effectiveFromContractCreatedAt"] = json!("20260101T000000");
    put(root.path(), path, policy);
    let rejected = select_closed(root.path());
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert_eq!(
        String::from_utf8(rejected.stderr).unwrap(),
        ".ai/project/documentation-policy.json: effectiveFromContractCreatedAt: timestamp must include a timezone\n"
    );
}

#[test]
fn rejects_malformed_policy_json_with_the_legacy_location() {
    let root = closed_selection_fixture();
    let file = root.path().join(".ai/project/documentation-policy.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    for (input, diagnostic) in [
        (
            "{broken",
            "Expecting property name enclosed in double quotes: line 1 column 2 (char 1)",
        ),
        (
            "{\n  \"é\" 1}",
            "Expecting ':' delimiter: line 2 column 7 (char 8)",
        ),
        ("{}", "unsupported schemaVersion"),
    ] {
        fs::write(&file, input).unwrap();
        let rejected = select_closed(root.path());
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        assert!(rejected.stdout.is_empty(), "{rejected:?}");
        assert!(
            String::from_utf8(rejected.stderr)
                .unwrap()
                .contains(diagnostic),
            "{input}"
        );
    }
}

#[test]
fn legacy_terminal_matrix_checks_synthetic_receipts_without_writes() {
    use synthetic_legacy_terminal_matrix::{cases, materialize};
    use synthetic_promotion_documents::WORK_ITEM;

    let cases = cases();
    assert_eq!(cases.len(), 44);
    assert_eq!(cases.iter().filter(|case| case.accepts()).count(), 3);
    let names: BTreeSet<_> = cases.iter().map(|case| format!("{case:?}")).collect();
    assert_eq!(names.len(), cases.len());
    for case in cases {
        let repo = tempfile::tempdir().unwrap();
        let root = repo.path();
        let (files, expected) = materialize(case);
        for (path, contents) in files {
            assert!(path.starts_with(".ai"));
            assert!(
                path.components()
                    .all(|part| matches!(part, Component::Normal(_)))
            );
            let target = root.join(path);
            fs::create_dir_all(target.parent().unwrap()).unwrap();
            fs::write(target, contents).unwrap();
        }
        let before = regular_file_bytes(root);
        let output = Command::new(env!("CARGO_BIN_EXE_cockpit-promotion-evidence-input"))
            .arg(root)
            .args([WORK_ITEM, "--terminal"])
            .output()
            .unwrap();
        assert_eq!(
            regular_file_bytes(root),
            before,
            "{case:?} changed fixture files"
        );
        if case.accepts() {
            assert_eq!(output.status.code(), Some(0), "{case:?}: {output:?}");
            assert_eq!(
                serde_json::from_slice::<Value>(&output.stdout).unwrap(),
                expected,
                "{case:?}"
            );
        } else {
            assert_eq!(output.status.code(), Some(1), "{case:?}: {output:?}");
            assert!(output.stdout.is_empty(), "{case:?}: {output:?}");
            let error: Value = serde_json::from_slice(&output.stderr).unwrap();
            assert!(
                error["message"]
                    .as_str()
                    .is_some_and(|message| !message.is_empty()),
                "{case:?}"
            );
        }
    }
}

#[test]
fn configured_empty_decisions_selects_nothing_without_writes() {
    let root = tempfile::tempdir().unwrap();
    put(
        root.path(),
        ".ai/project.json",
        json!({"repositoryId": REPOSITORY}),
    );
    fs::create_dir_all(root.path().join(".ai/decisions")).unwrap();
    let before = regular_file_bytes(root.path());
    let output = select_closed(root.path());
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        serde_json::from_slice::<Value>(&output.stdout).unwrap(),
        json!({"state": "native", "value": {
            "workItems": [], "excludedBeforePolicyEffectiveAt": 0
        }})
    );
    assert_eq!(regular_file_bytes(root.path()), before);
}

#[test]
fn projection_policy_defaults_explicit_binding_and_foreign_rejection() {
    let root = tempfile::tempdir().unwrap();
    put(
        root.path(),
        ".ai/project.json",
        json!({"repositoryId": REPOSITORY}),
    );
    let read = || validate(root.path(), "--projection-policy");
    let defaults = read();
    assert!(defaults.status.success(), "{defaults:?}");
    let value: Value = serde_json::from_slice(&defaults.stdout).unwrap();
    assert_eq!(value["state"], "native");
    assert_eq!(value["value"]["preserveExistingRegistrations"], true);
    assert!(
        value["value"]["requiredModes"]
            .as_array()
            .unwrap()
            .contains(&json!("release"))
    );
    assert!(
        value["value"]["requiredOperations"]
            .as_array()
            .unwrap()
            .contains(&json!("release.publish"))
    );

    let path = ".ai/project/documentation-policy.json";
    let mut policy = json!({
        "schemaVersion": 1, "repositoryId": REPOSITORY, "defaultProjection": "derived",
        "requiredModes": ["release"], "requiredOperations": ["release.publish"],
        "preserveExistingRegistrations": true
    });
    put(root.path(), path, policy.clone());
    put(
        root.path(),
        ".ai/project/capabilities.json",
        json!({
            "repositoryId": REPOSITORY, "operationMappings": {"release.publish": ["release"]}
        }),
    );
    let explicit = read();
    assert!(explicit.status.success(), "{explicit:?}");
    let value: Value = serde_json::from_slice(&explicit.stdout).unwrap();
    assert_eq!(value["state"], "native");
    assert_eq!(value["value"]["requiredModes"], json!(["release"]));
    assert_eq!(
        value["value"]["requiredOperations"],
        json!(["release.publish"])
    );

    policy["repositoryId"] = json!("foreign");
    put(root.path(), path, policy);
    let before = regular_file_bytes(root.path());
    let rejected = read();
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    assert!(rejected.stdout.is_empty(), "{rejected:?}");
    assert!(
        String::from_utf8_lossy(&rejected.stderr).contains("repository identity mismatch"),
        "{rejected:?}"
    );
    assert_eq!(regular_file_bytes(root.path()), before);
}
