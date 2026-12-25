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

#[test]
fn all_three_node_dependency_graphs_match_independent_transitive_closure() {
    let names = ["WI-A", "WI-B", "WI-C"];
    for mask in 0u16..(1 << 9) {
        let mut edges = [[false; 3]; 3];
        for (from, row) in edges.iter_mut().enumerate() {
            for (to, edge) in row.iter_mut().enumerate() {
                *edge = mask & (1 << (3 * from + to)) != 0;
            }
        }
        let registrations = names
            .iter()
            .enumerate()
            .map(|(from, name)| {
                let targets = names
                    .iter()
                    .enumerate()
                    .filter(|(to, _)| edges[from][*to])
                    .map(|(_, id)| (*id).to_owned())
                    .collect::<Vec<_>>();
                synthetic_registration(name, &targets)
            })
            .collect::<Vec<_>>();
        let mut reach = edges;
        for through in 0..3 {
            for from in 0..3 {
                for to in 0..3 {
                    reach[from][to] |= reach[from][through] && reach[through][to];
                }
            }
        }
        let graph = find_cycles(&registrations);
        let index = |id: &str| names.iter().position(|name| *name == id).unwrap();
        let expected_members = (0..3).filter(|&i| reach[i][i]).collect::<BTreeSet<_>>();
        let mut actual_members = BTreeSet::new();
        for cycle in &graph.cycles {
            assert!(!cycle.members.is_empty(), "mask={mask}");
            assert_eq!(cycle.witness.first(), cycle.witness.last(), "mask={mask}");
            assert!(cycle.witness.len() >= 2, "mask={mask}");
            for pair in cycle.witness.windows(2) {
                assert!(
                    edges[index(&pair[0])][index(&pair[1])],
                    "mask={mask}, {pair:?}"
                );
            }
            for member in &cycle.members {
                let from = index(member);
                assert!(actual_members.insert(from), "mask={mask}, duplicate member");
                for other in &cycle.members {
                    assert!(
                        reach[from][index(other)],
                        "mask={mask}, not strongly connected"
                    );
                }
                for to in 0..3 {
                    if reach[from][to] && reach[to][from] {
                        assert!(
                            cycle.members.iter().any(|id| index(id) == to),
                            "mask={mask}, incomplete component"
                        );
                    }
                }
            }
        }
        assert_eq!(actual_members, expected_members, "mask={mask}");
        let mut expected_upstream = BTreeSet::new();
        for (consumer, outgoing) in edges.iter().enumerate() {
            if expected_members.contains(&consumer) {
                continue;
            }
            for (provider, &consumes) in outgoing.iter().enumerate() {
                if consumes
                    && expected_members
                        .iter()
                        .any(|&anchor| reach[provider][anchor])
                {
                    expected_upstream.insert((consumer, provider));
                }
            }
        }
        let mut actual_upstream = BTreeSet::new();
        for upstream in &graph.upstream {
            let consumer = index(&upstream.consumer);
            let provider = index(&upstream.direct_provider);
            let anchor = index(&upstream.cycle_anchor);
            assert!(
                actual_upstream.insert((consumer, provider)),
                "mask={mask}, duplicate upstream"
            );
            assert!(
                expected_members.contains(&anchor) && reach[provider][anchor],
                "mask={mask}, invalid anchor"
            );
        }
        assert_eq!(actual_upstream, expected_upstream, "mask={mask}");
    }
}

#[test]
fn converging_dependency_cycles_preserve_direct_provider_anchor() {
    let row = |id, targets: &[&str]| {
        synthetic_registration(
            id,
            &targets
                .iter()
                .map(|value| (*value).into())
                .collect::<Vec<_>>(),
        )
    };
    let mut rows = vec![
        row("WI-A", &["WI-A"]),
        row("WI-B", &["WI-B"]),
        row("WI-C", &["WI-B", "WI-UNKNOWN", "WI-A", "WI-B"]),
        row("WI-D", &["WI-C", "WI-B"]),
    ];
    for _ in 0..2 {
        let graph = find_cycles(&rows);
        assert_eq!(graph.cycles.len(), 2);
        assert_eq!(graph.cycles[0].members, ["WI-A"]);
        assert_eq!(graph.cycles[1].members, ["WI-B"]);
        assert_eq!(graph.cycles[0].witness, ["WI-A", "WI-A"]);
        assert_eq!(graph.cycles[1].witness, ["WI-B", "WI-B"]);
        assert_eq!(
            graph
                .upstream
                .iter()
                .map(|edge| (
                    edge.consumer.as_str(),
                    edge.direct_provider.as_str(),
                    edge.cycle_anchor.as_str(),
                ))
                .collect::<Vec<_>>(),
            [
                ("WI-C", "WI-A", "WI-A"),
                ("WI-C", "WI-B", "WI-B"),
                ("WI-D", "WI-B", "WI-B"),
                ("WI-D", "WI-C", "WI-A"),
            ]
        );
        rows.reverse();
        for registration in &mut rows {
            registration.declaration.consumed_outcomes.reverse();
        }
    }
}
