use super::*;

#[test]
fn exact_formal_roots_preserve_quality_release_and_off_host_boundaries() {
    let cases = [
        (
            "crates/cockpit-cli/tests/formal/local_cache_lease.rs",
            "localCacheLease",
            "cache_lease_transition_requires_confirmed_evidence",
            "unconfirmed_or_incomplete_cache_can_be_returned_reused_retired_or_cleaned",
        ),
        (
            "crates/cockpit-git/tests/formal/terminal_pipe_deadline.rs",
            "terminalPipeDeadline",
            "acceptance_requires_every_terminal_fact",
            "late_or_missing_stream_can_succeed_after_disconnect",
        ),
        (
            "crates/cockpit-cli/tests/formal/legacy_tier_replay.rs",
            "legacyTierReplay",
            "tier_inputs_require_both_historical_formats",
            "old_receipt_cannot_apply_a_tier_to_a_current_manifest",
        ),
        (
            "crates/cockpit-cli/tests/formal/linux_quality_fanout.rs",
            "linuxQualityFanout",
            "match_each_lane",
            "mismatched_workspace_leaves_quality_unverified",
        ),
        (
            "crates/cockpit-verification/tests/formal/composition_outcome.rs",
            "compositionOutcome",
            "classify",
            "unresolved_attempt_can_become_passed",
        ),
    ];
    let repo = repository();
    let root = repo.path().canonicalize().unwrap();
    for path in BOUND_FILES {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, format!("committed fixture: {path}\n")).unwrap();
    }
    git(&root, &["add", "--", "."]);
    git(&root, &["commit", "-qm", "formal custody fixture"]);
    let revision = git(&root, &["rev-parse", "HEAD"]);
    let clean = bind_source(&root, &revision).unwrap();
    assert_short_candidate_preflight_custody(&root, &revision);
    for (path, key, positive, negative) in cases {
        let changed = [path.to_owned()];
        let selected = selected_proofs(Route::Quality, Some(&changed));
        assert_eq!(selected.len(), 1, "{path}");
        let (selected_key, proof) = selected[0];
        assert_eq!(selected_key, key);
        assert_eq!(proof.path, path);
        assert_eq!(proof.positive.rsplit("::").next(), Some(positive));
        assert_eq!(proof.negative.rsplit("::").next(), Some(negative));
        assert!(selected_proofs(Route::Release, Some(&[])).iter().any(
            |(candidate_key, candidate)| *candidate_key == key
                && candidate.path == path
                && candidate.positive == proof.positive
                && candidate.negative == proof.negative
                && candidate.assertion == proof.assertion
        ));
        let [positive_cfg, negative_cfg] = STANDARD_PROOF_PHASES;
        assert!(proof_arguments(path, positive_cfg).ends_with(&[
            "--output-json",
            "--no-cheating",
            path
        ]));
        assert!(proof_arguments(path, negative_cfg).ends_with(&[
            "--output-json",
            "--no-cheating",
            "--cfg",
            "cockpit_verus_negative",
            path,
        ]));

        let proof_file = root.join(path);
        let bytes = fs::read(&proof_file).unwrap();
        assert_eq!(
            clean.get(path),
            Some(&format!("sha256:{:x}", Sha256::digest(&bytes)))
        );
        fs::write(&proof_file, b"uncommitted replacement").unwrap();
        assert_eq!(
            bind_source(&root, &revision).unwrap_err().to_string(),
            format!("{path}: worktree and tested commit differ")
        );
        fs::write(proof_file, bytes).unwrap();
    }

    let target = root.join("target");
    fs::create_dir(&target).unwrap();
    run::require_verifier_host("linux", "x86_64").unwrap();
    for (os, arch) in [
        ("macos", "x86_64"),
        ("windows", "x86_64"),
        ("linux", "aarch64"),
    ] {
        let progress = phase_report::Progress::start(
            &target,
            json!({"kind":"hci_governance_proof", "testedRevision":revision}),
            Deadline::after(std::time::Duration::from_secs(30)),
        )
        .unwrap();
        let error = progress
            .phase("verifier_provision", "verus", |_| {
                run::require_verifier_host(os, arch)
            })
            .unwrap_err();
        assert!(error.to_string().contains("existing Ubuntu x86_64 job"));
        let report = read_json(&root, "target/hci-governance-proof.json").unwrap();
        assert_eq!(report["state"], "failed");
        assert_eq!(report["complete"], false);
        assert_eq!(report["completedProofIds"], json!([]));
        assert_eq!(report["currentPhase"]["phase"], "verifier_provision");
    }
}

fn assert_short_candidate_preflight_custody(root: &Path, revision: &str) {
    const FAMILY: &str = "parallelCandidateImpactReport";
    const MODEL: &str = "crates/cockpit-cli/tests/formal/parallel_candidate_impact_report.rs";
    const RULE: &str = "crates/cockpit-cli/src/local_repository_gates/impact_handoff_rule.rs";
    const PLAN: &str = "crates/cockpit-cli/src/repository_precheck/candidate_effects/plan_only.rs";
    for input in [RULE, PLAN, MODEL] {
        assert!(
            BOUND_FILES.contains(&input),
            "missing short-plan proof input: {input}"
        );
        assert!(
            selected_proofs(Route::Quality, Some(&[input.to_owned()]))
                .iter()
                .any(|(id, proof)| *id == FAMILY && proof.path == MODEL),
            "unregistered short-plan proof input: {input}"
        );
        let file = root.join(input);
        let original = fs::read(&file).unwrap();
        fs::write(&file, b"wrong uncommitted proof input").unwrap();
        assert_eq!(
            bind_source(root, revision).unwrap_err().to_string(),
            format!("{input}: worktree and tested commit differ")
        );
        fs::write(&file, original).unwrap();
    }
    assert!(ADDITIONAL_NEGATIVES.iter().any(|(cfg, name, proof)| {
        *cfg == "cockpit_verus_short_candidate_preflight_negative"
            && *name == "negativeDescriptiveCandidatePreflightHandoff"
            && proof.path == MODEL
            && proof.positive.ends_with(
                "::candidate_preflight_requires_full_execution_and_exact_complete_evidence",
            )
            && proof
                .negative
                .ends_with("::a_descriptive_plan_cannot_authorize_even_with_no_pending_checks")
            && proof.assertion == "assert(ready)"
    }));
}
