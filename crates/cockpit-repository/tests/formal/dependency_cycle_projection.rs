use vstd::prelude::*;

#[path = "../../src/collaboration/dependency_witness_walk_rule.rs"]
mod witness_walk_rule;
use witness_walk_rule::{dependency_reverse_parent_at, dependency_reverse_parent_slot, dependency_witness_walk};

#[path = "../../src/collaboration/dependency_cycle_rule.rs"]
mod rule;
use rule::{
    dependency_component_blocks, dependency_cycle_reaches_consumer, dependency_discover_consumer_anchor,
    dependency_graph_claim, dependency_index_discovery,
};

verus! {
    fn claim(seen: bool) -> (result: (bool, bool))
        ensures
            result.0 == !seen,
            result.1,
    {
        dependency_graph_claim!(seen)
    }

    spec fn has_edge(outgoing: Set<usize>, anchor: usize) -> bool {
        outgoing.contains(anchor)
    }

    proof fn blocks_component(members: usize, anchor: usize, outgoing: Set<usize>) -> (blocks: bool)
        ensures
            members > 1 ==> blocks,
            members == 1 ==> (blocks == outgoing.contains(anchor)),
            blocks <==> (members > 1 || outgoing.contains(anchor)),
            members == 0 ==> blocks == outgoing.contains(anchor),
    {
        dependency_component_blocks!(members, anchor, outgoing, has_edge)
    }

    fn revisiting_a_discovered_node_does_not_schedule_more_work() {
        let first = claim(false);
        let retry = claim(first.1);
        let retry_again = claim(retry.1);
        proof {
            assert(first.0 && !retry.0 && !retry_again.0);
        }
    }

    proof fn a_standalone_node_is_not_a_cycle_without_its_own_edge() {
        let ordinary = blocks_component(1, 0usize, Set::empty());
        let self_cycle = blocks_component(1, 0usize, Set::empty().insert(0usize));
        let mutual = blocks_component(2, 0usize, Set::empty());
        assert(!ordinary && self_cycle && mutual);
    }

    spec fn selected_provider(selected: Set<(Seq<u8>, Seq<u8>)>, provider: Seq<u8>) -> bool {
        exists|outcome: Seq<u8>| #[trigger] selected.contains((provider, outcome))
    }

    proof fn only_a_consumed_edge_to_a_cycle_reaching_provider_blocks(
        upstream_provider: Option<Seq<u8>>, selected: Set<(Seq<u8>, Seq<u8>)>,
    ) -> (blocked: bool)
        ensures
            blocked <==> match upstream_provider {
                Some(provider) => selected_provider(selected, provider),
                None => false,
            },
    {
        dependency_cycle_reaches_consumer!(upstream_provider, selected, selected_provider)
    }

    spec fn node_seen(seen: Seq<bool>, node: int) -> bool { seen[node] }

    spec fn claim_updated(seen: Seq<bool>, node: int) -> Seq<bool> {
        seen.update(node, dependency_graph_claim!(node_seen(seen, node)).1)
    }

    proof fn graph_index_claim_mutates_only_exact_slot(seen: Seq<bool>, node: int)
        requires 0 <= node < seen.len(),
        ensures
            dependency_graph_claim!(node_seen(seen, node)).0 == !seen[node],
            claim_updated(seen, node)[node],
            forall|other: int| 0 <= other < seen.len() && other != node ==>
                #[trigger] claim_updated(seen, node)[other] == seen[other],
    {}

    spec fn real_dependency_path(edges: Set<(usize, usize)>, path: Seq<usize>) -> bool {
        path.len() > 0 && forall|i: int| 0 <= i && i + 1 < path.len() ==>
            #[trigger] edges.contains((path[i], path[i + 1]))
    }

    proof fn typed_consumer_discovery_never_reclaims_existing_anchor(
        consumer: Option<usize>, provider: Option<usize>,
    ) {
        let next = dependency_discover_consumer_anchor!(consumer, provider);
        assert(next == (if consumer.is_none() { provider } else { None }));
    }

    proof fn reverse_edge_discovery_preserves_actual_path_witness(
        edges: Set<(usize, usize)>,
        consumer: usize, provider: usize, anchor: usize, prior_path: Seq<usize>,
    )
        requires
            real_dependency_path(edges, prior_path),
            prior_path[0] == provider,
            prior_path[prior_path.len() - 1] == anchor,
            edges.contains((consumer, provider)),
        ensures
            real_dependency_path(edges, seq![consumer] + prior_path),
            (seq![consumer] + prior_path)[0] == consumer,
            (seq![consumer] + prior_path)[prior_path.len() as int] == anchor,
    {
        let next = dependency_discover_consumer_anchor!(None::<usize>, Some(anchor));
        assert(next == Some(anchor));
        let extended = seq![consumer] + prior_path;
        assert forall|i: int| 0 <= i && i + 1 < extended.len() implies
            #[trigger] edges.contains((extended[i], extended[i + 1])) by {
            if i == 0 {
                assert(extended[0] == consumer);
                assert(extended[1] == provider);
            } else {
                assert(extended.len() == prior_path.len() + 1);
                assert(0 <= i - 1 && (i - 1) + 1 < prior_path.len());
                assert(extended[i] == prior_path[i - 1]);
                assert(extended[i + 1] == prior_path[i]);
                assert(edges.contains((prior_path[i - 1], prior_path[(i - 1) + 1])));
            }
        }
    }

    #[cfg(cockpit_verus_negative_dependency_anchor_repeat)]
    proof fn already_discovered_consumer_cannot_be_scheduled_again() {
        let next = dependency_discover_consumer_anchor!(Some(3usize), Some(4usize));
        assert(next.is_some());
    }

    #[cfg(cockpit_verus_negative_upstream_cycle)]
    proof fn unrelated_or_unselected_consumption_cannot_project_cycle_blocker() {
        let selected = Set::empty().insert((seq![1u8], seq![9u8]));
        let unrelated = only_a_consumed_edge_to_a_cycle_reaching_provider_blocks(None, selected);
        let unselected = only_a_consumed_edge_to_a_cycle_reaching_provider_blocks(Some(seq![2u8]), selected);
        assert(seq![1u8][0] == 1u8);
        assert(seq![2u8][0] == 2u8);
        assert(seq![1u8] != seq![2u8]);
        assert forall|outcome: Seq<u8>| !#[trigger] selected.contains((seq![2u8], outcome)) by {
            assert((seq![2u8], outcome) != (seq![1u8], seq![9u8]));
            assert(!Set::<(Seq<u8>, Seq<u8>)>::empty().contains((seq![2u8], outcome)));
            assert(selected.contains((seq![2u8], outcome)) ==
                (Set::<(Seq<u8>, Seq<u8>)>::empty().contains((seq![2u8], outcome))
                    || (seq![2u8], outcome) == (seq![1u8], seq![9u8])));
        }
        assert(unrelated || unselected);
    }

    #[cfg(cockpit_verus_negative)]
    fn revisiting_an_already_seen_node_cannot_schedule_it() {
        let first = claim(false);
        let retry = claim(first.1);
        proof { assert(retry.0); }
    }

    #[cfg(cockpit_verus_negative_cycle_scope)]
    proof fn an_unrelated_singleton_cannot_be_cycle_blocked() {
        let ordinary = blocks_component(1, 0usize, Set::empty());
        assert(ordinary);
    }
    spec fn observed(a: Seq<Option<usize>>, i: usize) -> Option<usize> { a[i as int] }
    spec fn indexed(a: Seq<Option<usize>>, c: usize, p: usize) -> Option<(usize,usize)> {
        dependency_index_discovery!(a,c,p,observed)
    }
    spec fn apply(a: Seq<Option<usize>>, q: Seq<usize>, d: Option<(usize,usize)>) -> (Seq<Option<usize>>,Seq<usize>) {
        match d {
            Some((n,k)) => (a.update(n as int,Some(k)),q.push(n)),
            None => (a,q),
        }
    }
    proof fn exact_local_reverse_step(a: Seq<Option<usize>>,q: Seq<usize>,c:usize,p:usize)
        requires c<a.len(),p<a.len(),
        ensures
            indexed(a,c,p) == if a[c as int].is_none() {
                match a[p as int] { Some(k)=>Some((c,k)),None=>None }
            } else {None},
            apply(a,q,indexed(a,c,p)).0.len()==a.len(),
            forall|i:int| 0<=i<a.len() && i!=c as int ==> #[trigger] apply(a,q,indexed(a,c,p)).0[i]==a[i],
            a[c as int].is_some() || a[p as int].is_none() ==> apply(a,q,indexed(a,c,p)) == (a,q),
            a[c as int].is_none() && a[p as int].is_some() ==>
                apply(a,q,indexed(a,c,p)) == (a.update(c as int,a[p as int]),q.push(c)),
    {
        match indexed(a,c,p) {
            Some((n,k)) => {assert(n==c);assert(a[p as int]==Some(k));},
            None=>{},
        }
    }
    proof fn discovered_slot_not_repeated(a:Seq<Option<usize>>,q:Seq<usize>,c:usize,p:usize,p2:usize)
        requires c<a.len(),p<a.len(),p2<a.len(),a[c as int].is_none(),a[p as int].is_some(),
        ensures indexed(apply(a,q,indexed(a,c,p)).0,c,p2).is_none(),
    {
        exact_local_reverse_step(a,q,c,p);
        let after=apply(a,q,indexed(a,c,p)).0;
        assert(after[c as int]==a[p as int]);
        exact_local_reverse_step(after,q,c,p2);
    }
    proof fn indexed_step_preserves_path_witness(e:Set<(usize,usize)>,a:Seq<Option<usize>>,q:Seq<usize>,
        c:usize,p:usize,k:usize,path:Seq<usize>)
        requires c<a.len(),p<a.len(),k<a.len(),a[c as int].is_none(),a[p as int]==Some(k),
            real_dependency_path(e,path),path[0]==p,path[path.len()-1]==k,e.contains((c,p)),
        ensures
            apply(a,q,indexed(a,c,p)).0[c as int]==Some(k),
            apply(a,q,indexed(a,c,p)).1==q.push(c),
            real_dependency_path(e,seq![c]+path),(seq![c]+path)[0]==c,(seq![c]+path)[path.len() as int]==k,
    {
        exact_local_reverse_step(a,q,c,p);
        reverse_edge_discovery_preserves_actual_path_witness(e,c,p,k,path);
    }
    #[cfg(cockpit_verus_negative_dependency_wrong_consumer)]
    proof fn wrong_consumer_cannot_be_enqueued() {
        let a=seq![None::<usize>,Some(2usize),Some(2usize)];
        let q=Seq::<usize>::empty();
        exact_local_reverse_step(a,q,0,1);
        assert(apply(a,q,indexed(a,0,1)).1==seq![1usize]);
    }
    #[cfg(cockpit_verus_negative_dependency_overwrite)]
    proof fn previously_discovered_consumer_cannot_be_overwritten() {
        let a=seq![Some(0usize),Some(1usize)];
        let q=Seq::<usize>::empty();
        exact_local_reverse_step(a,q,0,1);
        assert(apply(a,q,indexed(a,0,1)).0[0]==Some(1usize));
    }

    spec fn parent_tree(edges:Set<(usize,usize)>, parents:Seq<Option<usize>>, ranks:Seq<Option<nat>>, root:usize) -> bool {
        parents.len() == ranks.len() && root < parents.len() &&
        ranks[root as int] == Some(0nat) &&
        forall|i:int| 0<=i<parents.len() && #[trigger] ranks[i].is_some() && i != root ==>
            parents[i].is_some() && parents[i].unwrap() < parents.len() &&
            ranks[parents[i].unwrap() as int].is_some() &&
            ranks[i].unwrap() == ranks[parents[i].unwrap() as int].unwrap()+1 &&
            edges.contains((i as usize, parents[i].unwrap()))
    }
    proof fn initial_parent_tree(edges:Set<(usize,usize)>, parents:Seq<Option<usize>>, root:usize)
        requires root < parents.len()
        ensures parent_tree(edges,parents,Seq::new(parents.len(), |i:int| if i==root {Some(0nat)} else {None}),root),
    {}
    proof fn discover_parent(
        edges:Set<(usize,usize)>, parents:Seq<Option<usize>>, ranks:Seq<Option<nat>>, root:usize,
        new:usize, from:usize,
    )
        requires parent_tree(edges,parents,ranks,root), new < parents.len(), from < parents.len(),
            ranks[new as int].is_none(), ranks[from as int].is_some(), edges.contains((new,from)),
        ensures parent_tree(edges,parents.update(new as int, dependency_reverse_parent_slot!(from)),
            ranks.update(new as int, Some(ranks[from as int].unwrap()+1)), root),
    {
        let next = parents.update(new as int,dependency_reverse_parent_slot!(from));
        let rs = ranks.update(new as int,Some(ranks[from as int].unwrap()+1));
        assert(new != root && new != from);
        assert forall|i:int| 0<=i<next.len() && #[trigger] rs[i].is_some() && i != root implies
            next[i].is_some() && next[i].unwrap() < next.len() &&
            rs[next[i].unwrap() as int].is_some() &&
            rs[i].unwrap() == rs[next[i].unwrap() as int].unwrap()+1 &&
            edges.contains((i as usize,next[i].unwrap()))
        by {
            if i != new {
                assert(ranks[i].is_some());
                assert(parents[i].unwrap() != new);
            }
        }
    }
    proof fn append_edge(edges:Set<(usize,usize)>, p:Seq<usize>, next:usize)
        requires real_dependency_path(edges,p), edges.contains((p[p.len()-1],next)),
        ensures real_dependency_path(edges,p.push(next))
    {
        let q = p.push(next);
        assert forall|i:int| 0<=i && i+1<q.len() implies #[trigger] edges.contains((q[i],q[i+1])) by {
            if i+1 == p.len() {
                assert(q[i] == p[p.len()-1] && q[i+1]==next);
            } else {
                assert(q[i]==p[i] && q[i+1]==p[i+1]);
            }
        }
    }
    fn discovered_parent_slot(from: usize) -> (slot:Option<usize>)
        ensures slot == Some(from)
    { dependency_reverse_parent_slot!(from) }

    fn push_witness_node(witness: &mut Vec<usize>, ids:&[usize], node:usize)
        requires node<ids.len()
        ensures final(witness)@ == old(witness)@.push(ids@[node as int])
    {
        witness.push(ids[node]);
    }

    fn witness_parent(parents:&[Option<usize>], current:usize) -> (next:usize)
        requires current<parents.len(), parents@[current as int].is_some()
        ensures next == parents@[current as int].unwrap()
    {
        dependency_reverse_parent_at!(parents,current).unwrap()
    }

    fn witness_indices(
        anchor:usize, first:usize, ids:&[usize], parents:&[Option<usize>],
        Ghost(edges):Ghost<Set<(usize,usize)>>, Ghost(ranks):Ghost<Seq<Option<nat>>>,
    ) -> (witness:Vec<usize>)
        requires parent_tree(edges,parents@,ranks,anchor), first<parents@.len(),
            ranks[first as int].is_some(), edges.contains((anchor,first)),
            ids@.len()==parents@.len(), forall|i:int| 0<=i<ids@.len() ==> #[trigger] ids@[i]==i,
        ensures witness@.len()>=2, real_dependency_path(edges,witness@),
            witness@[0]==anchor, witness@[witness@.len()-1]==anchor,
            witness@.len() == ranks[first as int].unwrap()+2,
    {
        let mut witness=Vec::new();
        push_witness_node(&mut witness,ids,anchor);
        let mut current=first;
        dependency_witness_walk!(verus_exec_expr,witness,current,anchor,ids,parents,(),[
            invariant
                parent_tree(edges,parents@,ranks,anchor),
                current<parents@.len(), ranks[current as int].is_some(),
                first<parents@.len(), ranks[first as int].is_some(),
                ids@.len()==parents@.len(), forall|i:int| 0<=i<ids@.len() ==> #[trigger] ids@[i]==i,
                real_dependency_path(edges,witness@), witness@[0]==anchor,
                edges.contains((witness@[witness@.len()-1],current)),
                witness@.len()+ranks[current as int].unwrap()==ranks[first as int].unwrap()+1,
            decreases ranks[current as int].unwrap()
        ],[proof { append_edge(edges,witness@,current); }],
          [proof { append_edge(edges,witness@,anchor); }]);
        witness
    }


    #[cfg(cockpit_verus_negative_dependency_parent_missing_edge)]
    proof fn missing_actual_edge_cannot_be_assumed() {
        let edges = Set::<(usize,usize)>::empty();
        let parents = seq![None::<usize>,Some(0usize)];
        let ranks = seq![Some(0nat),Some(1nat)];
        assert(parent_tree(edges,parents,ranks,0usize));
    }

    #[cfg(cockpit_verus_negative_dependency_parent_cycle)]
    proof fn cycle_cannot_have_strictly_descending_ranks() {
        let edges = Set::<(usize,usize)>::empty().insert((1usize,2usize)).insert((2usize,1usize));
        let parents = seq![None::<usize>,Some(2usize),Some(1usize)];
        let ranks = seq![Some(0nat),Some(1nat),Some(2nat)];
        assert(parent_tree(edges,parents,ranks,0usize));
    }

}

fn main() {}
