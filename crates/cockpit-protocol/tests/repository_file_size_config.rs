use cockpit_protocol::RepositoryConfig;
use serde_json::json;

#[test]
fn repository_size_policy_is_optional_and_explicit() {
    let base = json!({"protocol_version": 1, "repository_id": "fixture"});
    assert!(serde_json::from_value::<RepositoryConfig>(base.clone()).is_ok());

    let mut enabled = base;
    let policy = json!({
        "source": {"yellow_bytes": 800, "red_bytes": 1000},
        "documentation": {"yellow_bytes": 400, "red_bytes": 500},
        "red_action": "block",
        "debt_baseline": null
    });
    enabled["file_size"] = policy.clone();
    let config =
        serde_json::from_value::<RepositoryConfig>(enabled).expect("accept explicit size policy");
    let encoded = serde_json::to_value(config).unwrap();
    for key in ["source", "documentation", "red_action"] {
        assert_eq!(encoded["file_size"][key], policy[key]);
    }
}
