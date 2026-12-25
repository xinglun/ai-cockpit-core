use super::*;

fn keys(route: Route, paths: Option<&[&str]>) -> Vec<&'static str> {
    let owned = paths.map(|items| {
        items
            .iter()
            .map(|path| (*path).to_owned())
            .collect::<Vec<_>>()
    });
    selected_proofs(route, owned.as_deref())
        .into_iter()
        .map(|(key, _)| key)
        .collect()
}

fn git(source: &Path, args: &[&str]) -> String {
    String::from_utf8(
        tested_impact_revision_git::git_read(source, args).expect("fixture Git command"),
    )
    .unwrap()
    .trim()
    .to_owned()
}

fn commit(source: &Path, file: &str, value: &str) -> String {
    let path = source.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, value).unwrap();
    git(source, &["add", "--", file]);
    git(source, &["commit", "-qm", "fixture change"]);
    git(source, &["rev-parse", "HEAD"])
}

fn repository() -> tempfile::TempDir {
    let directory = tempfile::tempdir().unwrap();
    git(directory.path(), &["init", "-q", "-b", "base"]);
    git(directory.path(), &["config", "user.name", "Fixture"]);
    git(
        directory.path(),
        &["config", "user.email", "fixture@example.invalid"],
    );
    git(directory.path(), &["config", "commit.gpgsign", "false"]);
    git(
        directory.path(),
        &["config", "core.hooksPath", ".git/no-fixture-hooks"],
    );
    directory
}

fn check_registered_evidence(manifest: &Value, roots: &BTreeSet<String>) -> Result<()> {
    validate_registration_inventory(manifest, roots, GATES, PROOF_IMPACT, BOUND_FILES)
}

fn current_manifest() -> Value {
    serde_json::from_str(include_str!("../../../../repository_gate_manifest.json")).unwrap()
}

fn registered_fixture_roots() -> BTreeSet<String> {
    PROOF_IMPACT
        .iter()
        .map(|(_, proof, _)| proof.path.to_owned())
        .collect()
}

#[test]
fn source_custody_includes_a_newly_extracted_module() {
    let repo = repository();
    let root = repo.path().canonicalize().unwrap();
    let extracted = "crates/cockpit-repository/src/lifecycle/start.rs";
    for path in BOUND_FILES.iter().copied().chain([extracted]) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, format!("bound fixture: {path}")).unwrap();
    }
    git(&root, &["add", "."]);
    git(&root, &["commit", "-qm", "bound source fixture"]);
    let revision = git(&root, &["rev-parse", "HEAD"]);
    let proof = bind_source(&root, &revision).expect("bind clean tracked modules");
    assert!(proof.contains_key(extracted));
    assert_eq!(
        keys(Route::Quality, Some(&[extracted])),
        keys(Route::Quality, None)
    );
    fs::write(root.join(extracted), b"different worktree content").unwrap();
    let error = bind_source(&root, &revision).expect_err("worktree drift must fail closed");
    assert!(error.to_string().contains(extracted), "{error}");
}

#[test]
fn environment_drift_record_rule_selects_its_own_proof_only() {
    let path = "crates/cockpit-repository/src/environment_drift_record_rule.rs";
    assert_eq!(
        keys(Route::Quality, Some(&[path])),
        ["environmentDriftRecord"]
    );
}

#[test]
fn mcp_input_custody_refuses_same_path_worktree_drift() {
    let moved = [
        "crates/cockpit-mcp/src/wire.rs",
        "crates/cockpit-interface/src/mcp_input.rs",
        "crates/cockpit-interface/src/mcp_input/work_item_start.rs",
        PROTOCOL_TASK_AUTHORIZATION,
    ];
    let repo = repository();
    let root = repo.path().canonicalize().unwrap();
    let committed_bytes = |path: &str| format!("committed fixture: {path}\n");
    for path in BOUND_FILES.iter().copied().chain(moved) {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, committed_bytes(path)).unwrap();
    }
    git(&root, &["add", "--", "."]);
    git(&root, &["commit", "-qm", "tested MCP input fixture"]);
    let revision = git(&root, &["rev-parse", "HEAD"]);

    for path in moved {
        assert_eq!(
            keys(Route::Quality, Some(&[path])),
            keys(Route::Quality, None)
        );
        fs::write(root.join(path), b"uncommitted replacement\n").unwrap();
        let error = match bind_source(&root, &revision) {
            Ok(_) => panic!("HCI accepted uncommitted bytes at {path}"),
            Err(error) => error,
        };
        assert_eq!(
            error.to_string(),
            format!("{path}: worktree and tested commit differ")
        );
        fs::write(root.join(path), committed_bytes(path)).unwrap();
    }

    let clean = bind_source(&root, &revision).unwrap();
    for path in moved {
        let digest = format!("sha256:{:x}", Sha256::digest(committed_bytes(path)));
        assert_eq!(clean.get(path), Some(&digest), "{path}");
    }
}

#[test]
fn exact_tree_requires_every_top_level_formal_root_to_be_enrolled() {
    let repo = repository();
    let root = repo.path();
    let expected = registered_fixture_roots();
    for path in &expected {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "proof fixture bytes").unwrap();
    }
    for path in [
        "crates/new/tests/formal/support/helper.rs",
        "crates/new/tests/formal/README.md",
        "crates/new/examples/formal/example.rs",
        "tests/formal/not_a_crate_proof.rs",
    ] {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "non-root fixture bytes").unwrap();
    }
    git(root, &["add", "--", "."]);
    git(
        root,
        &[
            "commit",
            "-qm",
            "exact enrolled roots and intentional non-roots",
        ],
    );
    let baseline = git(root, &["rev-parse", "HEAD"]);
    let found = committed_proof_roots(root, &baseline).unwrap();
    assert_eq!(found, expected);
    check_registered_evidence(&current_manifest(), &found).unwrap();

    let added = "crates/new/tests/formal/unenrolled.rs";
    let candidate = commit(root, added, "new top-level formal root");
    let error = check_registered_evidence(
        &current_manifest(),
        &committed_proof_roots(root, &candidate).unwrap(),
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("unenrolled formal roots") && error.contains(added),
        "{error}"
    );
    assert_eq!(committed_proof_roots(root, &baseline).unwrap(), expected);

    let missing = PROOF_IMPACT[0].1.path;
    git(root, &["rm", "--", added, missing]);
    git(root, &["commit", "-qm", "remove an enrolled proof"]);
    let candidate = git(root, &["rev-parse", "HEAD"]);
    let error = check_registered_evidence(
        &current_manifest(),
        &committed_proof_roots(root, &candidate).unwrap(),
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("missing formal roots") && error.contains(missing),
        "{error}"
    );
}

#[test]
fn manifest_and_runner_registration_match_both_directions_without_duplicates() {
    let current = current_manifest();
    let roots = registered_fixture_roots();
    check_registered_evidence(&current, &roots).unwrap();
    let mut missing_adapter_input = current.clone();
    let intake = missing_adapter_input["gates"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|gate| gate["id"] == "ci_hci_work_item_intake_admission")
        .unwrap();
    let shared_adapter = "crates/cockpit-interface/src/mcp_input.rs";
    intake["impactInputs"]
        .as_array_mut()
        .unwrap()
        .retain(|path| path != shared_adapter);
    let error = check_registered_evidence(&missing_adapter_input, &roots)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("ci_hci_work_item_intake_admission") && error.contains(shared_adapter),
        "{error}"
    );
    let mut wrong_selector = current.clone();
    let intake = wrong_selector["gates"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|gate| gate["id"] == "ci_hci_work_item_intake_admission")
        .unwrap();
    *intake["command"]
        .as_array_mut()
        .unwrap()
        .last_mut()
        .unwrap() = json!("unrelated_success");
    let error = check_registered_evidence(&wrong_selector, &roots)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("ci_hci_work_item_intake_admission"),
        "{error}"
    );
    let mut unsorted = current.clone();
    unsorted["gates"].as_array_mut().unwrap().swap(0, 1);
    assert!(
        check_registered_evidence(&unsorted, &roots)
            .unwrap_err()
            .to_string()
            .contains("gate IDs must be sorted and unique")
    );
    let mut manifest = current.clone();
    let gates = manifest["gates"].as_array_mut().unwrap();
    let mut extra = gates[0].clone();
    extra["id"] = json!("unrelated_native_gate");
    gates.push(extra.clone());
    gates.sort_by(|left, right| left["id"].as_str().cmp(&right["id"].as_str()));
    check_registered_evidence(&manifest, &roots).unwrap();
    extra["id"] = json!("ci_hci_unenrolled_fixture");
    manifest["gates"].as_array_mut().unwrap().push(extra);
    let error = check_registered_evidence(&manifest, &roots)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("unenrolled native HCI gates")
            && error.contains("ci_hci_unenrolled_fixture"),
        "{error}"
    );
    let missing = GATES[0].0;
    let mut manifest = current.clone();
    manifest["gates"]
        .as_array_mut()
        .unwrap()
        .retain(|gate| gate["id"] != missing);
    let error = check_registered_evidence(&manifest, &roots)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("missing native HCI gates") && error.contains(missing),
        "{error}"
    );
    let mut manifest = current.clone();
    let gates = manifest["gates"].as_array_mut().unwrap();
    let duplicate = gates
        .iter()
        .find(|gate| gate["id"] == missing)
        .unwrap()
        .clone();
    gates.push(duplicate);
    assert!(
        check_registered_evidence(&manifest, &roots)
            .unwrap_err()
            .to_string()
            .contains("duplicate manifest HCI gate")
    );

    let mut gates = GATES.to_vec();
    gates.push(GATES[0]);
    assert!(
        validate_registration_inventory(&current, &roots, &gates, PROOF_IMPACT, BOUND_FILES)
            .unwrap_err()
            .to_string()
            .contains("duplicate registered HCI gate")
    );
    let mut proofs = PROOF_IMPACT.to_vec();
    proofs.push(PROOF_IMPACT[0]);
    assert!(
        validate_registration_inventory(&current, &roots, GATES, &proofs, BOUND_FILES)
            .unwrap_err()
            .to_string()
            .contains("duplicate proof family")
    );
    proofs.last_mut().unwrap().0 = "distinctFixtureFamily";
    assert!(
        validate_registration_inventory(&current, &roots, GATES, &proofs, BOUND_FILES)
            .unwrap_err()
            .to_string()
            .contains("duplicate registered formal root")
    );
}

#[test]
fn interrupted_boundary_producers_and_native_fixtures_select_bound_proofs() {
    for (family, paths) in [
        (
            "preparedStart",
            &[
                "crates/cockpit-repository/src/lifecycle.rs",
                "crates/cockpit-repository/src/contract_amendment.rs",
                "crates/cockpit-repository/tests/usage.rs",
                "crates/cockpit-cli/tests/governance_reachability.rs",
                "crates/cockpit-mcp/tests/rpc.rs",
            ][..],
        ),
        (
            "compositionOutcome",
            &[
                "crates/cockpit-verification/src/composition.rs",
                "crates/cockpit-verification/src/lib.rs",
                "crates/cockpit-verification/tests/execution.rs",
                "crates/cockpit-verification/tests/composition.rs",
                "crates/cockpit-verification/tests/owned_windows_command.rs",
            ][..],
        ),
    ] {
        for path in paths {
            assert!(
                BOUND_FILES.contains(path),
                "producer or native fixture is not bound: {path}"
            );
            let paths = [(*path).to_owned()];
            let selection = selected_proofs(Route::Quality, Some(&paths));
            assert!(
                selection.len() < PROOF_IMPACT.len()
                    && selection.iter().any(|(candidate, _)| *candidate == family),
                "quality impact did not select the exact {family} proof for {path}"
            );
        }
    }
    assert_eq!(
        selected_proofs(Route::Release, Some(&[])).len(),
        PROOF_IMPACT.len()
    );
}

#[test]
fn inherited_authority_registration_binds_real_reservation_and_rule() {
    let gate_id = "ci_hci_batch_authority_inheritance";
    let name = "withdrawn_parent_cannot_reserve_or_replay_a_batch_member";
    let registered = "registered_publication::registered_publication_batch_uses_actual_distinct_worktrees_and_exact_snapshots";
    let effect = "governance::runtime::qualified_local::capacity_native_tests::fresh_authorized_children_share_a_real_capacity_send_after_real_bootstrap";
    let no_send = "governance::runtime::qualified_local::capacity_native_tests::changed_ordinary_contract_at_transport_refuses_without_sending";
    let restart = "rule_runtime_attempt_journal::parent_spend::tests::restart_before_any_receiver_call_still_keeps_the_irreversible_claim";
    let parallel = "rule_runtime_attempt_journal::parent_spend::tests::two_legitimate_children_share_one_durable_send_even_if_the_reply_is_lost";
    let key = "batchAuthorityInheritance";
    let (_, proof, inputs) = PROOF_IMPACT
        .iter()
        .find(|(candidate, _, _)| *candidate == key)
        .expect("inherited batch reservations must have required proof coverage");
    assert!(BOUND_FILES.contains(&proof.path));
    assert!(inputs.iter().all(|path| BOUND_FILES.contains(path)));
    assert!(
        inputs.contains(&PROTOCOL_TASK_AUTHORIZATION),
        "batch authority must bind its Protocol budget producer"
    );
    assert_eq!(
        keys(Route::Quality, Some(&[PROTOCOL_TASK_AUTHORIZATION])),
        keys(Route::Quality, None)
    );
    assert!(GATES.iter().any(|(id, names)| *id == gate_id
        && *names == [name, registered, effect, no_send, restart, parallel]));
    let manifest: Value =
        serde_json::from_str(include_str!("../../../../repository_gate_manifest.json")).unwrap();
    let gate = manifest["gates"]
        .as_array()
        .unwrap()
        .iter()
        .find(|gate| gate["id"] == gate_id)
        .expect("native gate");
    assert!(gate.get("minimumProfile").is_none());
    assert!(
        gate["impactInputs"]
            .as_array()
            .is_some_and(|paths| !paths.is_empty())
    );
    let expected_inputs = inputs
        .iter()
        .copied()
        .chain([proof.path, MANIFEST])
        .collect::<BTreeSet<_>>();
    let actual_inputs = gate["impactInputs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap())
        .collect::<BTreeSet<_>>();
    assert_eq!(actual_inputs, expected_inputs);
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
            "--test",
            "task_authorization",
            "--",
            "--exact",
            name,
            registered,
            effect,
            no_send,
            restart,
            parallel
        ])
    );
    let changed = ["crates/cockpit-repository/src/authorization_rules.rs".into()];
    assert_eq!(
        selected_proofs(Route::Quality, Some(&changed))
            .iter()
            .map(|(k, _)| *k)
            .collect::<Vec<_>>(),
        ["parallelSlotAuthority", key]
    );
    assert!(
        selected_proofs(Route::Release, Some(&[]))
            .iter()
            .any(|(k, _)| *k == key)
    );
    for shared in [
        "crates/cockpit-repository/src/task_authorization.rs",
        "crates/cockpit-repository/src/governance_controls.rs",
    ] {
        assert_eq!(
            selected_proofs(Route::Quality, Some(&[shared.into()])).len(),
            PROOF_IMPACT.len()
        );
    }
    let mut result = gate.clone();
    result["state"] = json!("passed");
    result["exitCode"] = json!(0);
    let mut receipt = json!({
        "gates": [result], "route": {"requiredGateIds": [gate_id]}, "launchedGateIds": []
    });
    assert!(passed_gate(&receipt, &manifest, gate_id).is_err());
    receipt["launchedGateIds"] = json!([gate_id]);
    assert!(passed_gate(&receipt, &manifest, gate_id).is_ok());
}

#[test]
fn proof_family_inputs_are_always_commit_bound() {
    for (_, proof, paths) in PROOF_IMPACT {
        assert!(BOUND_FILES.contains(&proof.path));
        assert!(paths.iter().all(|path| BOUND_FILES.contains(path)));
    }
}

#[test]
fn pr_uses_verified_actual_merge_parents_and_reports_no_proof_for_docs() {
    let dir = repository();
    let source = dir.path();
    let event_base = commit(source, "base.txt", "base");
    git(source, &["checkout", "-qb", "topic"]);
    let head = commit(source, "docs/unrelated.md", "example");
    git(source, &["checkout", "-q", "base"]);
    let first = commit(source, "unrelated-base.txt", "advanced base");
    git(
        source,
        &["merge", "--no-ff", "-qm", "fixture merge", "topic"],
    );
    let tested = git(source, &["rev-parse", "HEAD"]);
    let route = json!({"headRevision": head, "stage": "pull_request"});
    let mut binding = json!({
        "schemaVersion": 1, "kind": "ci_revision_binding",
        "eventName": "pull_request", "sourceHeadRevision": head, "routeHeadRevision": head,
        "testedRevision": tested, "eventBaseRevision": event_base,
        "testedBaseRevision": first, "testedParents": [first, head],
    });
    let impact = proof_impact(source, &tested, &route, &binding, None).unwrap();
    assert_eq!(impact.base, first);
    assert_eq!(impact.paths, ["docs/unrelated.md"]);
    assert!(selected_proofs(Route::Quality, Some(&impact.paths)).is_empty());
    binding["testedBaseRevision"] = json!(event_base);
    assert!(proof_impact(source, &tested, &route, &binding, None).is_none());
}

#[cfg(unix)]
#[test]
fn native_hci_impact_rebinds_receipt_to_the_actual_tested_pr() {
    let dir = repository();
    let source = &dir.path().canonicalize().unwrap();
    let first = commit(source, "README.md", "base");
    git(source, &["checkout", "-qb", "topic"]);
    let head = commit(source, "docs/changed.md", "change");
    git(source, &["checkout", "-q", "base"]);
    git(
        source,
        &["merge", "--no-ff", "-qm", "fixture merge", "topic"],
    );
    let tested = git(source, &["rev-parse", "HEAD"]);
    let tree = git(source, &["rev-parse", "HEAD^{tree}"]);
    let plan = json!({"headRevision":head,"stage":"pull_request","risk":"normal",
        "selectedProfile":"light","manifestDigest":"sha256:bound",
        "requiredGateIds":["ci_hci_changed","ci_hci_unchanged"]});
    let quality = json!({"schemaVersion":1,"kind":"ci_revision_binding",
        "eventName":"pull_request","sourceHeadRevision":head,"routeHeadRevision":head,
        "testedRevision":tested,"eventBaseRevision":first,
        "testedBaseRevision":first,"testedParents":[first,head]});
    let manifest = json!({"gates":[
        {"id":"ci_hci_changed","impactInputs":["docs/changed.md"]},
        {"id":"ci_hci_unchanged","impactInputs":["docs/unrelated.md"]}
    ]});
    let mut impact = json!({"schemaVersion":1,"kind":"ci_tested_impact",
        "eventName":"pull_request","testedRevision":tested,"testedTree":tree,
        "sourceHeadRevision":head,"routeDigest":sha256_json(&plan).unwrap(),
        "testedManifestDigest":plan["manifestDigest"],
        "observation":{"state":"confirmed","baseRevision":first,
            "changes":[{"path":"docs/changed.md","kind":"added"}]}});
    let target = source.join("target");
    fs::create_dir(&target).unwrap();
    let path = target.join("ci-tested-impact.json");
    let put = |unsigned: &Value| {
        let mut signed = unsigned.clone();
        signed["receiptDigest"] = json!(sha256_json(unsigned).unwrap());
        fs::write(&path, serde_json::to_vec(&signed).unwrap()).unwrap();
    };
    put(&impact);
    assert_eq!(
        independently_verified_native_impact(source, &tested, &plan, &manifest, &quality)
            .unwrap()
            .unchanged_gate_ids,
        BTreeSet::from(["ci_hci_unchanged".into()])
    );
    let error = independently_verified_native_impact_until(
        source,
        &tested,
        &plan,
        &manifest,
        &quality,
        Deadline::after(std::time::Duration::ZERO),
    )
    .expect_err("an expired Git read cannot attest unchanged paths");
    let failure = error.downcast_ref::<bounded_child::ChildFailure>().unwrap();
    assert_eq!(failure.reason, "phase_deadline");
    assert_eq!(failure.operation, "bind tested source impact (rev-parse)");
    assert_eq!(failure.direct_reaped, None);
    impact["observation"]["changes"] = json!([]);
    put(&impact);
    assert!(
        independently_verified_native_impact(source, &tested, &plan, &manifest, &quality).is_none()
    );
    impact["observation"]["changes"] = json!([{"path":"docs/changed.md","kind":"added"}]);
    impact["testedTree"] = json!(first);
    put(&impact);
    assert!(
        independently_verified_native_impact(source, &tested, &plan, &manifest, &quality).is_none()
    );
    let mut push_plan = plan.clone();
    push_plan["stage"] = json!("merge");
    push_plan["baseRevision"] = json!(first);
    push_plan["headRevision"] = json!(tested);
    let mut push_quality = quality.clone();
    push_quality["eventName"] = json!("push");
    push_quality["sourceHeadRevision"] = json!(tested);
    push_quality["routeHeadRevision"] = json!(tested);
    let event = json!({"before": first, "after": tested});
    impact["eventName"] = json!("push");
    impact["sourceHeadRevision"] = json!(tested);
    impact["testedTree"] = json!(tree);
    impact["routeDigest"] = json!(sha256_json(&push_plan).unwrap());
    put(&impact);
    let replay = |plan: &Value, event: Option<&Value>| {
        independently_verified_native_impact_from_event(
            source,
            &tested,
            plan,
            &manifest,
            &push_quality,
            event,
            Deadline::after(std::time::Duration::from_secs(60)),
        )
        .unwrap()
    };
    assert_eq!(
        replay(&push_plan, Some(&event)).unwrap().unchanged_gate_ids,
        BTreeSet::from(["ci_hci_unchanged".into()])
    );
    assert!(replay(&push_plan, None).is_none());
    let wrong = json!({"before": head, "after": tested});
    assert!(replay(&push_plan, Some(&wrong)).is_none());
    let mut release = push_plan.clone();
    release["stage"] = json!("release");
    assert!(replay(&release, Some(&event)).is_none());
    fs::remove_file(path).unwrap();
    assert!(
        independently_verified_native_impact(source, &tested, &plan, &manifest, &quality).is_none()
    );
}

#[test]
fn push_uses_matching_event_before_instead_of_last_commit_parent() {
    let dir = repository();
    let source = dir.path();
    let before = commit(source, "README.md", "intro");
    let intermediate = commit(
        source,
        "crates/cockpit-verification/src/composition_outcome_rule.rs",
        "rule change",
    );
    let after = commit(source, "docs/unrelated.md", "another change");
    let mut route = json!({"baseRevision": before, "headRevision": after, "stage": "merge"});
    let binding = json!({
        "schemaVersion": 1, "kind": "ci_revision_binding",
        "eventName": "push", "sourceHeadRevision": after, "routeHeadRevision": after,
        "testedRevision": after, "testedBaseRevision": intermediate,
    });
    let event = json!({"before": before, "after": after});
    assert!(proof_impact(source, &after, &route, &binding, None).is_none());
    let impact = proof_impact(source, &after, &route, &binding, Some(&event)).unwrap();
    assert_eq!(impact.base, before);
    assert_eq!(
        selected_proofs(Route::Quality, Some(&impact.paths))
            .iter()
            .map(|(key, _)| *key)
            .collect::<Vec<_>>(),
        [
            "compositionProtectivePredecessor",
            "compositionOutcome",
            "compositionTerminal"
        ]
    );
    route["baseRevision"] = json!(intermediate);
    assert!(proof_impact(source, &after, &route, &binding, Some(&event)).is_none());
    assert_eq!(
        selected_proofs(Route::Quality, None).len(),
        PROOF_IMPACT.len()
    );
}

#[test]
fn trusted_tested_impact_distinguishes_confirmed_empty_and_unbound_or_uncertain() {
    let dir = repository();
    let source = dir.path();
    let before = commit(source, "README.md", "same source");
    git(source, &["commit", "--allow-empty", "-qm", "same tree"]);
    let empty = git(source, &["rev-parse", "HEAD"]);
    let route = json!({"baseRevision": before, "headRevision": empty, "stage": "merge"});
    let binding = json!({
        "schemaVersion": 1, "kind": "ci_revision_binding", "eventName": "push",
        "sourceHeadRevision": empty, "routeHeadRevision": empty, "testedRevision": empty,
        "testedBaseRevision": before,
    });
    let event = json!({"before": before, "after": empty});
    let observation = super::tested_impact_revision_git::verified_tested_changes(
        source,
        &empty,
        &route,
        &binding,
        Some(&event),
    )
    .unwrap();
    assert!(observation.changes.is_empty());
    for path in [
        "tests/ci/gate-plan-artifact/src/tested_impact.rs",
        "crates/cockpit-verification/src/gate_scope_matching.rs",
        "crates/cockpit-verification/src/incremental_impact/selection.rs",
        "crates/cockpit-cli/src/local_repository_gates/hosted.rs",
        "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/run.rs",
        "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/bounded_child.rs",
        "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/phase_report.rs",
        "tests/ci/gate-plan-artifact/src/bin/cockpit_hci_formal/phase_completion_rule.rs",
        "tests/ci/gate-plan-artifact/Cargo.toml",
        "tests/ci/gate-plan-artifact/Cargo.lock",
    ] {
        assert!(BOUND_FILES.contains(&path));
        assert_eq!(
            selected_proofs(Route::Quality, Some(&[path.into()])).len(),
            PROOF_IMPACT.len(),
            "{path}"
        );
    }
    assert_eq!(
        observation.tested_tree,
        git(source, &["rev-parse", "HEAD^{tree}"])
    );
    assert!(
        super::tested_impact_revision_git::verified_tested_changes(
            source, &empty, &route, &binding, None,
        )
        .is_err()
    );

    git(source, &["rm", "README.md"]);
    git(source, &["commit", "-qm", "remove file"]);
    assert!(
        super::tested_impact_revision_git::verified_tested_changes(
            source,
            &empty,
            &route,
            &binding,
            Some(&event),
        )
        .is_err(),
        "a different tested checkout is not an empty diff"
    );
    let deleted = git(source, &["rev-parse", "HEAD"]);
    let route = json!({"baseRevision": empty, "headRevision": deleted, "stage": "merge"});
    let binding = json!({
        "schemaVersion":1, "kind":"ci_revision_binding", "eventName":"push",
        "sourceHeadRevision":deleted, "routeHeadRevision":deleted, "testedRevision":deleted,
        "testedBaseRevision":empty,
    });
    let event = json!({"before": empty, "after": deleted});
    let observation = super::tested_impact_revision_git::verified_tested_changes(
        source,
        &deleted,
        &route,
        &binding,
        Some(&event),
    )
    .unwrap();
    assert_eq!(observation.changes.len(), 1);
    assert_eq!(observation.changes[0].path, "README.md");
    assert_eq!(
        observation.changes[0].kind,
        super::tested_impact::ChangeKind::Deleted
    );
}

#[test]
fn unchanged_quality_does_not_run_verus() {
    assert_eq!(proof_execution_state(0), "untested");
    assert_eq!(proof_execution_state(1), "affected_passed");
    assert_eq!(proof_execution_state(PROOF_IMPACT.len()), "passed");
    assert!(keys(Route::Quality, Some(&[])).is_empty());
    assert!(keys(Route::Quality, Some(&["docs/unrelated.md"])).is_empty());
}

#[test]
fn composition_terminal_spec_selects_its_proof() {
    assert_eq!(
        keys(Route::Quality, Some(&[COMPOSITION_TERMINAL.path])),
        ["compositionTerminal"]
    );
}

#[test]
fn verification_restart_selects_exact_proof_inputs_and_release_keeps_full() {
    assert_eq!(
        keys(Route::Quality, Some(&[VERIFICATION_RESTART.path])),
        ["verificationRestart"],
    );
    assert_eq!(
        keys(
            Route::Quality,
            Some(&["crates/cockpit-repository/src/verification_restart_rule.rs"])
        ),
        ["verificationRestart"],
    );
    for producer in VERIFICATION_RESTART_PRODUCERS {
        assert!(keys(Route::Quality, Some(&[*producer])).contains(&"verificationRestart"));
    }
    assert!(!keys(Route::Quality, Some(&["docs/unrelated.md"])).contains(&"verificationRestart"));
    assert!(keys(Route::Release, Some(&[])).contains(&"verificationRestart"));
}

#[test]
fn verification_restart_registration_keeps_preexisting_umbrella_full_fallback() {
    for broad in [
        "crates/cockpit-repository/src/lib.rs",
        "crates/cockpit-repository/src/verification_use_case.rs",
        "crates/cockpit-repository/tests/verification_attempts.rs",
        "crates/cockpit-cli/src/main.rs",
        "crates/cockpit-mcp/src/lib.rs",
    ] {
        assert_eq!(
            keys(Route::Quality, Some(&[broad])).len(),
            PROOF_IMPACT.len(),
            "{broad}"
        );
    }
}

#[test]
fn timeout_reconciliation_rule_selects_only_its_primary_proof() {
    assert_eq!(
        keys(
            Route::Quality,
            Some(&["crates/cockpit-verification/src/timeout_cleanup_reconciliation_rule.rs"])
        ),
        ["fallbackCleanupObservation"]
    );
}

#[test]
fn changing_a_shared_family_selects_its_bound_proofs() {
    assert_eq!(
        keys(
            Route::Quality,
            Some(&["crates/cockpit-verification/src/composition_outcome_rule.rs"])
        ),
        [
            "compositionProtectivePredecessor",
            "compositionOutcome",
            "compositionTerminal"
        ]
    );
    assert_eq!(
        keys(
            Route::Quality,
            Some(&["crates/cockpit-release/src/resume/receipt_replacement.rs"])
        ),
        ["receiptReplacement"]
    );
}

#[test]
fn unknown_comparison_shared_proof_inputs_and_release_keep_full_verification() {
    assert_eq!(keys(Route::Quality, None).len(), PROOF_IMPACT.len());
    assert_eq!(
        keys(Route::Quality, Some(&[MANIFEST])).len(),
        PROOF_IMPACT.len()
    );
    assert_eq!(keys(Route::Release, Some(&[])).len(), PROOF_IMPACT.len());
}

#[test]
fn release_version_writer_sources_select_the_formal_route_and_remain_bound() {
    let tool_manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let root = tool_manifest.ancestors().nth(4).unwrap();
    let metadata = Command::new(env!("CARGO"))
        .current_dir(root)
        .args([
            "metadata",
            "--locked",
            "--offline",
            "--no-deps",
            "--format-version",
            "1",
            "--manifest-path",
        ])
        .arg(&tool_manifest)
        .output()
        .unwrap();
    assert!(
        metadata.status.success(),
        "{}",
        String::from_utf8_lossy(&metadata.stderr)
    );
    let metadata: Value = serde_json::from_slice(&metadata.stdout).unwrap();
    let mut writers = metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|package| package["targets"].as_array().unwrap())
        .filter(|target| {
            target["name"] == "cockpit-ci-release-close"
                && target["kind"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|kind| kind == "bin")
        });
    let writer = Path::new(
        writers.next().expect("release close writer binary")["src_path"]
            .as_str()
            .unwrap(),
    );
    assert!(
        writers.next().is_none(),
        "ambiguous release close writer Cargo target"
    );
    let implementation = writer.parent().unwrap().join("release_close/public.rs");
    let manifest = current_manifest();
    let gates = manifest["gates"].as_array().unwrap();
    let version_route = gates
        .iter()
        .find(|gate| gate["id"] == "ci_hci_release_version_route")
        .unwrap();
    let required = gates
        .iter()
        .map(|gate| selection::GateInputs {
            id: gate["id"].as_str().unwrap().to_owned(),
            input_patterns: gate["impactInputs"]
                .as_array()
                .map_or_else(Vec::new, |values| {
                    values
                        .iter()
                        .map(|value| value.as_str().unwrap().to_owned())
                        .collect()
                }),
            depends_on: gate["dependsOn"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|value| value.as_str().unwrap().to_owned())
                .collect(),
            always_run: gate["impactAlways"].as_bool().unwrap_or(false),
        })
        .collect::<Vec<_>>();
    for path in [writer, implementation.as_path()] {
        assert!(
            path.is_file(),
            "missing Cargo writer source: {}",
            path.display()
        );
        let relative = path
            .strip_prefix(root)
            .unwrap()
            .components()
            .map(|part| part.as_os_str().to_str().unwrap())
            .collect::<Vec<_>>()
            .join("/");
        let impact = selection::select_development_gates(
            &required,
            &[selection::ChangedPath {
                path: relative.clone(),
                kind: selection::ChangeKind::Modified,
            }],
            false,
        );
        assert_eq!(impact.mode, selection::SelectionMode::Full);
        assert!(
            impact.reason.starts_with("control-plane change"),
            "{}",
            impact.reason
        );
        assert!(
            impact
                .gate_ids
                .iter()
                .any(|id| id == "ci_hci_release_version_route")
        );
        let selected = keys(Route::Quality, Some(&[&relative]));
        assert!(
            selected.contains(&"releaseVersionRoute"),
            "{relative} selected only {selected:?}, omitting releaseVersionRoute"
        );
        assert!(
            selected.contains(&"publishedPredecessorExit"),
            "{relative} lost neighboring proof custody"
        );
        assert!(
            selected.len() < keys(Route::Quality, None).len(),
            "{relative} broadened to all formal proofs"
        );
        assert!(
            BOUND_FILES.contains(&relative.as_str()),
            "{relative} not commit-bound"
        );
        assert!(
            version_route["impactInputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|input| input == &relative),
            "{relative} missing native Gate binding"
        );
    }
    for source in BOUND_FILES {
        assert!(
            root.join(source).is_file(),
            "{source}: stale formal custody path"
        );
    }
}

#[test]
fn project_rule_candidate_certificate_binds_its_shared_kernel() {
    let kernel =
        "crates/cockpit-core/src/governance/project_rule_draft/candidate_certificate_rule.rs";
    assert_eq!(
        keys(Route::Quality, Some(&[kernel])),
        [
            "objectExecutionDecision",
            "objectScopePolicy",
            "projectRuleCandidateCertificate"
        ]
    );
    assert!(BOUND_FILES.contains(&kernel));
}

#[test]
fn governance_assurance_binds_its_new_effect_boundary_consumer() {
    for path in [
        "crates/cockpit-core/src/governance/governance_assurance.rs",
        "crates/cockpit-core/src/governance/governance_assurance/rule.rs",
    ] {
        let mut expected = vec!["governanceAssurance", "governanceRuleEnable"];
        expected.insert(0, "objectExecutionDecision");
        if path.ends_with("/governance_assurance.rs") {
            expected.push("projectRuleCandidateCertificate");
        }
        expected.push("gitEffectHost");
        assert_eq!(keys(Route::Quality, Some(&[path])), expected);
        assert!(BOUND_FILES.contains(&path));
    }
    for path in [
        "crates/cockpit-core/tests/governance_assurance.rs",
        "crates/cockpit-repository/src/governance/assurance_projection.rs",
    ] {
        assert_eq!(
            keys(Route::Quality, Some(&[path])),
            ["governanceAssurance", "governanceRuleEnable"]
        );
        assert!(BOUND_FILES.contains(&path));
    }
    for path in [
        "crates/cockpit-repository/src/governance/managed_git_effect/protected_action_notice.rs",
        "crates/cockpit-repository/tests/formal/managed_git_effect_boundary.rs",
    ] {
        assert_eq!(keys(Route::Quality, Some(&[path])), ["gitEffectHost"]);
        assert!(BOUND_FILES.contains(&path));
    }
}

#[test]
fn exact_assurance_proof_roots_and_producers_remain_in_scope() {
    let scan_lock = "crates/cockpit-repository/src/cleanup_recheck/hosted_scan_lock.rs";
    assert!(BOUND_FILES.contains(&scan_lock));
    assert_eq!(
        keys(Route::Quality, Some(&[scan_lock])),
        ["hostedHandoffPublication"]
    );
    assert!(keys(Route::Release, Some(&[scan_lock])).contains(&"hostedHandoffPublication"));
    for (path, key) in [
        (
            "crates/cockpit-core/tests/formal/governance_assurance.rs",
            "governanceAssurance",
        ),
        (
            "crates/cockpit-core/tests/formal/governance_project_enablement.rs",
            "governanceRuleEnable",
        ),
        (
            "crates/cockpit-core/tests/formal/governance_rule_authority_lineage.rs",
            "ruleAuthorityLineage",
        ),
        (
            "crates/cockpit-repository/tests/formal/managed_git_effect_receipt_binding.rs",
            "gitReceiptBinding",
        ),
    ] {
        assert_eq!(keys(Route::Quality, Some(&[path])), [key]);
        assert!(BOUND_FILES.contains(&path));
    }
    for path in [
        "crates/cockpit-repository/src/governance/managed_git_effect/boundary_rule.rs",
        "crates/cockpit-repository/src/governance/managed_git_effect/audited_run.rs",
    ] {
        assert_eq!(
            keys(Route::Quality, Some(&[path])),
            ["gitEffectHost", "gitReceiptBinding"]
        );
        assert!(BOUND_FILES.contains(&path));
    }
}

#[test]
fn rule_publication_requires_real_restart_case_in_single_unfiltered_execution() {
    let id = RULE_PUBLICATION_GATE;
    let expected = RULE_PUBLICATION_NATIVE;
    let manifest = current_manifest();
    let command: Vec<String> =
        serde_json::from_value(exact_named_gate(&manifest, id).unwrap()["command"].clone())
            .unwrap();
    assert!(GATES.contains(&(id, expected)));
    let path =
        "crates/cockpit-repository/tests/rule_publication/local_git_custody/restart_cases.rs";
    assert!(BOUND_FILES.contains(&path));
    assert!(keys(Route::Quality, Some(&[path])).contains(&"runtimeRuleRecord"));
    for contract in [
        "crates/cockpit-cli/src/governance_rule_publication_gate_contract.rs",
        "crates/cockpit-cli/src/repository_gate_report/rule_publication_receipt.rs",
    ] {
        assert!(BOUND_FILES.contains(&contract));
        assert!(keys(Route::Quality, Some(&[contract])).contains(&"runtimeRuleRecord"));
    }
    validate_native_gate_command(id, &command, expected).unwrap();

    let mut old = manifest.clone();
    let gate = old["gates"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|gate| gate["id"] == id)
        .unwrap();
    gate["id"] = json!("ci_governance_rule_publication");
    assert!(
        validate_registration_inventory(
            &old,
            &registered_fixture_roots(),
            GATES,
            PROOF_IMPACT,
            BOUND_FILES
        )
        .is_err()
    );

    let mut filtered = command.clone();
    filtered.extend([
        "--".to_owned(),
        "--exact".to_owned(),
        expected[0].to_owned(),
    ]);
    assert!(validate_native_gate_command(id, &filtered, expected).is_err());

    let mut receipt = json!({
        "route":{"requiredGateIds":[id]},
        "launchedGateIds":[],
        "gates":[{"id":id, "command":command, "state":"passed", "exitCode":0}]
    });
    assert!(observed_native_gate(&receipt, &manifest, id, None, false).is_err());
    receipt["launchedGateIds"] = json!([id]);
    assert!(observed_native_gate(&receipt, &manifest, id, None, false).is_err());
    receipt["gates"][0][RULE_PUBLICATION_RECEIPT_FIELD] = json!(["some_sibling"]);
    assert!(observed_native_gate(&receipt, &manifest, id, None, false).is_err());
    receipt["gates"][0][RULE_PUBLICATION_RECEIPT_FIELD] = json!(RULE_PUBLICATION_NATIVE);
    let actual = observed_native_gate(&receipt, &manifest, id, None, false)
        .unwrap()
        .unwrap();
    let args = required_native_gate_inventory_arguments(id, &actual, false);
    assert!(args.ends_with(&["--exact", expected[0]]) && args.contains(&"--list"));
    let ignored = required_native_gate_inventory_arguments(id, &actual, true);
    assert!(ignored.ends_with(&["--exact", expected[0]]) && ignored.contains(&"--ignored"));
    assert!(check_inventory(id, expected, "some_sibling: test\n", "").is_err());
    let named = format!("{}: test\n", expected[0]);
    assert!(check_inventory(id, expected, &named, &named).is_err());
    assert_eq!(check_inventory(id, expected, &named, "").unwrap(), expected);

    let witness = json!({"state":"confirmed_unaffected","receiptDigest":"sha256:fixture"});
    let impact = HostedHciImpact {
        unchanged_gate_ids: BTreeSet::from([id.to_owned()]),
        witness: witness.clone(),
    };
    receipt["launchedGateIds"] = json!([]);
    let gate = &mut receipt["gates"][0];
    gate["state"] = json!("not_applicable");
    gate["exitCode"] = Value::Null;
    gate["coverageClaimed"] = json!(false);
    gate["testedImpact"] = witness;
    gate["notApplicableReason"] = json!("confirmed_unaffected_by_tested_source");
    assert!(
        observed_native_gate(&receipt, &manifest, id, Some(&impact), true)
            .unwrap()
            .is_none()
    );
    assert!(observed_native_gate(&receipt, &manifest, id, Some(&impact), false).is_err());
}

#[test]
fn project_rule_template_selects_exact_bound_formal_and_native_evidence() {
    let kernel = "crates/cockpit-repository/src/repository_facade/repository_attachment/template_offer_rule.rs";
    let entry = "crates/cockpit-repository/src/repository_facade/repository_attachment/project_rule_template.rs";
    let gate = "ci_hci_repository_profile_adoption";
    let manifest = current_manifest();
    let native = exact_named_gate(&manifest, gate).unwrap();
    assert_eq!(
        named_native_gate_tests(gate),
        Some(&["bounded_profile_scan_adopts_unrecognized_stack_without_executing_discovery"][..])
    );
    for path in [kernel, entry] {
        assert_eq!(
            keys(Route::Quality, Some(&[path])),
            ["projectRuleTemplateOffer"]
        );
        assert!(BOUND_FILES.contains(&path));
        assert!(
            native["impactInputs"]
                .as_array()
                .unwrap()
                .contains(&json!(path))
        );
    }
    let unknown_sibling =
        "crates/cockpit-repository/src/repository_facade/repository_attachment/unknown.rs";
    assert_eq!(
        keys(Route::Quality, Some(&[unknown_sibling])),
        keys(Route::Release, None)
    );
    assert!(keys(Route::Release, None).contains(&"projectRuleTemplateOffer"));
}

#[test]
fn scenario_completion_registration_requires_blocked_and_ordinary_controls() {
    let id = "ci_hci_scenario_coverage_completion";
    let names = [
        "high_risk_scenario_coverage_fails_closed_until_verified",
        "explicit_scenario_required_flags_and_exact_names_are_preserved_at_every_risk",
        "scenario_shape_is_checked_without_making_low_risk_coverage_mandatory",
        "high_risk_scenario_coverage_stops_at_preflight_for_human_review",
        "scenario_amendment_expected_result_representations_agree_with_preflight",
    ];
    let manifest: Value =
        serde_json::from_str(include_str!("../../../../repository_gate_manifest.json")).unwrap();
    let gate =
        exact_named_gate(&manifest, id).expect("scenario completion must have a native gate");
    let command: Vec<String> = serde_json::from_value(gate["command"].clone()).unwrap();
    assert_eq!(named_native_gate_tests(id), Some(names.as_slice()));
    validate_native_gate_command(id, &command, &names).unwrap();
    for source in [
        "crates/cockpit-repository/src/governance_controls.rs",
        "crates/cockpit-repository/src/scenario_coverage_record_rule.rs",
        "crates/cockpit-repository/tests/governance_controls.rs",
        "crates/cockpit-repository/tests/contract_preflight.rs",
        "crates/cockpit-protocol/src/work_item_contract.rs",
        "crates/cockpit-protocol/src/contract_amendment.rs",
        "crates/cockpit-repository/src/repository_facade/verification_quality.rs",
        "crates/cockpit-repository/tests/lifecycle_entry.rs",
    ] {
        assert!(
            gate["impactInputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry == source)
        );
        assert!(BOUND_FILES.contains(&source));
        let impact = [source.to_owned()];
        assert!(
            selected_proofs(Route::Quality, Some(&impact))
                .iter()
                .any(|(name, _)| *name == "scenarioCoverageRecord")
        );
    }
}

#[test]
fn full_budget_observer_proof_is_bound_for_quality_and_release() {
    let (_, proof, inputs) = PROOF_IMPACT
        .iter()
        .find(|(id, _, _)| *id == "fullBudgetAdmission")
        .expect("registered observer admission proof");
    assert!(BOUND_FILES.contains(&proof.path));
    assert_eq!(
        keys(Route::Quality, Some(&[proof.path])),
        ["fullBudgetAdmission"]
    );
    for input in *inputs {
        assert!(
            BOUND_FILES.contains(input),
            "unbound full-budget input: {input}"
        );
        assert!(keys(Route::Quality, Some(&[input])).contains(&"fullBudgetAdmission"));
    }
    assert!(keys(Route::Release, Some(&[])).contains(&"fullBudgetAdmission"));
}

#[test]
fn shared_proof_dependency_parser_change_selects_every_proof() {
    let path = "crates/cockpit-verification/src/formal_dependency_paths.rs";
    assert!(BOUND_FILES.contains(&path));
    assert_eq!(
        keys(Route::Quality, Some(&[path])).len(),
        PROOF_IMPACT.len()
    );
}

#[test]
fn parent_effect_budget_proof_is_content_bound_and_selected_by_exact_inputs() {
    let path = "crates/cockpit-core/tests/formal/parent_effect_budget.rs";
    let model = "crates/cockpit-core/src/governance/parent_effect_budget/rule.rs";
    let runtime = "crates/cockpit-core/src/governance/parent_effect_budget.rs";
    assert_eq!(keys(Route::Quality, Some(&[path])), ["parentEffectBudget"]);
    for input in [path, model, runtime] {
        assert!(
            BOUND_FILES.contains(&input),
            "unbound parent budget input: {input}"
        );
        assert!(keys(Route::Quality, Some(&[input])).contains(&"parentEffectBudget"));
    }
    assert!(keys(Route::Release, Some(&[])).contains(&"parentEffectBudget"));
}

#[path = "proof_route_custody_tests.rs"]
mod proof_route_custody_tests;

#[test]
fn candidate_behavior_observation_source_selects_its_registered_proof_and_witness() {
    let source =
        "crates/cockpit-cli/src/repository_precheck/candidate_effects/behavior_evidence.rs";
    assert!(BOUND_FILES.contains(&source));
    let bindings = [source.to_owned()];
    let selected = selected_proofs(Route::Quality, Some(&bindings));
    let (_, selected_model) = selected
        .iter()
        .find(|(name, _)| *name == "parallelCandidateImpactReport")
        .expect("the behavior observation source must select its proof");
    assert!(ADDITIONAL_NEGATIVES.iter().any(|(cfg, name, proof)| {
        *cfg == "cockpit_verus_candidate_behavior_native_negative"
            && *name == "negativeWrongNativeCandidateBehavior"
            && proof.path == selected_model.path
            && proof.assertion == "assert(state.1)"
    }));
}

#[test]
fn backfill_native_preflight_keeps_exact_hosted_selectors() {
    let manifest = current_manifest();
    let hosted: Vec<_> = manifest["gates"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|gate| gate["id"] == "ci_hci_backfill_publication_fence")
        .collect();
    let local: Vec<_> = manifest["prePushRegressions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|gate| gate["id"] == "linux_backfill_publication_fence")
        .collect();
    let [hosted] = hosted.as_slice() else {
        panic!("expected one hosted backfill gate");
    };
    let [local] = local.as_slice() else {
        panic!("expected one local backfill registration");
    };
    let command = hosted["command"].as_array().unwrap();
    let start = command.iter().position(|arg| arg == "--").unwrap() + 1;
    assert_eq!(command.last().unwrap(), "--exact");
    let mut selectors = command[start..command.len() - 1]
        .iter()
        .map(|test| test.as_str().unwrap())
        .collect::<Vec<_>>();
    selectors
        .push("cleanup_recheck::discovery::tests::cursor_persists_across_independent_processes");
    selectors.sort_unstable();
    assert!(hosted.get("candidatePreflight").is_none());
    assert_eq!(local["package"], "cockpit-repository");
    assert_eq!(local["targetKind"], "library");
    assert_eq!(local["nativePlatform"], "linux");
    let exact = local["exactTests"].as_array().unwrap();
    assert!(
        exact
            .iter()
            .map(|test| test.as_str().unwrap())
            .eq(selectors)
    );
    assert_eq!(local["impactInputs"], hosted["impactInputs"]);
}
