use super::composition_parent_path;
use std::collections::BTreeSet;

#[test]
fn concurrent_composition_parents_remain_unique_at_the_same_clock_tick() {
    let paths = (0..32)
        .map(|_| composition_parent_path(1234, 1_800_000_000_000_000_000))
        .collect::<BTreeSet<_>>();

    assert_eq!(paths.len(), 32, "same-tick parents must not collide");
}

use super::*;

fn predecessor_fixture() -> (CompositionAttempt, CompositionAttempt) {
    let mut previous = super::composition_outcome_adapter_tests::attempt();
    previous.binding.verifier.schema_version = cockpit_protocol::COLLABORATION_SCHEMA_VERSION;
    previous.binding.verifier.capability = cockpit_protocol::COLLABORATION_CAPABILITY.into();
    previous.binding.participant_work_items = vec!["WI-A".into()];
    previous.binding.participant_heads = vec![previous.binding.target_sha.clone()];
    previous.binding.contract_digests = vec![previous.binding.repository_id.clone()];
    previous.attempt_id = "deferred-prior".into();
    previous.isolated_worktree = "/synthetic/retained/composition".into();
    previous.passed = false;
    previous.failure = Some("composition_cleanup_deferred".into());
    previous.cleanup_disposition = CompositionCleanupDisposition::Deferred;
    previous.cleanup = Some(CompositionCleanup {
        attempted: true,
        removed: false,
        error: Some("synthetic retained resource".into()),
    });
    let mut refused = previous.clone();
    refused.attempt_id = "later-refusal".into();
    refused.recorded_at_unix_nanos = 2;
    refused.isolated_worktree.clear();
    refused.execution_outcome = CompositionExecutionOutcome::Failed;
    refused.failure = Some("unsafe_deferred_cleanup_retry:synthetic observation".into());
    refused.cleanup_disposition = CompositionCleanupDisposition::Cleaned;
    refused.cleanup = Some(CompositionCleanup {
        attempted: false,
        removed: true,
        error: None,
    });
    (previous, refused)
}

#[test]
fn deferred_cleanup_remains_effective_after_a_no_worktree_refusal() {
    let (previous, refused) = predecessor_fixture();
    let catalog = CompositionParentCatalog::from_native_observations(
        vec![previous.clone(), refused.clone()],
        vec![],
    )
    .unwrap();
    assert_eq!(
        catalog
            .latest_for_binding(&refused.binding)
            .unwrap()
            .attempt_id,
        previous.attempt_id
    );
    assert_eq!(
        catalog.latest_for_work_item("WI-A").unwrap().attempt_id,
        previous.attempt_id
    );
    assert_eq!(
        catalog
            .view_for_attempt(&refused.attempt_id)
            .unwrap()
            .child_attempt
            .as_ref()
            .unwrap()
            .failure,
        refused.failure
    );

    let dir = tempfile::tempdir().unwrap();
    persist_attempt(dir.path(), &previous).unwrap();
    persist_attempt(dir.path(), &refused).unwrap();
    assert_eq!(
        load_latest_attempt(dir.path(), &refused.binding)
            .unwrap()
            .unwrap()
            .attempt_id,
        previous.attempt_id
    );
}

#[test]
fn protective_predecessor_is_not_lent_to_an_unrelated_lineage_or_a_new_owner() {
    let (mut previous, refused) = predecessor_fixture();
    let catalog = |older: &CompositionAttempt, later: &CompositionAttempt| {
        CompositionParentCatalog::from_native_observations(
            vec![older.clone(), later.clone()],
            vec![],
        )
        .unwrap()
    };
    let mut disjoint = refused.clone();
    disjoint.binding.target_branch = "other-lineage".into();
    assert_eq!(
        catalog(&previous, &disjoint)
            .latest_for_binding(&disjoint.binding)
            .unwrap()
            .attempt_id,
        disjoint.attempt_id
    );
    assert_eq!(
        catalog(&previous, &disjoint)
            .latest_for_work_item("WI-A")
            .unwrap()
            .attempt_id,
        disjoint.attempt_id
    );

    let mut owned = refused.clone();
    owned.isolated_worktree = "/synthetic/different-owned/composition".into();
    assert_eq!(
        catalog(&previous, &owned)
            .latest_for_binding(&owned.binding)
            .unwrap()
            .attempt_id,
        owned.attempt_id
    );

    let mut ambiguous = refused.clone();
    ambiguous.owned_tree_termination_unknown = true;
    assert_eq!(
        catalog(&previous, &ambiguous)
            .latest_for_binding(&ambiguous.binding)
            .unwrap()
            .attempt_id,
        ambiguous.attempt_id
    );

    previous.failure = None;
    previous.passed = true;
    previous.cleanup_disposition = CompositionCleanupDisposition::Cleaned;
    previous.cleanup = Some(CompositionCleanup {
        attempted: true,
        removed: true,
        error: None,
    });
    assert_eq!(
        catalog(&previous, &refused)
            .latest_for_binding(&refused.binding)
            .unwrap()
            .attempt_id,
        refused.attempt_id
    );
}

#[cfg(not(target_os = "linux"))]
#[test]
fn repeat_after_no_worktree_refusal_never_reaches_worktree_creation() {
    let (previous, refused) = predecessor_fixture();
    let dir = tempfile::tempdir().unwrap();
    persist_attempt(dir.path(), &previous).unwrap();
    persist_attempt(dir.path(), &refused).unwrap();
    let original_path = attempt_record_path(dir.path(), &previous.attempt_id);
    let refused_path = attempt_record_path(dir.path(), &refused.attempt_id);
    let unchanged_original = fs::read(&original_path).unwrap();
    let unchanged_refusal = fs::read(&refused_path).unwrap();
    let repeat = run_composition(CompositionInput {
        repository_root: dir.path().join("deliberately-absent-repository"),
        state_dir: dir.path().to_path_buf(),
        binding: refused.binding,
        identity: CompositionIdentity::default(),
        reusable_node_ids: vec![],
        commands: vec![CompositionCommand {
            node_id: "no-effect-if-guarded".into(),
            program: "true".into(),
            args: vec![],
            depends_on: vec![],
            environment: Default::default(),
            input_paths: vec![],
            covered_scenarios: vec![],
            covered_constraints: vec![],
        }],
        preconditions: vec![],
        timeout_seconds: 1,
    })
    .unwrap();
    assert_eq!(repeat.processes_spawned, 0);
    assert!(repeat.isolated_worktree.is_empty());
    assert!(
        repeat
            .failure
            .unwrap()
            .starts_with("unsafe_deferred_cleanup_retry:")
    );
    assert_eq!(
        repeat.reuse_decision.predecessor_attempt_id.as_deref(),
        Some(previous.attempt_id.as_str())
    );
    assert_eq!(fs::read(original_path).unwrap(), unchanged_original);
    assert_eq!(fs::read(refused_path).unwrap(), unchanged_refusal);
}

#[test]
fn exact_legacy_cleanup_and_newest_same_lineage_attempt_win() {
    let (mut previous, mut refused) = predecessor_fixture();
    for (candidate, current) in [
        ((u128::MAX, "a"), (u128::MAX - 1, "z")),
        ((7u128, "same-prefix-b"), (7u128, "same-prefix-a")),
        ((7u128, "same-prefix-a"), (7u128, "same-prefix")),
        ((7u128, "é"), (7u128, "z")),
        ((7u128, "same-prefix"), (7u128, "same-prefix")),
    ] {
        for last_equal in [false, true] {
            assert_eq!(
                predecessor_key_replaces(candidate, Some(current), last_equal),
                if last_equal {
                    candidate >= current
                } else {
                    candidate > current
                }
            );
            assert_eq!(
                predecessor_key_replaces(current, Some(candidate), last_equal),
                if last_equal {
                    current >= candidate
                } else {
                    current > candidate
                }
            );
            assert!(predecessor_key_replaces(candidate, None, last_equal));
        }
    }
    let synthetic_catalog =
        CompositionParentCatalog::from_native_observations(vec![previous.clone()], vec![]).unwrap();
    let mut left = synthetic_catalog
        .view_for_attempt(&previous.attempt_id)
        .unwrap();
    left.recorded_at_unix_nanos = 7;
    left.attempt_id = "same-prefix-a".into();
    let mut right = left.clone();
    right.attempt_id = "same-prefix-b".into();
    assert!(std::ptr::eq(
        super::model::later_catalog_view(&left, &right),
        &right
    ));
    assert!(std::ptr::eq(
        super::model::later_catalog_view(&right, &left),
        &right
    ));
    right.attempt_id = left.attempt_id.clone();
    assert!(std::ptr::eq(
        super::model::later_catalog_view(&left, &right),
        &right
    ));
    assert!(std::ptr::eq(
        super::model::later_catalog_view(&right, &left),
        &left
    ));
    assert!(!predecessor_key_replaces(
        (7, "same-prefix-a"),
        Some((7, "same-prefix-a")),
        false
    ));

    previous.recorded_at_unix_nanos = 1;
    previous.cleanup_disposition = CompositionCleanupDisposition::Cleaned;
    refused.recorded_at_unix_nanos = 3;
    let mut same_tick = previous.clone();
    same_tick.attempt_id = "newest-non-refusal".into();
    same_tick.recorded_at_unix_nanos = previous.recorded_at_unix_nanos;
    for (reason, expected) in [
        ("composition_cleanup_deferred", same_tick.attempt_id.clone()),
        ("composition_cleanup_deferref", refused.attempt_id.clone()),
    ] {
        same_tick.failure = Some(reason.into());
        let records = vec![refused.clone(), previous.clone(), same_tick.clone()];
        let catalog =
            CompositionParentCatalog::from_native_observations(records.clone(), vec![]).unwrap();
        assert_eq!(
            catalog
                .latest_for_binding(&refused.binding)
                .unwrap()
                .attempt_id,
            expected
        );
        let dir = tempfile::tempdir().unwrap();
        for record in records {
            persist_attempt(dir.path(), &record).unwrap();
        }
        assert_eq!(
            load_latest_attempt(dir.path(), &refused.binding)
                .unwrap()
                .unwrap()
                .attempt_id,
            expected
        );
    }
}
