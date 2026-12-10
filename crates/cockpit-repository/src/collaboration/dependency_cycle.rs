use super::*;

use rule::{dependency_component_blocks, dependency_graph_claim};

#[path = "dependency_cycle_rule.rs"]
mod rule;

pub(super) struct DependencyCycle {
    pub(super) members: Vec<String>,
    pub(super) witness: Vec<String>,
}

pub(super) fn find_cycles(registrations: &[WorktreeRegistration]) -> Vec<DependencyCycle> {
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
    result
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
