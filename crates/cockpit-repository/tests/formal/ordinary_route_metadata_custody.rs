use vstd::prelude::*;
#[path="../../src/verification_use_case/ordinary_route_metadata_rule.rs"]
mod rule;
use rule::{ordinary_base_context_exact,ordinary_local_route_context_exact,ordinary_receipt_route_metadata_exact};

verus! {
    ghost struct RequestContext {
        stage:Seq<u8>,
        runner:Seq<u8>,
        runtime_digest:Seq<u8>,
        base_commit:Option<Seq<u8>>,
    }
    ghost struct Plan<Stage,Tier,Assurance,Confidence,Coverage> {
        schema_version:u32,
        work_item_id:Option<Seq<u8>>,repository_id:Option<Seq<u8>>,
        repository_snapshot_digest:Option<Seq<u8>>,base_revision:Option<Seq<u8>>,
        timeout_seconds:Option<u64>,stage:Stage,initial_tier:Tier,final_tier:Tier,
        assurance:Assurance,required_tier:Option<Tier>,required_assurance:Option<Assurance>,
        policy_refs:Seq<Seq<u8>>,affected_paths:Seq<Seq<u8>>,dependency_confidence:Option<Confidence>,
        selection_reasons:Seq<Seq<u8>>,executed_nodes:Seq<Seq<u8>>,reused_nodes:Seq<Seq<u8>>,
        shared_nodes:Seq<Seq<u8>>,escalations:Seq<Seq<u8>>,
        planning_elapsed_ms:u128,execution_elapsed_ms:u128,saved_executions:usize,
        coverage_manifest:Option<Coverage>,
    }
    spec fn eq<T>(a:&T,b:&T)->bool {*a==*b}
    proof fn exact_local_context(request:&RequestContext,stage:Seq<u8>,local:Seq<u8>,digest:Seq<u8>,base:Option<Seq<u8>>)->(valid:bool)
        requires local == b"local"@,
        ensures valid <==> (request.stage,request.runner,request.runtime_digest)==(stage,b"local"@,digest)
            && (match base {None=>true,Some(x)=>request.base_commit==Some(x)}),
    {
        ordinary_local_route_context_exact!(request,&stage,&local,&digest,eq)
        && ordinary_base_context_exact!(request,&base,eq)
    }
    ghost struct Metadata<S,T,A,D,C> {
        plan_receipt:Option<Plan<S,T,A,D,C>>,
        repository_id:Option<Seq<u8>>,
        runtime_version:Option<Seq<u8>>,
        runtime_digest:Option<Seq<u8>>,
        work_item_id:Option<Seq<u8>>,
    }
    proof fn exact_metadata<S,T,A,D,C>(observed:&Metadata<S,T,A,D,C>,expected:Plan<S,T,A,D,C>,repo:Seq<u8>,version:Seq<u8>,digest:Seq<u8>,wi:Seq<u8>)->(valid:bool)
        ensures valid <==> (observed.plan_receipt,observed.repository_id,observed.runtime_version,observed.runtime_digest)
            == (Some(expected),Some(repo),Some(version),Some(digest))
            && (match observed.work_item_id {None=>true,Some(x)=>x==wi}),
    {
        ordinary_receipt_route_metadata_exact!(
            &observed.plan_receipt,&observed.repository_id,&observed.runtime_version,&observed.runtime_digest,&observed.work_item_id,
            expected,repo,version,digest,wi,eq)
    }
    spec fn example_request() -> RequestContext {
        RequestContext { stage: b"task"@, runner: b"local"@, runtime_digest: b"runtime"@, base_commit: Some(b"base"@) }
    }
    spec fn example_plan() -> Plan<nat,nat,nat,nat,nat> {
        Plan {schema_version:1, work_item_id:Some(b"wi"@), repository_id:Some(b"repo"@),
            repository_snapshot_digest:Some(b"snapshot"@),base_revision:Some(b"base"@),timeout_seconds:Some(30u64),
            stage:0nat,initial_tier:0nat,final_tier:0nat,assurance:0nat,required_tier:None,required_assurance:None,
            policy_refs:seq![],affected_paths:seq![b"README.md"@],dependency_confidence:None,
            selection_reasons:seq![],executed_nodes:seq![b"node"@],reused_nodes:seq![],shared_nodes:seq![],escalations:seq![],
            planning_elapsed_ms:0,execution_elapsed_ms:1,saved_executions:0,coverage_manifest:None }
    }
    spec fn example_metadata() -> Metadata<nat,nat,nat,nat,nat> {
        Metadata {plan_receipt:Some(example_plan()),repository_id:Some(b"repo"@),runtime_version:Some(b"version"@),
            runtime_digest:Some(b"runtime"@),work_item_id:Some(b"wi"@)}
    }
    #[cfg(cockpit_verus_negative)]
    proof fn foreign_runner_cannot_match() {
        let request=RequestContext{runner:b"hosted"@,..example_request()};
        let allowed=exact_local_context(&request,b"task"@,b"local"@,b"runtime"@,Some(b"base"@));
        assert(allowed);
    }
    #[cfg(cockpit_verus_negative_ordinary_route_base)]
    proof fn changed_present_base_cannot_match() {
        let request=RequestContext{base_commit:Some(b"different"@),..example_request()};
        let allowed=exact_local_context(&request,b"task"@,b"local"@,b"runtime"@,Some(b"base"@));
        assert(allowed);
    }
    #[cfg(cockpit_verus_negative_ordinary_route_plan)]
    proof fn changed_plan_cannot_match() {
        let plan=Plan {affected_paths:seq![b"fabricated"@],..example_plan()};
        let observed=Metadata {plan_receipt:Some(plan),..example_metadata()};
        let allowed=exact_metadata(&observed,example_plan(),b"repo"@,b"version"@,b"runtime"@,b"wi"@);
        assert(allowed);
    }
    #[cfg(cockpit_verus_negative_ordinary_route_runtime)]
    proof fn changed_runtime_cannot_match() {
        let observed=Metadata {runtime_digest:Some(b"different"@),..example_metadata()};
        let allowed=exact_metadata(&observed,example_plan(),b"repo"@,b"version"@,b"runtime"@,b"wi"@);
        assert(allowed);
    }
}
