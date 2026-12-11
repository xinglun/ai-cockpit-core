use super::*;
use cockpit_protocol::{CollaborationDeclaration, OutcomeStage};

thread_local! {
    static GRAPH_STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn measure_graph_step() {
    GRAPH_STEPS.with(|count| count.set(count.get() + 1));
}

fn synthetic_registration(id: &str, targets: &[String]) -> WorktreeRegistration {
    let digest = Digest::sha256_bytes(b"synthetic cycle graph");
    WorktreeRegistration {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        repository_id: digest.clone(),
        work_item_id: id.into(),
        contract_digest: digest.clone(),
        worktree_path: "synthetic".into(),
        branch: "main".into(),
        head: "synthetic".into(),
        generation: 1,
        declaration: CollaborationDeclaration {
            consumed_outcomes: targets
                .iter()
                .map(|provider| ConsumedOutcome {
                    provider_work_item_id: provider.clone(),
                    outcome_id: "synthetic".into(),
                    minimum_stage: OutcomeStage::ComposableHead,
                    verification_required: false,
                })
                .collect(),
            ..Default::default()
        },
        runtime: RuntimeCapabilityBinding {
            schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
            runtime_version: "2.0.2".into(),
            runtime_digest: digest,
            capability: cockpit_protocol::COLLABORATION_CAPABILITY.into(),
        },
        environment: None,
    }
}

#[test]
fn dependency_cycle_projection_walk_budget_does_not_repeat_shared_acyclic_paths() {
    let mut registrations = Vec::new();
    let mut edges = 0;
    for level in 0..=10 {
        for branch in ['A', 'B'] {
            let id = format!("WI-{level:02}-{branch}");
            let targets = if level < 10 {
                let next = level + 1;
                vec![format!("WI-{next:02}-A"), format!("WI-{next:02}-B")]
            } else {
                Vec::new()
            };
            edges += targets.len();
            registrations.push(synthetic_registration(&id, &targets));
        }
    }
    assert!(find_cycles(&registrations).cycles.is_empty());
    let visits = GRAPH_STEPS.with(|count| count.replace(0));
    let budget = 8 * (registrations.len() + edges);
    eprintln!(
        "bounded dependency graph: {} vertices, {edges} edges, {visits} steps",
        registrations.len()
    );
    assert!(
        visits <= budget,
        "shared dependency paths visited {visits} times for {} vertices and {edges} edges; budget {budget}",
        registrations.len()
    );
    let sink = registrations
        .iter_mut()
        .find(|row| row.work_item_id == "WI-10-A")
        .unwrap();
    *sink = synthetic_registration("WI-10-A", &["WI-10-A".into()]);
    let graph = find_cycles(&registrations);
    assert_eq!(graph.cycles.len(), 1);
    assert!(graph.upstream.len() > registrations.len());
    let cycle_visits = GRAPH_STEPS.with(|count| count.replace(0));
    let cycle_budget = 8 * (registrations.len() + edges + 1);
    assert!(
        cycle_visits <= cycle_budget,
        "reverse reachability must not revisit converging consumers: {cycle_visits} > {cycle_budget}"
    );
}

#[test]
fn dependency_cycle_witness_is_real_and_only_reachable_consumers_are_blocked() {
    let row = |id, targets: &[&str]| {
        synthetic_registration(
            id,
            &targets
                .iter()
                .map(|value| (*value).into())
                .collect::<Vec<_>>(),
        )
    };
    let rows = vec![
        row("WI-A", &["WI-B", "WI-C"]),
        row("WI-B", &["WI-A"]),
        row("WI-C", &["WI-A"]),
        row("WI-DEPN", &["WI-A"]),
        row("WI-TRANSITIVE", &["WI-DEPN"]),
        row("WI-SELF", &["WI-SELF"]),
        row("WI-DISJOINT", &[]),
    ];
    let mut projection = CollaborationProjection {
        registrations: rows.clone(),
        ..Default::default()
    };
    project_dependency_cycles(&mut projection);
    let edges = rows
        .iter()
        .flat_map(|row| {
            row.declaration
                .consumed_outcomes
                .iter()
                .map(move |dep| (&row.work_item_id, &dep.provider_work_item_id))
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(projection.cycles.len(), 2);
    for path in &projection.cycles {
        assert_eq!(path.first(), path.last());
        assert!(
            path.windows(2)
                .all(|edge| edges.contains(&(&edge[0], &edge[1]))),
            "{path:?}"
        );
    }
    assert_eq!(
        projection
            .blockers
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [
            "WI-A",
            "WI-B",
            "WI-C",
            "WI-DEPN",
            "WI-SELF",
            "WI-TRANSITIVE"
        ]
    );
    assert!(
        projection
            .blockers
            .values()
            .all(|items| items.len() == 1 && is_cycle_blocker(&items[0]))
    );
    assert!(
        projection
            .cycles
            .iter()
            .all(|path| !path.iter().any(|member| member == "WI-C"))
    );
    assert_eq!(
        upstream_cycle_provider(&projection.blockers["WI-DEPN"][0]),
        Some("WI-A")
    );
    assert_eq!(
        upstream_cycle_provider(&projection.blockers["WI-TRANSITIVE"][0]),
        Some("WI-DEPN")
    );
    let mut reversed = CollaborationProjection {
        registrations: rows.into_iter().rev().collect(),
        ..Default::default()
    };
    project_dependency_cycles(&mut reversed);
    assert_eq!(projection.cycles, reversed.cycles);
    assert_eq!(projection.blockers, reversed.blockers);
}
