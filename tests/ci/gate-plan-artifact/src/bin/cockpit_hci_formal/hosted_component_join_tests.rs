use super::*;

fn scope(target: &str) -> Scope<'_> {
    Scope {
        candidate: "candidate",
        workflow: "workflow",
        target,
        base: "base",
        tree: "tree",
        manifest: "manifest",
        lock: "lock",
        run: 42,
        attempt: 2,
    }
}

fn linux_receipt(scope: &Scope<'_>, target: &str, role: &str) -> Value {
    let observations = ["a", "b"].into_iter().map(|id| json!({
        "kind":"diagnostic_native_gate","phase":"out","id":id,"run":scope.run,"attempt":scope.attempt,
        "state":"passed","exitCode":0,"reason":"observed",
    })).collect::<Vec<_>>();
    json!({
        "schemaVersion":1,"kind":"linux_native_gate_component","componentRole":role,
        "candidateSha":scope.candidate,"workflowSha":scope.workflow,"runId":scope.run,
        "runAttempt":scope.attempt,"baseSha":scope.base,"manifestDigest":scope.manifest,
        "nativeTarget":target,"mode":"release_tests","formalEvidence":false,
        "gateCoverageComplete":true,"cleanupUncertain":false,
        "executionOrder":["a","b"],"gateObservations":observations,"attributedCaseCounts":"not_observed"
    })
}

#[test]
fn linux_join_requires_same_attempt_and_exact_master_roster() {
    let target = "aarch64-unknown-linux-gnu";
    let scope = scope(target);
    let registry = json!({"gates":[{"id":"b"},{"id":"a"}]});
    let selected = linux_receipt(&scope, target, "selected");
    assert!(linux(&selected, &scope, target, "selected", &registry));
    assert!(!linux(&selected, &scope, X64, "release-common", &registry));
    assert!(linux(
        &linux_receipt(&scope, X64, "release-common"),
        &scope,
        X64,
        "release-common",
        &registry
    ));
    for (pointer, value) in [
        ("/candidateSha", json!("other")),
        ("/workflowSha", json!("other")),
        ("/baseSha", json!("wrong")),
        ("/runAttempt", json!(1)),
        ("/manifestDigest", json!("wrong")),
        ("/cleanupUncertain", json!(true)),
        ("/gateObservations/0/attempt", json!(1)),
        ("/gateObservations/1/state", json!("not_run")),
        ("/gateObservations/1/id", json!("a")),
        ("/gateObservations/1/exitCode", json!(1)),
        ("/executionOrder/1", json!("a")),
        ("/attributedCaseCounts", json!(100)),
    ] {
        let mut wrong = selected.clone();
        *wrong.pointer_mut(pointer).unwrap() = value;
        assert!(
            !linux(&wrong, &scope, target, "selected", &registry),
            "{pointer}"
        );
    }
}

#[test]
fn mac_and_windows_receipts_cannot_be_substituted_for_another_target() {
    let arm = scope("aarch64-apple-darwin");
    let mac_row = json!({
        "schemaVersion":1,"event":"native_verification_diagnostic","mode":"release_tests",
        "candidateSha":"candidate","workflowSha":"workflow","platform":"aarch64-apple-darwin",
        "run":42,"attempt":2,"lane":"scanner","nativeRoster":[{"name":"scanner"}],
        "planned":1,"observed":1,"verdict":"passed","exitCode":0,"formalEvidence":false,
    });
    assert!(mac(&mac_row, &arm, "scanner"));
    assert!(!mac(&mac_row, &arm, "rustdoc"));
    assert!(!mac(&mac_row, &scope("x86_64-apple-darwin"), "scanner"));

    let win = scope("x86_64-pc-windows-msvc");
    let win_row = json!({
        "schemaVersion":1,"kind":"native_verification_diagnostic","diagnosticOnly":true,
        "formalEvidence":false,"state":"passed",
        "context":{"candidateSha":"candidate","workflowSha":"workflow","runId":42,
            "runAttempt":2,"mode":"release_tests","platform":"x86_64-pc-windows-msvc"},
        "nativeScope":["boundaries","repository-library-lifecycle","repository-library-remaining"],
        "results":[{"kind":"native_command","state":"passed","exitCode":0},
            {"kind":"native_gate","state":"passed"},{"kind":"native_roster","state":"exact_disjoint_complete"}],
    });
    assert!(windows(&win_row, &win));
    assert!(!windows(&win_row, &arm));
    let mut incomplete = win_row;
    incomplete["results"][0]["exitCode"] = json!(1);
    assert!(!windows(&incomplete, &win));
}

#[test]
fn join_refuses_truncated_duplicate_or_foreign_proofs_even_when_summary_claims_complete() {
    let scope = scope("x86_64-apple-darwin");
    let schedule = selected_proofs(Route::Release, None)
        .into_iter()
        .map(|(id, registration)| {
            let phases = proof_schedule::required_phases(registration)
                .map(|phase| json!({"phase":phase.name,"verdictDigest":digest(b"fixture")}))
                .collect::<Vec<_>>();
            json!({"id":id,"phases":phases,"state":"observed"})
        })
        .collect::<Vec<_>>();
    let envelope = json!({
        "kind":"hosted_release_proof_diagnostic_component","candidateSha":"candidate","workflowSha":"workflow",
        "run":42,"attempt":2,"proofHost":X64,"requestedTarget":"x86_64-apple-darwin","formalAcceptance":false,
        "observed":{"schemaVersion":1,"kind":"release_tests_proof_diagnostic_component","providerVerified":false,
            "complete":false,"formalAcceptance":false,"proofComponentComplete":true,"candidateHead":"candidate",
            "candidateBase":"base","candidateTree":"tree","manifestDigest":"manifest","lockDigest":"lock","rows":schedule},
    });
    assert!(proof(&envelope, &scope));
    let mut truncated = envelope.clone();
    truncated["observed"]["rows"].as_array_mut().unwrap().pop();
    assert!(!proof(&truncated, &scope));
    for (pointer, value) in [
        ("/attempt", json!(1)),
        ("/requestedTarget", json!("aarch64-apple-darwin")),
        ("/observed/candidateTree", json!("wrong")),
        ("/observed/proofComponentComplete", json!(false)),
        (
            "/observed/rows/0/phases/0/verdictDigest",
            json!("unverified"),
        ),
        ("/observed/rows/0/phases/0/phase", json!("wrong")),
    ] {
        let mut invalid = envelope.clone();
        *invalid.pointer_mut(pointer).unwrap() = value;
        assert!(!proof(&invalid, &scope), "{pointer}");
    }
    let mut duplicate = envelope;
    duplicate["observed"]["rows"][1] = duplicate["observed"]["rows"][0].clone();
    assert!(!proof(&duplicate, &scope));
}

#[test]
fn missing_skipped_failed_cancelled_and_malformed_evidence_are_distinct() {
    assert_eq!(component("success", Ok(Some(true))), "confirmed");
    assert_eq!(component("success", Ok(None)), "missing");
    assert_eq!(component("success", Ok(Some(false))), "invalid");
    assert_eq!(component("skipped", Ok(Some(true))), "skipped");
    assert_eq!(component("failure", Ok(Some(true))), "failed");
    assert_eq!(component("cancelled", Ok(Some(true))), "cancelled");
    assert_eq!(component("unknown", Ok(Some(true))), "unknown");
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    assert!(read_receipt(&root, "absent.json").unwrap().is_none());
    fs::write(root.join("good.json"), b"{\"kind\":\"observed\"}").unwrap();
    assert_eq!(
        read_receipt(&root, "good.json").unwrap().unwrap()["kind"],
        "observed"
    );
    fs::write(root.join("large.json"), vec![b'x'; 1024 * 1024 + 1]).unwrap();
    assert!(read_receipt(&root, "large.json").is_err());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("good.json"), root.join("alias.json")).unwrap();
        assert!(read_receipt(&root, "alias.json").is_err());
    }
}

#[test]
fn parallel_release_never_passes_partial_skipped_or_unconfirmed_hosts() {
    let confirmed = RELEASE_PARALLEL_TARGETS
        .iter()
        .map(|(_, target)| (*target, "confirmed"))
        .collect::<BTreeMap<_, _>>();
    assert!(every_parallel_host_confirmed(&confirmed));
    assert_eq!(confirmed.len(), 5);
    for (_, target) in RELEASE_PARALLEL_TARGETS {
        let mut skipped = confirmed.clone();
        skipped.insert(target, "skipped");
        assert!(!every_parallel_host_confirmed(&skipped));
        let mut absent = confirmed.clone();
        absent.remove(target);
        assert!(!every_parallel_host_confirmed(&absent));
    }
    let mut foreign = confirmed;
    foreign.insert("unsupported-target", "confirmed");
    assert!(!every_parallel_host_confirmed(&foreign));
}

#[test]
fn historical_diagnostic_receipt_preserves_exact_workflow_identity() {
    let carrier = scope(X64);
    let selected = linux_receipt(&carrier, X64, "release-parallel");
    assert!(linux(
        &selected,
        &carrier,
        X64,
        "release-parallel",
        &json!({"gates":[{"id":"a"},{"id":"b"}]})
    ));
    let mut wrong = selected;
    wrong["workflowSha"] = json!(carrier.candidate);
    assert!(!carrier.identity(&wrong, "runId", "runAttempt"));
}

#[test]
fn linux_join_accepts_only_explicit_historical_noncoverage_for_the_registered_optional_gates() {
    let target = "aarch64-unknown-linux-gnu";
    let scope = scope(target);
    for id in [
        "conformance_reference_file_inventory",
        "evaluation_cognitive_benefit",
        "unrelated_gate",
    ] {
        let registry = json!({"gates":[{"id":"a"},{"id":id}]});
        let mut row = linux_receipt(&scope, target, "selected");
        row["executionOrder"][1] = json!(id);
        row["gateObservations"][1] = json!({
            "kind":"diagnostic_native_gate","phase":"out","id":id,"run":scope.run,"attempt":scope.attempt,
            "state":"not_applicable","exitCode":3,"reason":"optional_historical_corpus_not_configured",
            "coverageClaimed":false,
        });
        assert_eq!(
            linux(&row, &scope, target, "selected", &registry),
            id != "unrelated_gate"
        );
        for (field, value) in [
            ("coverageClaimed", json!(null)),
            ("coverageClaimed", json!(true)),
            ("exitCode", json!(1)),
            ("reason", json!("not_observed")),
        ] {
            let mut wrong = row.clone();
            wrong["gateObservations"][1][field] = value;
            assert!(!linux(&wrong, &scope, target, "selected", &registry));
        }
    }
}
