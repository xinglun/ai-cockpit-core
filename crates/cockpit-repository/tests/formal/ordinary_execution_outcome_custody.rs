use vstd::prelude::*;
#[path="../../src/verification_use_case/ordinary_execution_outcome_rule.rs"]
mod rule;
use rule::ordinary_receipt_core_exact;

verus! {
    ghost struct NodeResult<A,S,U> {
        node_id:Seq<u8>, passed:bool, reused:bool, protected:bool,
        action:A,state:S,reason:Seq<u8>,receipt_id:Option<Seq<u8>>,
        output_digest:Option<Seq<u8>>,output_truncated:bool,timed_out:bool,satisfied_by:U,
    }
    ghost struct CoreReceipt<A,S,U,E,C> {
        results:Seq<NodeResult<A,S,U>>,
        execution_records:Seq<E>,
        receipt_candidates:Seq<C>,
        nodes_planned:usize,nodes_executed:usize,nodes_reused:usize,
        rerun_stale:usize,rerun_unknown:usize,protected_nodes_executed:usize,protected_nodes_skipped:usize,
        processes_spawned:usize,process_spawn_failures:usize,timeout_seconds:Option<u64>,passed:bool,
    }
    spec fn eq<T>(x:&T,y:&T)->bool {*x==*y}
    spec fn core<A,S,U,E,C>(r:&CoreReceipt<A,S,U,E,C>)->(
        Seq<NodeResult<A,S,U>>,Seq<E>,Seq<C>,
        (usize,usize,usize,usize,usize,usize,usize,usize,usize,Option<u64>,bool)
    ) {
        (r.results,r.execution_records,r.receipt_candidates,
            (r.nodes_planned,r.nodes_executed,r.nodes_reused,r.rerun_stale,r.rerun_unknown,
             r.protected_nodes_executed,r.protected_nodes_skipped,r.processes_spawned,r.process_spawn_failures,
             r.timeout_seconds,r.passed))
    }
    proof fn exact_ordinary_custody<A,S,U,E,C>(exact:&CoreReceipt<A,S,U,E,C>,received:&CoreReceipt<A,S,U,E,C>)->(same:bool)
        ensures same <==> core(exact)==core(received),
    {
        ordinary_receipt_core_exact!(exact, received, eq)
    }
    proof fn custody_preserves_exact_result_identity<A,S,U,E,C>(exact:&CoreReceipt<A,S,U,E,C>,received:&CoreReceipt<A,S,U,E,C>,index:int)
        requires 0<=index<exact.results.len(),
        ensures
            core(exact)==core(received) ==> received.results[index]==exact.results[index],
            core(exact)==core(received) ==> received.results[index].node_id==exact.results[index].node_id,
            ordinary_receipt_core_exact!(exact, received, eq) ==>
                received.results.len()==exact.results.len()
                && received.results[index].node_id==exact.results[index].node_id
                && received.results[index].passed==exact.results[index].passed
                && received.results[index].reused==exact.results[index].reused
                && received.results[index].output_digest==exact.results[index].output_digest,
    {
        exact_ordinary_custody(exact, received);
    }
    spec fn sample_result() -> NodeResult<nat,nat,nat> {
        NodeResult { node_id: seq![1u8], passed: true, reused: false, protected: false,
            action: 0nat, state: 0nat, reason: seq![2u8], receipt_id: None,
            output_digest: None, output_truncated: false, timed_out: false, satisfied_by: 0nat }
    }
    spec fn sample_receipt() -> CoreReceipt<nat,nat,nat,Seq<u8>,Seq<u8>> {
        CoreReceipt { results: seq![sample_result()], execution_records: seq![seq![3u8]],
            receipt_candidates: seq![seq![4u8]], nodes_planned: 1, nodes_executed: 1,
            nodes_reused: 0, rerun_stale: 0, rerun_unknown: 0, protected_nodes_executed: 0,
            protected_nodes_skipped: 0, processes_spawned: 1, process_spawn_failures: 0,
            timeout_seconds: Some(30u64), passed: true }
    }
    #[cfg(cockpit_verus_negative)]
    proof fn changed_result_cannot_consume() {
        let exact = sample_receipt();
        let changed = NodeResult { node_id: seq![99u8], ..sample_result() };
        let received = CoreReceipt { results: seq![changed], ..sample_receipt() };
        let same = exact_ordinary_custody(&exact,&received);
        assert(same);
    }
    #[cfg(cockpit_verus_negative_outcome_record)]
    proof fn changed_record_cannot_consume() {
        let exact = sample_receipt();
        let received = CoreReceipt { execution_records: seq![seq![99u8]], ..sample_receipt() };
        let same = exact_ordinary_custody(&exact,&received);
        assert(same);
    }
    #[cfg(cockpit_verus_negative_outcome_candidate)]
    proof fn changed_candidate_cannot_consume() {
        let exact = sample_receipt();
        let received = CoreReceipt { receipt_candidates: seq![seq![99u8]], ..sample_receipt() };
        let same = exact_ordinary_custody(&exact,&received);
        assert(same);
    }
    #[cfg(cockpit_verus_negative_outcome_count)]
    proof fn changed_count_cannot_consume() {
        let exact = sample_receipt();
        let received = CoreReceipt { nodes_reused: 1, ..sample_receipt() };
        let same = exact_ordinary_custody(&exact,&received);
        assert(same);
    }
}
