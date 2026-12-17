use super::*;

#[test]
fn observed_workspace_versions_apply_existing_locked_member_and_singularity_validation() {
    let metadata = br#"{"packages":[
        {"name":"cockpit-cli","version":"2.0.0","source":null},
        {"name":"sample-local","version":"2.0.0","source":null}
    ]}"#;
    let lock = r#"
version = 4
[[package]]
name = "cockpit-cli"
version = "2.0.0"
[[package]]
name = "sample-local"
version = "2.0.0"
"#;
    assert_eq!(
        validate_observed_workspace_versions(metadata, lock).unwrap(),
        WorkspaceVersion {
            version: "2.0.0".into(),
            package_count: 2
        },
    );
    let foreign_lock = lock.replace("2.0.0", "1.9.0");
    assert!(
        validate_observed_workspace_versions(metadata, &foreign_lock)
            .unwrap_err()
            .to_string()
            .contains("expected 2.0.0")
    );
    let skew_metadata = br#"{"packages":[
        {"name":"cockpit-cli","version":"2.0.0","source":null},
        {"name":"sample-local","version":"2.0.1","source":null}
    ]}"#;
    let skew_lock = lock.replace(
        "sample-local\"\nversion = \"2.0.0",
        "sample-local\"\nversion = \"2.0.1",
    );
    assert!(
        validate_observed_workspace_versions(skew_metadata, &skew_lock)
            .unwrap_err()
            .to_string()
            .contains("expected 2.0.0")
    );
    assert!(validate_observed_workspace_versions(b"{", lock).is_err());
    assert!(validate_observed_workspace_versions(metadata, "not a lock").is_err());
}

#[test]
fn observed_workspace_versions_refuse_missing_and_duplicate_local_lock_rows() {
    let metadata = br#"{"packages":[{"name":"cockpit-cli","version":"2.0.0","source":null}]}"#;
    let row = "\n[[package]]\nname='cockpit-cli'\nversion='2.0.0'\n";
    for lock in ["package = []".to_owned(), format!("version=4\n{row}{row}")] {
        assert!(validate_observed_workspace_versions(metadata, &lock).is_err());
    }
}
