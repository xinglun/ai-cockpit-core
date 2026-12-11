use super::*;

pub(super) use rule::dependency_cycle_reaches_consumer;
use rule::{dependency_component_blocks, dependency_graph_claim};

#[path = "dependency_cycle_rule.rs"]
mod rule;

pub(super) struct DependencyCycle {
    pub(super) members: Vec<String>,
    pub(super) witness: Vec<String>,
}

pub(super) struct DependencyGraphCycles {
    pub(super) cycles: Vec<DependencyCycle>,
    pub(super) upstream: Vec<UpstreamCycle>,
}

pub(super) struct UpstreamCycle {
    pub(super) consumer: String,
    pub(super) direct_provider: String,
    pub(super) cycle_anchor: String,
}

pub(super) fn find_cycles(registrations: &[WorktreeRegistration]) -> DependencyGraphCycles {
    let source = registrations
        .iter()
        .map(|registration| (registration.work_item_id.as_str(), registration))
        .collect::<BTreeMap<_, _>>();
    let ids = source.keys().copied().collect::<Vec<_>>();
    let indices = ids
        .iter()
        .copied()
        .enumerate()
        .map(|(index, id)| (id, index))
        .collect::<BTreeMap<_, _>>();
    let mut graph = vec![Vec::new(); ids.len()];
    let mut reverse = vec![Vec::new(); ids.len()];
    for (node, registration) in source.values().enumerate() {
        let targets = &mut graph[node];
        targets.extend(
            registration
                .declaration
                .consumed_outcomes
                .iter()
                .filter_map(|dependency| {
                    indices
                        .get(dependency.provider_work_item_id.as_str())
                        .copied()
                }),
        );
        targets.sort_unstable();
        targets.dedup();
        for &target in targets.iter() {
            reverse[target].push(node);
        }
    }

    let order = finishing_order(&graph);
    let mut seen = vec![false; ids.len()];
    let mut owner = vec![None; ids.len()];
    let mut parents = vec![None; ids.len()];
    let mut result = Vec::new();
    for anchor in order.into_iter().rev() {
        if !claim(&mut seen[anchor]) {
            continue;
        }
        let mut members = vec![anchor];
        let mut todo = vec![anchor];
        owner[anchor] = Some(anchor);
        while let Some(node) = todo.pop() {
            for &previous in &reverse[node] {
                measure_step();
                if claim(&mut seen[previous]) {
                    parents[previous] = Some(node);
                    owner[previous] = Some(anchor);
                    members.push(previous);
                    todo.push(previous);
                }
            }
        }

        let self_edge = graph[anchor].binary_search(&anchor).is_ok();
        if !dependency_component_blocks!(members.len(), self_edge) {
            continue;
        }
        members.sort_unstable();
        let mut witness = vec![ids[anchor].to_owned()];
        let mut current = if members.len() == 1 {
            anchor
        } else {
            graph[anchor]
                .iter()
                .copied()
                .find(|&target| target != anchor && owner[target] == Some(anchor))
                .expect("a multi-node strongly connected component has an internal edge")
        };
        while current != anchor {
            measure_step();
            witness.push(ids[current].to_owned());
            current = parents[current]
                .expect("every non-anchor component member has a reverse-tree parent");
        }
        witness.push(ids[anchor].to_owned());
        result.push(DependencyCycle {
            members: members
                .into_iter()
                .map(|member| ids[member].to_owned())
                .collect(),
            witness,
        });
    }
    result.sort_unstable_by(|left, right| left.members.cmp(&right.members));
    let upstream = propagate_to_consumers(&ids, &indices, &graph, &reverse, &result);
    DependencyGraphCycles {
        cycles: result,
        upstream,
    }
}

fn propagate_to_consumers(
    ids: &[&str],
    indices: &BTreeMap<&str, usize>,
    graph: &[Vec<usize>],
    reverse: &[Vec<usize>],
    cycles: &[DependencyCycle],
) -> Vec<UpstreamCycle> {
    if cycles.is_empty() {
        return Vec::new();
    }
    let mut pending = VecDeque::new();
    let mut cycle_anchor = vec![None; ids.len()];
    for cycle in cycles {
        let anchor = indices[cycle.witness[0].as_str()];
        for member in &cycle.members {
            let member = indices[member.as_str()];
            cycle_anchor[member] = Some(anchor);
            pending.push_back(member);
        }
    }
    let is_member = cycle_anchor.iter().map(Option::is_some).collect::<Vec<_>>();
    while let Some(provider) = pending.pop_front() {
        for &consumer in &reverse[provider] {
            measure_step();
            if cycle_anchor[consumer].is_none()
                && dependency_cycle_reaches_consumer!(true, cycle_anchor[provider].is_some())
            {
                cycle_anchor[consumer] = cycle_anchor[provider];
                pending.push_back(consumer);
            }
        }
    }
    let mut upstream = Vec::new();
    for (consumer, dependencies) in graph.iter().enumerate() {
        if is_member[consumer] || cycle_anchor[consumer].is_none() {
            continue;
        }
        for &provider in dependencies {
            measure_step();
            if let Some(anchor) = cycle_anchor[provider] {
                upstream.push(UpstreamCycle {
                    consumer: ids[consumer].into(),
                    direct_provider: ids[provider].into(),
                    cycle_anchor: ids[anchor].into(),
                });
            }
        }
    }
    upstream
}

fn claim(seen: &mut bool) -> bool {
    measure_step();
    let (first, updated) = dependency_graph_claim!(*seen);
    *seen = updated;
    first
}

fn finishing_order(graph: &[Vec<usize>]) -> Vec<usize> {
    let mut order = Vec::with_capacity(graph.len());
    let mut seen = vec![false; graph.len()];
    let mut stack = Vec::new();
    for root in 0..graph.len() {
        if !claim(&mut seen[root]) {
            continue;
        }
        stack.push((root, graph[root].iter()));
        while let Some((_, neighbors)) = stack.last_mut() {
            if let Some(&dependency) = neighbors.next() {
                measure_step();
                if claim(&mut seen[dependency]) {
                    stack.push((dependency, graph[dependency].iter()));
                }
            } else {
                let (finished, _) = stack.pop().expect("a DFS frame was just observed");
                order.push(finished);
            }
        }
    }
    order
}

fn measure_step() {
    #[cfg(test)]
    super::dependency_cycle_tests::measure_graph_step();
}
