use super::*;
#[test]
fn expanded_selection_preserves_aliases_order_and_refuses_ambiguous_inventory() {
    let inventory = vec!["package-a".into(), "package-b".into(), "docs".into()];
    let declarations = std::collections::BTreeMap::from([
        (
            "workspace".into(),
            vec!["package-a".into(), "package-b".into()],
        ),
        ("docs".into(), vec!["docs".into()]),
    ]);
    assert_eq!(
        resolve_execution_node_selection(&inventory, &declarations, &[]).unwrap(),
        inventory
    );
    assert_eq!(
        resolve_execution_node_selection(&inventory, &declarations, &["workspace".into()]).unwrap(),
        vec!["package-a", "package-b"]
    );
    assert_eq!(
        resolve_execution_node_selection(
            &inventory,
            &declarations,
            &["docs".into(), "package-a".into()]
        )
        .unwrap(),
        vec!["package-a", "docs"]
    );
    for invalid in [
        vec!["workspace".into(), "package-a".into()],
        vec!["missing".into()],
        vec!["docs".into(), "docs".into()],
    ] {
        assert!(resolve_execution_node_selection(&inventory, &declarations, &invalid).is_err());
    }
    for ambiguous in [vec![], vec!["package-a".into()]] {
        let declarations = std::collections::BTreeMap::from([("docs".into(), ambiguous)]);
        assert!(
            resolve_execution_node_selection(&inventory, &declarations, &["docs".into()]).is_err()
        );
    }
}
#[test]
fn declared_node_selection_preserves_inventory_order_and_rejects_unknown_duplicate_ids() {
    super::run_cli_parser_test(
        check_declared_node_selection_preserves_inventory_order_and_rejects_unknown_duplicate_ids,
    );
}

fn check_declared_node_selection_preserves_inventory_order_and_rejects_unknown_duplicate_ids() {
    let request = |id: &str| RepositoryVerificationRequest {
        node_id: id.into(),
        program: "cargo".into(),
        args: vec!["fmt".into()],
        scope: vec!["**".into()],
        stage: "task".into(),
        runner: "local".into(),
        runtime_digest: "runtime".into(),
        base_commit: None,
        workers: 1,
        work_item_id: Some("WI-X".into()),
        timeout_seconds: Some(30),
        policy: RepositoryVerificationPolicy::NeverReuse,
    };
    let selected = select_declared_nodes(
        vec![request("first"), request("second")],
        &["second".into()],
    )
    .unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].node_id, "second");
    assert_eq!(selected[0].program, "cargo");
    assert!(select_declared_nodes(vec![request("first")], &["unknown".into()]).is_err());
    assert!(
        select_declared_nodes(vec![request("first")], &["first".into(), "first".into()]).is_err()
    );
    assert!(select_declared_nodes(vec![request("first"), request("first")], &[]).is_err());
    let both = select_declared_nodes(
        vec![request("first"), request("second")],
        &["second".into(), "first".into()],
    )
    .unwrap();
    assert_eq!(
        both.iter().map(|r| r.node_id.as_str()).collect::<Vec<_>>(),
        vec!["first", "second"]
    );
}
fn check_declared_node_parser_rejects_execution_overrides_and_requires_wi() {
    for argv in [
        vec!["ai-cockpit", "verify", "--repo", ".", "--node", "n"],
        vec![
            "ai-cockpit",
            "verify",
            "--repo",
            ".",
            "--work-item",
            "WI-X",
            "--node",
            "n",
            "--command",
            "sh",
        ],
        vec![
            "ai-cockpit",
            "verify",
            "--repo",
            ".",
            "--work-item",
            "WI-X",
            "--node",
            "n",
            "--args",
            "-c,true",
        ],
        vec![
            "ai-cockpit",
            "verify",
            "--repo",
            ".",
            "--work-item",
            "WI-X",
            "--node",
            "n",
            "--archived-recovery",
        ],
    ] {
        assert!(Cli::try_parse_from(argv).is_err());
    }
    assert!(
        Cli::try_parse_from([
            "ai-cockpit",
            "verify",
            "--repo",
            ".",
            "--work-item",
            "WI-X",
            "--node",
            "canonical",
            "--plan-only"
        ])
        .is_ok()
    );
}

#[test]
fn declared_node_parser_rejects_execution_overrides_and_requires_wi() {
    std::thread::Builder::new()
        .stack_size(4 * 1024 * 1024)
        .spawn(check_declared_node_parser_rejects_execution_overrides_and_requires_wi)
        .expect("spawn CLI parser check")
        .join()
        .expect("CLI parser check")
}
