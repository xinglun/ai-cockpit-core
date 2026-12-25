use super::post_merge_layout_fixture_with_retained;
use crate::outcome_render::{OUTCOME_TRANSPORT_ORIGIN_FIELD, OUTCOME_TRANSPORT_ORIGIN_VERSION};
use crate::resource_lifecycle::{git_json, validate_layout_archive_manifest};
use serde_json::{Value, json};

#[test]
fn native_ordinary_archive_manifest_preserves_legacy_and_rejects_metadata_drift() {
    let (_fixture, root, _worktree, receipt, _runtime) =
        post_merge_layout_fixture_with_retained(3, false, false, false);
    let id = &receipt.work_item_id;
    let revision = &receipt.post_merge_sync.as_ref().unwrap().archive_revision;
    let path = format!(".ai/work-items/archive/{id}.archive.json");
    let original = git_json(&root, revision, &path).unwrap();
    assert_eq!(
        original[OUTCOME_TRANSPORT_ORIGIN_FIELD].as_u64(),
        Some(OUTCOME_TRANSPORT_ORIGIN_VERSION)
    );
    assert_eq!(original.as_object().unwrap().len(), 14);
    let validate =
        |manifest: &Value| validate_layout_archive_manifest(&root, id, revision, manifest);
    validate(&original).expect("exact modern manifest produced by native archive writer");
    let mut legacy = original.clone();
    legacy
        .as_object_mut()
        .unwrap()
        .remove(OUTCOME_TRANSPORT_ORIGIN_FIELD);
    validate(&legacy).expect("legacy exact metadata remains valid");

    for (field, bad_value) in [
        (OUTCOME_TRANSPORT_ORIGIN_FIELD, json!(0)),
        (OUTCOME_TRANSPORT_ORIGIN_FIELD, json!(2)),
        (OUTCOME_TRANSPORT_ORIGIN_FIELD, json!("1")),
        (OUTCOME_TRANSPORT_ORIGIN_FIELD, json!(1.0)),
        (OUTCOME_TRANSPORT_ORIGIN_FIELD, Value::Null),
        ("unknownMetadata", json!(true)),
        ("archivePublicationAuthority", json!({})),
        ("closeRequired", json!(false)),
        ("actorProvenance", json!("unverified")),
    ] {
        let mut manifest = original.clone();
        manifest[field] = bad_value;
        let error = validate(&manifest).expect_err("altered or unsupported metadata is denied");
        assert!(
            error
                .to_string()
                .contains("ordinary archive lifecycle metadata"),
            "{field}: {error}"
        );
    }
    let mut missing = original.clone();
    missing.as_object_mut().unwrap().remove("runtimeVersion");
    assert!(validate(&missing).is_err());
    let mut substituted = missing;
    substituted["foreignRuntimeMetadata"] = original["runtimeVersion"].clone();
    assert_eq!(
        substituted.as_object().unwrap().len(),
        original.as_object().unwrap().len()
    );
    assert!(validate(&substituted).is_err());
    let mut foreign = legacy;
    foreign["unknownMetadata"] = json!(true);
    assert!(validate(&foreign).is_err());
    let mut mutated_map = original;
    mutated_map["files"]["outcomeDigest"] = json!("not the committed byte digest");
    let error =
        validate(&mutated_map).expect_err("the modern marker cannot weaken exact artifact bytes");
    assert!(
        error
            .to_string()
            .contains("exact canonical set of paths and byte digests"),
        "{error}"
    );
}

#[test]
fn native_protected_archive_cannot_be_relabelled_as_origin_only() {
    let (_fixture, root, _worktree, receipt, _runtime) =
        post_merge_layout_fixture_with_retained(4, false, true, false);
    let id = &receipt.work_item_id;
    let revision = &receipt.post_merge_sync.as_ref().unwrap().archive_revision;
    let path = format!(".ai/work-items/archive/{id}.archive.json");
    let mut manifest = git_json(&root, revision, &path).unwrap();
    let contract_path = format!(".ai/work-items/archive/{id}.contract.json");
    let contract_bytes =
        crate::resource_lifecycle::git_blob_bytes(&root, revision, &contract_path).unwrap();
    let contract: cockpit_protocol::Contract = serde_json::from_slice(&contract_bytes).unwrap();
    assert!(contract.task_authorization_policy().unwrap().is_some());
    assert_eq!(
        manifest["files"]["contractDigest"],
        cockpit_core::Digest::sha256_bytes(&contract_bytes).to_string()
    );
    assert_eq!(
        manifest[OUTCOME_TRANSPORT_ORIGIN_FIELD].as_u64(),
        Some(OUTCOME_TRANSPORT_ORIGIN_VERSION)
    );
    assert!(
        manifest
            .as_object_mut()
            .unwrap()
            .remove("archivePublicationAuthority")
            .is_some()
    );
    for remove_origin in [false, true] {
        if remove_origin {
            assert!(
                manifest
                    .as_object_mut()
                    .unwrap()
                    .remove(OUTCOME_TRANSPORT_ORIGIN_FIELD)
                    .is_some()
            );
        }
        let error = validate_layout_archive_manifest(&root, id, revision, &manifest).expect_err(
            "removing authority and optional origin cannot relabel a genuine protected Contract",
        );
        assert!(
            matches!(
                error,
                crate::ObserverError::HistoricalArchiveAuthorityUnavailable { .. }
            ),
            "{error}"
        );
    }
}
