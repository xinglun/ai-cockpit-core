pub(super) fn assert_unconfirmed_windows_cleanup(report: &serde_json::Value, state: &str) {
    let gate = &report["gates"][0];
    assert_eq!(report["state"], state, "{report}");
    assert_eq!(gate["state"], state, "{report}");
    assert_eq!(gate["failureCode"], "gate_cleanup_unconfirmed", "{report}");
    assert_eq!(gate["cleanupUncertain"], true, "{report}");
    assert!(
        gate["remediation"].as_str().is_some_and(|value| value
            .contains("confirm the previous execution stopped")
            && value.contains("do not replay while cleanup is unconfirmed")),
        "{report}"
    );
    assert!(
        gate["diagnosticPath"]
            .as_str()
            .is_some_and(|value| !value.is_empty()),
        "{report}"
    );
}
