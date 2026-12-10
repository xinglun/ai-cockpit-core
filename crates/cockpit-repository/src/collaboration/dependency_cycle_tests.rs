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
    assert!(find_cycles(&registrations).is_empty());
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
}

#[test]
fn dependency_cycle_witness_is_real_and_all_component_members_only_are_blocked() {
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
        ["WI-A", "WI-B", "WI-C", "WI-SELF"]
    );
    assert!(
        projection
            .blockers
            .values()
            .all(|items| items.len() == 1 && items[0].starts_with("dependency_cycle:"))
    );
    assert!(
        projection
            .cycles
            .iter()
            .all(|path| !path.iter().any(|member| member == "WI-C"))
    );
    let mut reversed = CollaborationProjection {
        registrations: rows.into_iter().rev().collect(),
        ..Default::default()
    };
    project_dependency_cycles(&mut reversed);
    assert_eq!(projection.cycles, reversed.cycles);
    assert_eq!(projection.blockers, reversed.blockers);
}
