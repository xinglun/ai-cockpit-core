use super::*;

#[test]
fn ordered_prefix_requires_actual_native_publications_and_preserves_routes() {
    let names = [
        "contract_amendment::tests::trusted_activation_custody_recovers_each_exact_durable_prefix",
        "contract_amendment::tests::trusted_activation_custody_does_not_retrofit_no_history_or_task_policy",
    ];
    let gate_id = "ci_hci_activation_publication_prefix";
    let proof_key = "activationPublicationPrefix";
    let proof = PROOF_IMPACT
        .iter()
        .find(|(key, _, _)| *key == proof_key)
        .expect("the actual ordered-prefix rule must run Verus on affected routes");
    assert!(BOUND_FILES.contains(&proof.1.path));
    assert!(proof.2.iter().all(|path| BOUND_FILES.contains(path)));
    assert!(GATES.contains(&(gate_id, &names)));

    let manifest: Value =
        serde_json::from_str(include_str!("../../../../repository_gate_manifest.json")).unwrap();
    let gate = manifest["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gate| gate["id"] == gate_id)
        .unwrap();
    assert!(gate.get("minimumProfile").is_none());
    assert!(
        gate["impactInputs"]
            .as_array()
            .is_some_and(|paths| !paths.is_empty())
    );
    let expected_impact = proof
        .2
        .iter()
        .copied()
        .chain([proof.1.path, MANIFEST])
        .chain([
            "crates/cockpit-repository/src/lifecycle/**",
            "crates/cockpit-repository/src/contract_amendment/**",
        ])
        .collect::<BTreeSet<_>>();
    let actual_impact = gate["impactInputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(actual_impact, expected_impact);
    assert_eq!(
        gate["command"],
        json!([
            "cargo",
            "test",
            "--locked",
            "--offline",
            "-p",
            "cockpit-repository",
            "--lib",
            "trusted_activation_custody_"
        ])
    );
    let paths = |paths: &[&str]| paths.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>();
    let own = [
        "crates/cockpit-repository/src/contract_amendment/activation_publication_rule.rs",
        proof.1.path,
    ];
    for path in own {
        let selected = selected_proofs(Route::Quality, Some(&paths(&[path])));
        assert_eq!(
            selected.iter().map(|(key, _)| *key).collect::<Vec<_>>(),
            [proof_key]
        );
    }
    let amended = paths(&["crates/cockpit-repository/src/contract_amendment.rs"]);
    let selected = selected_proofs(Route::Quality, Some(&amended));
    assert!(selected.iter().any(|(key, _)| *key == proof_key));
    assert!(selected.iter().any(|(key, _)| *key == "preparedStart"));
    let lifecycle = paths(&["crates/cockpit-repository/src/lifecycle.rs"]);
    let selected = selected_proofs(Route::Quality, Some(&lifecycle));
    for key in [
        "activationPublicationPrefix",
        "preparedStart",
        "verificationRestart",
    ] {
        assert!(selected.iter().any(|(selected, _)| *selected == key));
    }
    assert_eq!(
        selected_proofs(Route::Release, Some(&[])).len(),
        PROOF_IMPACT.len()
    );

    let mut result = gate.clone();
    result["state"] = json!("passed");
    result["exitCode"] = json!(0);
    let mut receipt = json!({
        "gates":[result], "route":{"requiredGateIds":[gate_id]}, "launchedGateIds":[]
    });
    assert!(passed_gate(&receipt, &manifest, gate_id).is_err());
    receipt["launchedGateIds"] = json!([gate_id]);
    assert!(passed_gate(&receipt, &manifest, gate_id).is_ok());
    let listed = names
        .iter()
        .map(|name| format!("{name}: test\n"))
        .collect::<String>();
    assert!(check_inventory(gate_id, &names, &listed, "").is_ok());
    assert!(check_inventory(gate_id, &names, "", "").is_err());
    assert!(check_inventory(gate_id, &names, &listed, &listed).is_err());
}
