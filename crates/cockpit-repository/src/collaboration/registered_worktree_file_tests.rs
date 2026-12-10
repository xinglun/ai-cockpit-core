use super::*;
use crate::registered_worktree_evidence::read_registered_worktree_file_with_opener;

#[test]
fn opened_active_directory_swap_cannot_redirect_contract_read() {
    let root = tempfile::tempdir().expect("repository root");
    let outside = tempfile::tempdir().expect("outside directory");
    let active_path = root.path().join(".ai/work-items/active");
    fs::create_dir_all(&active_path).expect("active directory");
    let leaf = "WI-test.contract.json";
    fs::write(active_path.join(leaf), b"outside contract bytes").expect("original contract");
    let moved_active = outside.path().join("active");
    let reference = ".ai/work-items/active/WI-test.contract.json";
    let result =
        open_registered_worktree_file_with_opener(root.path(), reference, |parent, leaf| {
            fs::rename(&active_path, &moved_active).expect("move opened directory outside root");
            fs::create_dir_all(&active_path).expect("install an in-repository replacement");
            fs::write(active_path.join(leaf), b"replacement contract bytes")
                .expect("replacement contract");
            let mut options = CapOpenOptions::new();
            options.read(true).follow(FollowSymlinks::No);
            parent
                .open_with(leaf, &options)
                .map(cap_std::fs::File::into_std)
        });
    assert!(
        result.is_err(),
        "persistent directory swap must not admit the moved directory handle"
    );
}

#[test]
fn opened_active_directory_swap_back_race_is_rejected() {
    let root = tempfile::tempdir().expect("repository root");
    let outside = tempfile::tempdir().expect("outside directory");
    let active_path = root.path().join(".ai/work-items/active");
    fs::create_dir_all(&active_path).expect("active directory");
    let leaf = "WI-test.contract.json";
    fs::write(active_path.join(leaf), b"outside contract bytes").expect("contract");
    let moved_active = outside.path().join("active");
    let reference = ".ai/work-items/active/WI-test.contract.json";
    let mut opened_while_outside = Vec::new();

    let result =
        open_registered_worktree_file_with_opener(root.path(), reference, |parent, leaf| {
            fs::rename(&active_path, &moved_active).expect("move opened directory outside root");
            let mut options = CapOpenOptions::new();
            options.read(true).follow(FollowSymlinks::No);
            let mut file = parent
                .open_with(leaf, &options)
                .expect("open the leaf through the held outside directory handle")
                .into_std();
            file.read_to_end(&mut opened_while_outside)
                .expect("read the leaf while the directory is outside");
            fs::rename(&moved_active, &active_path)
                .expect("restore the same directory before checks");
            Ok(file)
        });

    assert_eq!(opened_while_outside, b"outside contract bytes");
    assert!(
        result.is_err(),
        "move-out/open/move-back must not admit bytes read while outside the repository"
    );
}

#[test]
fn opened_active_directory_swap_back_is_rejected_without_timestamp_resolution() {
    struct CoarseTimestampOverride;
    impl CoarseTimestampOverride {
        fn set() -> Self {
            DIRECTORY_CHANGE_TOKEN_OVERRIDE.with(|token| {
                token.set(Some(DirectoryChangeToken([0; 4])));
            });
            Self
        }
    }
    impl Drop for CoarseTimestampOverride {
        fn drop(&mut self) {
            DIRECTORY_CHANGE_TOKEN_OVERRIDE.with(|token| token.set(None));
        }
    }

    let _coarse_timestamps = CoarseTimestampOverride::set();
    let root = tempfile::tempdir().expect("repository root");
    let outside = tempfile::tempdir().expect("outside directory");
    let active_path = root.path().join(".ai/work-items/active");
    fs::create_dir_all(&active_path).expect("active directory");
    let leaf = "WI-test.contract.json";
    fs::write(active_path.join(leaf), b"outside contract bytes").expect("contract");
    let moved_active = outside.path().join("active");
    let reference = ".ai/work-items/active/WI-test.contract.json";

    let result =
        open_registered_worktree_file_with_opener(root.path(), reference, |parent, leaf| {
            fs::rename(&active_path, &moved_active).expect("move opened directory outside root");
            let mut options = CapOpenOptions::new();
            options.read(true).follow(FollowSymlinks::No);
            let mut file = parent
                .open_with(leaf, &options)
                .expect("open leaf through held outside directory handle")
                .into_std();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)
                .expect("read leaf while directory is outside");
            fs::rename(&moved_active, &active_path)
                .expect("restore same directory before post-checks");
            Ok(file)
        });

    assert!(
        result.is_err(),
        "rename detection must not depend on timestamp granularity"
    );
}

#[test]
#[ignore = "spawned by the Contract-bound verification receipt regression"]
fn contract_bound_verification_receipt_child() {}

#[test]
fn outcome_verification_uses_event_bound_bytes_and_digest_bound_contract() {
    let root = tempfile::tempdir().expect("repository root");
    let run_git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(root.path())
                .status()
                .expect("git command")
                .success()
        );
    };
    run_git(&["init", "-q"]);
    run_git(&["config", "user.email", "test@example.invalid"]);
    run_git(&["config", "user.name", "Verification evidence test"]);
    fs::write(root.path().join("README.md"), "initial\n").expect("README");
    run_git(&["add", "."]);
    run_git(&["commit", "-qm", "initial"]);
    run_git(&["branch", "-M", "main"]);
    crate::attach(root.path()).expect("attach repository");
    let work_item_id = "WI-VERIFICATION-CONTRACT-SWAP";
    crate::start_work_item_with_options(
        root.path(),
        work_item_id,
        "verification evidence reader test",
        "require the registered Contract reader during evidence validation",
        &[".ai/**".into(), "README.md".into()],
        &crate::WorkItemStartOptions {
            authority: "authorized".into(),
            out_of_scope: vec!["target/**".into()],
            acceptance_criteria: vec!["Contract identity remains digest bound".into()],
            ..crate::WorkItemStartOptions::default()
        },
    )
    .expect("start provider Work Item");
    let contract_path = root
        .path()
        .join(".ai/work-items/active")
        .join(format!("{work_item_id}.contract.json"));
    crate::preflight_work_item(root.path(), &contract_path).expect("preflight");
    crate::checkpoint_work_item(root.path(), work_item_id).expect("checkpoint");
    let executable = std::env::current_exe().expect("native verification child path");
    let receipt = cockpit_verification::execute_bounded(
        vec![cockpit_verification::VerificationCommand::new(
            "verification-contract-reader",
            executable.to_str().expect("UTF-8 native verification child path"),
            [
                "--ignored",
                "--exact",
                "collaboration::registered_worktree_file_tests::contract_bound_verification_receipt_child",
            ]
            .map(str::to_owned)
            .into(),
            cockpit_verification::VerificationReusePolicy::NeverReuse,
        )],
        1,
    )
    .expect("execute verification receipt");
    assert!(receipt.passed);
    assert_eq!(receipt.processes_spawned, 1);
    assert!(receipt.execution_records[0].spawned);
    let runtime_digest = cockpit_core::Digest::sha256_bytes(b"test-runtime");
    crate::record_verification(
        root.path(),
        work_item_id,
        &serde_json::to_value(receipt).expect("serialize verification receipt"),
        "0.2.113",
        &runtime_digest,
    )
    .expect("record typed verification evidence");

    let evidence_reference = format!(".ai/evidence/{work_item_id}.verification.json");
    let evidence_bytes =
        fs::read(root.path().join(&evidence_reference)).expect("verification evidence bytes");
    let git = GitRepository::discover(root.path()).expect("discover repository");
    let topology = git.topology().expect("repository topology");
    let contract_value: serde_json::Value =
        serde_json::from_slice(&fs::read(&contract_path).expect("Contract bytes"))
            .expect("Contract JSON");
    let contract_digest =
        cockpit_protocol::digest_json(&contract_value).expect("registered Contract digest");
    let runtime = RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: "0.2.113".into(),
        runtime_digest,
        capability: cockpit_protocol::COLLABORATION_CAPABILITY.into(),
    };
    let outcome = cockpit_protocol::ProvidedOutcome {
        outcome_id: "api".into(),
        interface_contract: "api-v1".into(),
        behavior_contract: "stable behavior".into(),
        published_head: topology.head.clone().expect("head"),
        stage: cockpit_protocol::OutcomeStage::ComposableHead,
        evidence_refs: vec![evidence_reference.clone()],
    };
    let provider = WorktreeRegistration {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        repository_id: crate::repository_id(root.path()),
        work_item_id: work_item_id.into(),
        contract_digest,
        worktree_path: topology.repository_root.to_string_lossy().into_owned(),
        branch: topology.branch.expect("branch"),
        head: outcome.published_head.clone(),
        generation: 1,
        declaration: cockpit_protocol::CollaborationDeclaration {
            provided_outcomes: vec![outcome.clone()],
            ..cockpit_protocol::CollaborationDeclaration::default()
        },
        runtime,
        environment: None,
    };
    let publication = CoordinationEvent {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        event_id: "verified-api-publication".into(),
        repository_id: provider.repository_id.clone(),
        work_item_id: work_item_id.into(),
        generation: 1,
        kind: cockpit_protocol::CoordinationEventKind::OutcomePublished,
        source: "test-verification-publication".into(),
        evidence_refs: vec![evidence_reference.clone()],
        evidence_digests: BTreeMap::from([(
            evidence_reference,
            cockpit_core::Digest::sha256_bytes(&evidence_bytes),
        )]),
        outcome_ids: vec!["api".into()],
        environment_change: None,
    };
    let projection = CollaborationProjection {
        registrations: vec![provider.clone()],
        events: vec![publication],
        ..CollaborationProjection::default()
    };

    assert!(verification_evidence_is_complete(&projection, &provider, &outcome).unwrap());

    let bound_reference = outcome.evidence_refs[0].clone();
    let mut invalid_bound_value: serde_json::Value =
        serde_json::from_slice(&evidence_bytes).expect("verification evidence JSON");
    invalid_bound_value["receiptDigest"] = serde_json::json!(format!("sha256:{}", "0".repeat(64)));
    let invalid_bound_bytes =
        serde_json::to_vec(&invalid_bound_value).expect("invalid bound evidence JSON");
    fs::write(root.path().join(&bound_reference), &invalid_bound_bytes)
        .expect("write invalid event-bound evidence");
    let mut invalid_publication = projection.events[0].clone();
    invalid_publication.event_id = "invalid-bound-verification-publication".into();
    invalid_publication.evidence_digests = BTreeMap::from([(
        bound_reference.clone(),
        cockpit_core::Digest::sha256_bytes(&invalid_bound_bytes),
    )]);
    let invalid_projection = CollaborationProjection {
        registrations: vec![provider.clone()],
        events: vec![invalid_publication.clone()],
        ..CollaborationProjection::default()
    };
    let accepted_different_path_bytes = verification_evidence_is_complete_with_reader(
        &invalid_projection,
        &provider,
        &outcome,
        |repository_root, reference| {
            if reference == bound_reference {
                let bound_bytes = read_registered_worktree_file(repository_root, reference)?;
                fs::write(repository_root.join(reference), &evidence_bytes)
                    .map_err(|error| error.to_string())?;
                Ok(bound_bytes)
            } else {
                read_registered_worktree_file(repository_root, reference)
            }
        },
    );
    assert!(
        !accepted_different_path_bytes,
        "semantic verification must use the exact digest-bound evidence bytes, not reopen a swapped path"
    );
    let store = CoordinationStore::open(&git, provider.runtime.clone())
        .expect("open typed publication store");
    store
        .register(provider.clone())
        .expect("register typed publication provider");
    fs::write(root.path().join(&bound_reference), &invalid_bound_bytes)
        .expect("restore invalid event-bound evidence before publication");
    let publication_result = store.publish_validated_outcome_event(
        invalid_publication,
        |event, _inspection, current_provider, bound_evidence| {
            fs::write(root.path().join(&bound_reference), &evidence_bytes)
                .expect("replace path after the store reads digest-bound bytes");
            if verification_evidence_matches_publication_with_bytes(
                event,
                current_provider,
                &outcome,
                bound_evidence,
                &mut read_registered_worktree_file,
            ) {
                Ok(())
            } else {
                Err(CoordinationError::RecoveryRequired(
                    "bound receipt is not a current successful verification".into(),
                ))
            }
        },
    );
    assert!(
        publication_result.is_err(),
        "typed publication must reject when only the post-read replacement is semantically valid"
    );
    assert!(
        store
            .inspect()
            .expect("inspect rejected typed publication")
            .events
            .is_empty(),
        "invalid bound evidence must not leave a durable publication"
    );
    fs::write(root.path().join(&bound_reference), &evidence_bytes)
        .expect("restore valid evidence for the Contract race regression");

    let outside = tempfile::tempdir().expect("outside directory");
    let active_path = root.path().join(".ai/work-items/active");
    let moved_active = outside.path().join("active");
    let mut opened_contract_bytes = Vec::new();
    let accepted = verification_evidence_is_complete_with_reader(
        &projection,
        &provider,
        &outcome,
        |repository_root, reference| {
            if reference.ends_with(".contract.json") {
                read_registered_worktree_file_with_opener(
                    repository_root,
                    reference,
                    |parent, leaf| {
                        fs::rename(&active_path, &moved_active)
                            .expect("move Contract directory outside repository");
                        let mut options = CapOpenOptions::new();
                        options.read(true).follow(FollowSymlinks::No);
                        let mut file = parent
                            .open_with(leaf, &options)
                            .expect("open Contract through moved directory handle")
                            .into_std();
                        file.read_to_end(&mut opened_contract_bytes)
                            .expect("read Contract while outside");
                        fs::rename(&moved_active, &active_path)
                            .expect("restore Contract directory before checks");
                        Ok(file)
                    },
                )
            } else {
                read_registered_worktree_file(repository_root, reference)
            }
        },
    );

    assert_eq!(
        opened_contract_bytes,
        fs::read(&contract_path).expect("Contract bytes")
    );
    assert!(
        !accepted,
        "verification evidence must not admit bytes when the registered Contract reader rejects the move-out/open/move-back race"
    );
}
