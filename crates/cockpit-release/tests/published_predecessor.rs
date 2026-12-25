use cockpit_release::published_predecessor::{
    PairPurpose, PublishedRelease, immediate_predecessor, select_published_predecessor,
};

fn releases(json: &str) -> Vec<Vec<PublishedRelease>> {
    serde_json::from_str(json).unwrap()
}

#[test]
fn formal_routes_reject_stale_explicit_predecessors_and_keep_first_release_distinct() {
    let before = releases(
        r#"[
        [{"tag_name":"v2.0.0","draft":false,"prerelease":false}],
        [{"tag_name":"v2.0.9","draft":true,"prerelease":false},
         {"tag_name":"v2.0.3","draft":false,"prerelease":true},
         {"tag_name":"v2.0.1","draft":false,"prerelease":false}]
    ]"#,
    );
    let mut after = before.clone();
    after.extend(releases(
        r#"[[{"tag_name":"v2.0.2","draft":false,"prerelease":false}]]"#,
    ));
    for (inventory, purpose) in [
        (&before, PairPurpose::BeforePublication),
        (&after, PairPurpose::AfterPublication),
    ] {
        let error =
            select_published_predecessor(inventory, "v2.0.2", Some("v2.0.0"), purpose).unwrap_err();
        assert!(error.contains("v2.0.1"), "{error}");
        assert!(select_published_predecessor(inventory, "v2.0.2", None, purpose).is_err());
        assert_eq!(
            select_published_predecessor(inventory, "v2.0.2", Some("v2.0.1"), purpose).unwrap(),
            Some("v2.0.1")
        );
    }
    assert_eq!(
        select_published_predecessor(
            &after,
            "v2.0.2",
            Some("v2.0.0"),
            PairPurpose::HistoricalCompatibility
        )
        .unwrap(),
        Some("v2.0.0")
    );
    assert_eq!(
        select_published_predecessor(&[vec![]], "v1.0.0", None, PairPurpose::BeforePublication)
            .unwrap(),
        None
    );
    assert!(
        select_published_predecessor(&[], "v1.0.0", None, PairPurpose::BeforePublication).is_err()
    );
    assert!(
        select_published_predecessor(&[vec![]], "v1.0.0", None, PairPurpose::AfterPublication)
            .is_err()
    );
}

#[test]
fn latest_eligible_version_is_independent_of_inventory_order() {
    let mut inventory = releases(
        r#"[
        [{"tag_name":"v2.0.1","draft":false,"prerelease":false},
         {"tag_name":"v2.0.2","draft":false,"prerelease":false},
         {"tag_name":"v2.0.3","draft":false,"prerelease":false}],
        [{"tag_name":"v1.99.99","draft":false,"prerelease":false},
         {"tag_name":"v2.0.01","draft":false,"prerelease":false},
         {"tag_name":"v2.0.3","draft":true,"prerelease":false},
         {"tag_name":"v2.0.2","draft":false,"prerelease":true},
         {"tag_name":"v1.99.99","draft":false,"prerelease":false}]
    ]"#,
    );
    for _ in 0..2 {
        assert_eq!(immediate_predecessor(&inventory, "v2.0.2"), Some("v2.0.1"));
        assert_eq!(
            immediate_predecessor(&inventory, "v2.0.1"),
            Some("v1.99.99")
        );
        assert_eq!(immediate_predecessor(&inventory, "v1.0.0"), None);
        inventory.reverse();
        for page in &mut inventory {
            page.reverse();
        }
    }
}
