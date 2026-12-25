#[path = "support/unbound_verification_fixture.rs"]
mod unbound_verification_fixture;
use cockpit_repository as repository;
#[path = "support/selected_lineage_fixture.rs"]
mod fixture;

use cockpit_core::Digest;
use cockpit_repository::record_selected_successor_lineage_recovery;
use fixture::{aggregate, complete_resource_work_item, repository, runtime};
use serde_json::{Value, json};
use std::fs;

#[test]
fn selected_lineage_recovery_is_append_only_and_rejects_tampering() {
    let directory = repository();
    let root = "WI-SELECTED-LINEAGE-ROOT";
    let middle = "WI-SELECTED-LINEAGE-MIDDLE";
    let leaf = "WI-SELECTED-LINEAGE-LEAF";
    complete_resource_work_item(directory.path(), root);
    complete_resource_work_item(directory.path(), middle);
    complete_resource_work_item(directory.path(), leaf);

    let receipt = aggregate(directory.path(), root, middle, leaf);
    let recorded =
        record_selected_successor_lineage_recovery(directory.path(), root, &receipt, &runtime())
            .expect("record valid selected lineage");
    assert_eq!(recorded, receipt);
    let aggregate_path = directory.path().join(format!(
        ".ai/decisions/{root}.selected-successor-lineage-recovery.json"
    ));
    let original = fs::read(&aggregate_path).expect("aggregate bytes");
    record_selected_successor_lineage_recovery(directory.path(), root, &receipt, &runtime())
        .expect("replay is idempotent");
    assert_eq!(fs::read(&aggregate_path).expect("replayed bytes"), original);

    let mut next_runtime = runtime();
    next_runtime.runtime_digest = Digest::sha256_bytes(b"next selected-lineage test Runtime");
    let mut next_receipt = receipt.clone();
    next_receipt["runtimeDigest"] = json!(next_runtime.runtime_digest);
    let next_digest = cockpit_protocol::digest_json(&next_receipt).expect("new aggregate digest");
    let next_hex = next_digest.as_str().strip_prefix("sha256:").unwrap();
    let next_path = directory.path().join(format!(
        ".ai/decisions/{root}.selected-successor-lineage-recovery.{next_hex}.json"
    ));
    assert!(!next_path.exists());

    let unreadable_canonical = b"{ not a valid lineage record";
    fs::write(&aggregate_path, unreadable_canonical).unwrap();
    let rejected = record_selected_successor_lineage_recovery(
        directory.path(),
        root,
        &next_receipt,
        &next_runtime,
    );
    assert!(
        rejected.is_err(),
        "an unusable canonical record is not an absent record"
    );
    assert_eq!(fs::read(&aggregate_path).unwrap(), unreadable_canonical);
    assert!(
        !next_path.exists(),
        "unusable canonical record must not be used as permission for alternate publication"
    );
    fs::write(&aggregate_path, &original).unwrap();

    let foreign_bytes = serde_json::to_vec_pretty(&receipt).unwrap();
    fs::write(&next_path, &foreign_bytes).unwrap();
    let rejected = record_selected_successor_lineage_recovery(
        directory.path(),
        root,
        &next_receipt,
        &next_runtime,
    );
    assert!(
        rejected.is_err(),
        "digest-named receipt must not replace a foreign record"
    );
    assert_eq!(fs::read(&next_path).unwrap(), foreign_bytes);
    assert_eq!(fs::read(&aggregate_path).unwrap(), original);
    fs::remove_file(&next_path).unwrap();
    #[cfg(unix)]
    {
        let displaced = directory.path().join("foreign-selected-lineage.json");
        let displaced_bytes = serde_json::to_vec_pretty(&next_receipt).unwrap();
        fs::write(&displaced, &displaced_bytes).unwrap();
        std::os::unix::fs::symlink(&displaced, &next_path).unwrap();
        let rejected = record_selected_successor_lineage_recovery(
            directory.path(),
            root,
            &next_receipt,
            &next_runtime,
        );
        assert!(
            rejected.is_err(),
            "digest-named replay must reject symlinks"
        );
        assert!(
            fs::symlink_metadata(&next_path)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(&displaced).unwrap(), displaced_bytes);
        assert_eq!(fs::read(&aggregate_path).unwrap(), original);
        fs::remove_file(&next_path).unwrap();
    }
    assert_eq!(
        record_selected_successor_lineage_recovery(
            directory.path(),
            root,
            &next_receipt,
            &next_runtime,
        )
        .expect("append a bound aggregate from a different current Runtime"),
        next_receipt
    );
    let next_bytes = fs::read(&next_path).expect("digest-named aggregate");
    record_selected_successor_lineage_recovery(
        directory.path(),
        root,
        &next_receipt,
        &next_runtime,
    )
    .expect("digest-named exact replay is idempotent");
    assert_eq!(fs::read(&next_path).unwrap(), next_bytes);
    assert_eq!(fs::read(&aggregate_path).unwrap(), original);

    let root_contract_path = directory
        .path()
        .join(format!(".ai/work-items/archive/{root}.contract.json"));
    let original_contract = fs::read(&root_contract_path).unwrap();
    let mut protected: Value = serde_json::from_slice(&original_contract).unwrap();
    protected["governanceProfile"]["taskAuthorization"] = json!({
        "schemaVersion": 1, "agentActor": "agent:fixture", "authoritySource": "conversation:fixture",
        "allowedActions": ["run_verification"], "closeoutActions": [], "publicTarget": null
    });
    fs::write(
        &root_contract_path,
        serde_json::to_vec_pretty(&protected).unwrap(),
    )
    .unwrap();
    let denied =
        record_selected_successor_lineage_recovery(directory.path(), root, &receipt, &runtime())
            .unwrap_err();
    assert!(
        denied
            .to_string()
            .contains("task_authorization_caller_required"),
        "{denied}"
    );
    assert_eq!(fs::read(&aggregate_path).unwrap(), original);
    fs::write(root_contract_path, original_contract).unwrap();

    let tampered_path = directory
        .path()
        .join(format!(".ai/work-items/archive/{middle}.summary.json"));
    let mut tampered = fs::read(&tampered_path).expect("summary bytes");
    tampered.extend_from_slice(b"\n");
    fs::write(&tampered_path, tampered).expect("tamper summary");
    let error =
        record_selected_successor_lineage_recovery(directory.path(), root, &receipt, &runtime())
            .expect_err("tampered immutable node must fail closed");
    assert!(error.to_string().contains("digest"));
    assert_eq!(
        fs::read(&aggregate_path).expect("preserved aggregate"),
        original
    );
}
