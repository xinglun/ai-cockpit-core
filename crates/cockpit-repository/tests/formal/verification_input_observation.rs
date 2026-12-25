#[path = "../../src/verification_input_observation_rule.rs"]
mod observation_rule;
use observation_rule::*;
use vstd::prelude::*;
verus! {
enum ObservationComparison { Changed, SameObservedBytes, Unknown }
enum FileObservation<'a> {
    Observed { content_digest: &'a [u8], byte_count: usize },
    Unavailable, OutsideObservationScope, ObservationBudgetExhausted,
}
enum ReferenceOrigin { DeclaredInput, DirectScriptArgument, ExplicitPathArgument }
spec fn origin_member(xs:Seq<ReferenceOrigin>,o:ReferenceOrigin)->bool {
    exists|i:int| 0<=i<xs.len() && #[trigger] xs[i]==o
}
proof fn member_push(xs:Seq<ReferenceOrigin>,o:ReferenceOrigin,target:ReferenceOrigin)
    ensures origin_member(xs.push(o),target) <==> origin_member(xs,target) || o==target
{
    if origin_member(xs.push(o),target) {
        let i=choose|i:int| 0<=i<xs.push(o).len() && #[trigger] xs.push(o)[i]==target;
        if i==xs.len() { assert(xs.push(o)[i]==o); } else {
            assert(0<=i<xs.len());
            assert(xs.push(o)[i]==xs[i]);
            assert(origin_member(xs,target));
        }
    }
    if origin_member(xs,target) {
        let i=choose|i:int| 0<=i<xs.len() && #[trigger] xs[i]==target;
        assert(xs.push(o)[i]==xs[i]);
        assert(origin_member(xs.push(o),target));
    }
    if o==target {
        assert(xs.push(o)[xs.len() as int]==target);
        assert(origin_member(xs.push(o),target));
    }
}
spec fn mask_rep(xs:Seq<ReferenceOrigin>,m:u8)->bool {
    m < 8 && ((m&1u8)!=0 <==> origin_member(xs,ReferenceOrigin::DeclaredInput))
    && ((m&2u8)!=0 <==> origin_member(xs,ReferenceOrigin::DirectScriptArgument))
    && ((m&4u8)!=0 <==> origin_member(xs,ReferenceOrigin::ExplicitPathArgument))
}
spec fn origin_set_equal(a:Seq<ReferenceOrigin>,b:Seq<ReferenceOrigin>)->bool {
    forall|o:ReferenceOrigin| #[trigger] origin_member(a,o) <==> #[trigger] origin_member(b,o)
}
fn origin_bit(o:&ReferenceOrigin)->(v:u8)
ensures v == match *o {
    ReferenceOrigin::DeclaredInput => 1u8,
    ReferenceOrigin::DirectScriptArgument => 2u8,
    ReferenceOrigin::ExplicitPathArgument => 4u8,
}
{ observation_origin_bit!(o) }
proof fn extend_mask(xs:Seq<ReferenceOrigin>,m:u8,o:ReferenceOrigin,v:u8)
    requires mask_rep(xs,m), v == match o {
        ReferenceOrigin::DeclaredInput => 1u8,
        ReferenceOrigin::DirectScriptArgument => 2u8,
        ReferenceOrigin::ExplicitPathArgument => 4u8,
    },
    ensures mask_rep(xs.push(o),m|v)
{
    assert((m|v)<8) by(bit_vector) requires m<8,v==1 || v==2 || v==4;
    assert(((m|v)&1u8)!=0 == (((m&1u8)!=0)|| v==1)) by(bit_vector) requires v==1 || v==2 || v==4;
    assert(((m|v)&2u8)!=0 == (((m&2u8)!=0)|| v==2)) by(bit_vector) requires v==1 || v==2 || v==4;
    assert(((m|v)&4u8)!=0 == (((m&4u8)!=0)|| v==4)) by(bit_vector) requires v==1 || v==2 || v==4;
    member_push(xs,o,ReferenceOrigin::DeclaredInput);
    assert(origin_member(xs.push(o),ReferenceOrigin::DeclaredInput) <==> origin_member(xs,ReferenceOrigin::DeclaredInput) || o==ReferenceOrigin::DeclaredInput);
    member_push(xs,o,ReferenceOrigin::DirectScriptArgument);
    assert(origin_member(xs.push(o),ReferenceOrigin::DirectScriptArgument) <==> origin_member(xs,ReferenceOrigin::DirectScriptArgument) || o==ReferenceOrigin::DirectScriptArgument);
    member_push(xs,o,ReferenceOrigin::ExplicitPathArgument);
    assert(origin_member(xs.push(o),ReferenceOrigin::ExplicitPathArgument) <==> origin_member(xs,ReferenceOrigin::ExplicitPathArgument) || o==ReferenceOrigin::ExplicitPathArgument);
}
fn origin_mask(xs:&[ReferenceOrigin])->(m:u8)
    ensures mask_rep(xs@,m)
{
    let mut i=0usize;
    let mut mask=0u8;
    proof {
        assert(xs@.subrange(0,0) =~= Seq::<ReferenceOrigin>::empty());
        assert(!origin_member(Seq::<ReferenceOrigin>::empty(),ReferenceOrigin::DeclaredInput));
        assert(!origin_member(Seq::<ReferenceOrigin>::empty(),ReferenceOrigin::DirectScriptArgument));
        assert(!origin_member(Seq::<ReferenceOrigin>::empty(),ReferenceOrigin::ExplicitPathArgument));
    }
    proof {
        assert((0u8&1u8)==0) by(bit_vector);
        assert((0u8&2u8)==0) by(bit_vector);
        assert((0u8&4u8)==0) by(bit_vector);
        assert(mask_rep(xs@.subrange(0,0),mask));
    }
    while i<xs.len()
        invariant i<=xs@.len(), mask_rep(xs@.subrange(0,i as int),mask)
        decreases xs.len()-i
    {
        let o=&xs[i];
        let v=origin_bit(o);
        proof {
            extend_mask(xs@.subrange(0,i as int),mask,*o,v);
            assert(xs@.subrange(0,i as int).push(*o) =~= xs@.subrange(0,i as int+1));
        }
        mask = observation_origin_union!(mask,v);
        i+=1;
    }
    proof { assert(xs@.subrange(0,i as int) =~= xs@); }
    mask
}
proof fn mask_eq_iff_origins(a:Seq<ReferenceOrigin>,b:Seq<ReferenceOrigin>,m:u8,n:u8)
    requires mask_rep(a,m),mask_rep(b,n)
    ensures (m==n) <==> origin_set_equal(a,b)
{
    if m==n {
        assert forall|o:ReferenceOrigin| #[trigger] origin_member(a,o) <==> #[trigger] origin_member(b,o) by {
            match o { ReferenceOrigin::DeclaredInput => {}, ReferenceOrigin::DirectScriptArgument => {}, ReferenceOrigin::ExplicitPathArgument => {} }
        };
    }
    if origin_set_equal(a,b) {
        assert(origin_member(a,ReferenceOrigin::DeclaredInput)==origin_member(b,ReferenceOrigin::DeclaredInput));
        assert(origin_member(a,ReferenceOrigin::DirectScriptArgument)==origin_member(b,ReferenceOrigin::DirectScriptArgument));
        assert(origin_member(a,ReferenceOrigin::ExplicitPathArgument)==origin_member(b,ReferenceOrigin::ExplicitPathArgument));
        assert(m==n) by(bit_vector) requires m<8,n<8,((m&1u8)!=0)==((n&1u8)!=0),((m&2u8)!=0)==((n&2u8)!=0),((m&4u8)!=0)==((n&4u8)!=0);
    }
}
fn compare_origins(a:&[ReferenceOrigin],b:&[ReferenceOrigin])->(equal:bool)
    ensures equal <==> origin_set_equal(a@,b@)
{
    let m=origin_mask(a);
    let n=origin_mask(b);
    proof { mask_eq_iff_origins(a@,b@,m,n); }
    m==n
}
struct ObservedReference<'a> {
    reference: &'a [u8],
    origins:&'a [ReferenceOrigin],
    observation:FileObservation<'a>,
}
struct InputObservations<'a> {
    schema_version:u32, unsupported_cwd:bool, invalid_declared_reference:bool, truncated:bool,
    references:&'a [ObservedReference<'a>],
}
spec fn payload_change(a:FileObservation,b:FileObservation)->bool {
    match(a,b) {
        (FileObservation::Observed{content_digest:x,byte_count:xl},
         FileObservation::Observed{content_digest:y,byte_count:yl})=>x@!=y@ || xl!=yl,
        _=>false,
    }
}
spec fn first_match(r:Seq<ObservedReference>, k:Seq<u8>, j:int)->bool {
    0<=j<r.len() && r[j].reference@==k &&
    forall|p:int| 0<=p<j ==> #[trigger] r[p].reference@ != k
}
spec fn changed_pair(left:Seq<ObservedReference>,right:Seq<ObservedReference>,i:int,j:int)->bool {
    0<=i<left.len() && first_match(right,left[i].reference@,j) &&
    payload_change(left[i].observation,right[j].observation)
}
spec fn any_change(left:Seq<ObservedReference>,right:Seq<ObservedReference>)->bool {
    exists|i:int,j:int| #[trigger] changed_pair(left,right,i,j)
}
spec fn same_entry(a:ObservedReference,b:ObservedReference)->bool {
    a.reference@==b.reference@ && origin_set_equal(a.origins@,b.origins@) &&
    match(a.observation,b.observation) {
        (FileObservation::Observed{content_digest:x,byte_count:xl},
         FileObservation::Observed{content_digest:y,byte_count:yl})=>x@==y@ && xl==yl,
        _=>false,
    }
}
spec fn same_sequence(a:Seq<ObservedReference>,b:Seq<ObservedReference>)->bool {
    a.len()==b.len() && forall|i:int| 0<=i<a.len() ==> #[trigger] same_entry(a[i],b[i])
}
spec fn flags_ok(a:&InputObservations,b:&InputObservations)->bool {
    !a.unsupported_cwd && !b.unsupported_cwd && !a.invalid_declared_reference &&
    !b.invalid_declared_reference && !a.truncated && !b.truncated
}
fn reference_bytes<'a>(r:&ObservedReference<'a>)->(v:&'a [u8])
    ensures v@==r.reference@
{ r.reference }
fn digest_bytes<'a>(d:&&'a [u8])->(v:&'a [u8])
    ensures v@==(*d)@
{ *d }
fn origin_equal(a:&ObservedReference,b:&ObservedReference)->(ok:bool) ensures ok<==>origin_set_equal(a.origins@,b.origins@) {compare_origins(a.origins,b.origins)}
fn references<'a>(r:&InputObservations<'a>)->(v:&'a [ObservedReference<'a>])
    ensures v@==r.references@
{ r.references }
fn observation_bytes_equal_fn(a:&[u8],b:&[u8])->(ok:bool)
    ensures ok==(a@==b@)
{
    observation_bytes_equal!(verus_exec_expr,a,b,i,[
        invariant a@.len()==b@.len(), i<=a@.len(),
        forall|j:int| 0<=j<i ==> #[trigger] a@[j]==b@[j]
        decreases a.len()-i
    ],[proof { assert(a@ =~= b@); }])
}
fn observation_first_match_fn(r:&[ObservedReference],k:&[u8])->(res:Option<usize>)
    ensures match res {
        Some(j)=>first_match(r@,k@,j as int),
        None=>forall|j:int| 0<=j<r@.len() ==> #[trigger] r@[j].reference@ != k@,
    }
{
    observation_first_match!(verus_exec_expr,r,k,i,[
        invariant i<=r@.len(), forall|j:int| 0<=j<i ==> #[trigger] r@[j].reference@ != k@
        decreases r.len()-i
    ])
}
fn observation_payload_changed(left:&FileObservation,right:&FileObservation)->(changed:bool)
    ensures changed==payload_change(*left,*right)
{ observation_payload_change!(left,right) }
fn observation_known_reference_change_fn(left:&[ObservedReference],right:&[ObservedReference])->(changed:bool)
    ensures changed==any_change(left@,right@)
{
    observation_known_reference_change!(verus_exec_expr,left,right,i,j,[
        invariant i<=left@.len(),
            forall|p:int,j:int| 0<=p<i ==> !#[trigger] changed_pair(left@,right@,p,j)
        decreases left.len()-i
    ],[proof { assert(changed_pair(left@,right@,i as int,j as int)); }])
}
fn observation_same_entry_fn(left:&ObservedReference,right:&ObservedReference)->(ok:bool)
    ensures ok==same_entry(*left,*right)
{ observation_same_entry!(left,right) }
fn observation_same_sequence_fn(left:&[ObservedReference],right:&[ObservedReference])->(ok:bool)
    ensures ok==same_sequence(left@,right@)
{
    observation_same_sequence!(verus_exec_expr,left,right,i,[
        invariant left@.len()==right@.len(), i<=left@.len(),
            forall|j:int| 0<=j<i ==> #[trigger] same_entry(left@[j],right@[j])
        decreases left.len()-i
    ])
}
fn compare_observations(recorded:&InputObservations,current:&InputObservations)->(res:ObservationComparison)
    ensures (res is Changed)<==>(recorded.schema_version==1 && current.schema_version==1 &&
        any_change(recorded.references@,current.references@)),
        (res is SameObservedBytes)<==>(recorded.schema_version==1 && current.schema_version==1 &&
        !any_change(recorded.references@,current.references@) && flags_ok(recorded,current) &&
        recorded.references@.len()>0 && same_sequence(recorded.references@,current.references@))
{ observation_compare!(recorded,current) }
fn has_explicit_input_obligation(candidate:&InputObservations)->(obligation:bool)
    ensures obligation<==>(candidate.references@.len()>0 || candidate.truncated ||
        candidate.invalid_declared_reference || candidate.unsupported_cwd)
{ observation_explicit_obligation!(candidate) }

enum EvidenceState { Complete, Missing, Stale, Contradictory, Unknown }
struct Effect<'a> { reference:&'a [u8], after:FileObservation<'a>, current_required:bool }
struct CurrentEffect<'a> { reference:&'a [u8], observation:FileObservation<'a> }
struct PartialExecutionObservation<'a> {
    schema_version:u32, inputs_before:&'a InputObservations<'a>, inputs_after:&'a InputObservations<'a>,
    executable_digest_before:Option<&'a [u8]>, executable_digest_after:Option<&'a [u8]>,
    effects:&'a [Effect<'a>],
}
spec fn option_byte_change(a:Option<&[u8]>,b:Option<&[u8]>)->bool {
    match(a,b) { (Some(x),Some(y))=>x@!=y@, _=>false }
}
spec fn compare_changed(a:&InputObservations,b:&InputObservations)->bool {
    a.schema_version==1 && b.schema_version==1 && any_change(a.references@,b.references@)
}
spec fn first_effect_match(e:Seq<CurrentEffect>,k:Seq<u8>,j:int)->bool {
    0<=j<e.len() && e[j].reference@==k &&
    forall|p:int| 0<=p<j ==> #[trigger] e[p].reference@ != k
}
spec fn effect_changed_at(e:Seq<Effect>,c:Seq<CurrentEffect>,i:int,j:int)->bool {
    0<=i<e.len() && e[i].current_required && first_effect_match(c,e[i].reference@,j) &&
    payload_change(e[i].after,c[j].observation)
}
spec fn partial_base_change(o:&PartialExecutionObservation,c:&InputObservations,exec:Option<&[u8]>)->bool {
    compare_changed(o.inputs_before,o.inputs_after) || compare_changed(o.inputs_after,c) ||
    option_byte_change(o.executable_digest_before,o.executable_digest_after) ||
    option_byte_change(o.executable_digest_after,exec) ||
    option_byte_change(o.executable_digest_before,exec)
}
spec fn partial_change(o:Option<&PartialExecutionObservation>,c:&InputObservations,exec:Option<&[u8]>,effects:Seq<CurrentEffect>)->bool {
    match o {
        Some(v)=>v.schema_version==1 && (partial_base_change(v,c,exec) ||
            exists|i:int,j:int| #[trigger] effect_changed_at(v.effects@,effects,i,j)),
        None=>false,
    }
}
fn known_string_change(left:Option<&[u8]>,right:Option<&[u8]>)->(changed:bool)
    ensures changed==option_byte_change(left,right)
{ observation_known_string_change!(left,right) }
fn partial_before<'a>(o:&PartialExecutionObservation<'a>)->(v:&'a InputObservations<'a>) ensures v==o.inputs_before {o.inputs_before}
fn partial_after<'a>(o:&PartialExecutionObservation<'a>)->(v:&'a InputObservations<'a>) ensures v==o.inputs_after {o.inputs_after}
fn executable_before<'a>(o:&PartialExecutionObservation<'a>)->(v:Option<&'a [u8]>) ensures v==o.executable_digest_before {o.executable_digest_before}
fn executable_after<'a>(o:&PartialExecutionObservation<'a>)->(v:Option<&'a [u8]>) ensures v==o.executable_digest_after {o.executable_digest_after}
fn effect_entries<'a>(o:&PartialExecutionObservation<'a>)->(v:&'a [Effect<'a>]) ensures v@==o.effects@ {o.effects}
fn effect_reference<'a>(e:&Effect<'a>)->(v:&'a [u8]) ensures v@==e.reference@ {e.reference}
fn lookup_current_effect<'a,'b>(e:&'b [CurrentEffect<'a>],key:&[u8])->(v:Option<&'b FileObservation<'a>>)
    ensures match v {
        Some(x)=>exists|j:int| #[trigger] first_effect_match(e@,key@,j) && *x==e@[j].observation,
        None=>forall|j:int| 0<=j<e@.len() ==> #[trigger] e@[j].reference@!=key@,
    }
{
    let mut i=0;
    while i<e.len()
        invariant i<=e@.len(), forall|j:int| 0<=j<i ==> #[trigger] e@[j].reference@!=key@
        decreases e.len()-i
    {
        if observation_bytes_equal_fn(e[i].reference,key) {
            proof { assert(first_effect_match(e@,key@,i as int)); }
            return Some(&e[i].observation);
        }
        i+=1;
    }
    None
}
fn classify_partial_observation(observed:Option<&PartialExecutionObservation>,inputs:&InputObservations,
    executable:Option<&[u8]>,effects:&[CurrentEffect])->(res:EvidenceState)
    ensures (res is Stale)<==>partial_change(observed,inputs,executable,effects@),
        (res is Unknown)<==>!partial_change(observed,inputs,executable,effects@)
{
    observation_partial_classify!(verus_exec_expr,observed,inputs,executable,effects,i,o,effect,current,[
        invariant observed.is_some(), o==observed.unwrap(), o.schema_version==1,
            !partial_base_change(o,inputs,executable),
            i<=o.effects@.len(),
            forall|p:int,j:int| 0<=p<i ==> !#[trigger] effect_changed_at(o.effects@,effects@,p,j)
        decreases o.effects@.len()-i
    ],[proof {
        let j = choose|j:int| #[trigger] first_effect_match(effects@,effect.reference@,j) && *current==effects@[j].observation;
        assert(effect_changed_at(o.effects@,effects@,i as int,j));
    }])
}

fn a_b_restore_receipts(reference:&[u8],digest_a:&[u8],digest_b:&[u8],marker:&[u8],marker_a:&[u8],marker_b:&[u8],node:&[u8])
    requires digest_a@!=digest_b@, marker_a@!=marker_b@
{
    let refs_a=[ObservedReference{reference, origins:&[ReferenceOrigin::DeclaredInput,ReferenceOrigin::DirectScriptArgument],
        observation:FileObservation::Observed{content_digest:digest_a,byte_count:7}}];
    let refs_b=[ObservedReference{reference, origins:&[ReferenceOrigin::DeclaredInput,ReferenceOrigin::DirectScriptArgument],
        observation:FileObservation::Observed{content_digest:digest_b,byte_count:7}}];
    let refs_missing=[ObservedReference{reference, origins:&[ReferenceOrigin::DeclaredInput,ReferenceOrigin::DirectScriptArgument],
        observation:FileObservation::Unavailable}];
    let a=InputObservations{schema_version:1,unsupported_cwd:false,invalid_declared_reference:false,truncated:false,references:&refs_a};
    let b=InputObservations{schema_version:1,unsupported_cwd:false,invalid_declared_reference:false,truncated:false,references:&refs_b};
    let missing=InputObservations{schema_version:1,unsupported_cwd:false,invalid_declared_reference:false,truncated:false,references:&refs_missing};
    proof { assert(changed_pair(a.references@,b.references@,0,0)); }
    let p=compare_observations(&a,&b);
    proof { assert(p is Changed); }
    proof { assert(changed_pair(b.references@,a.references@,0,0)); }
    let p=compare_observations(&b,&a);
    proof { assert(p is Changed); }
    let p=compare_observations(&a,&a);
    proof { assert(p is SameObservedBytes); }
    proof {
        assert forall|i:int,j:int| !#[trigger] changed_pair(a.references@,missing.references@,i,j) by { if 0<=i<a.references@.len() && 0<=j<missing.references@.len() { assert(j==0); } }
        assert(!same_entry(a.references@[0],missing.references@[0]));
        assert(!same_sequence(a.references@,missing.references@));
    }
    let p=compare_observations(&a,&missing);
    proof { assert(p is Unknown); }
    let obligation=has_explicit_input_obligation(&missing);
    assert(obligation);
    let effect=[Effect{reference:marker,after:FileObservation::Observed{content_digest:marker_b,byte_count:8},current_required:true}];
    let current_effect=[CurrentEffect{reference:marker,observation:FileObservation::Observed{content_digest:marker_b,byte_count:8}}];
    let rec=PartialExecutionObservation{schema_version:1,inputs_before:&b,inputs_after:&b,
        executable_digest_before:Some(node),executable_digest_after:Some(node),effects:&effect};
    let v=classify_partial_observation(Some(&rec),&a,Some(node),&current_effect);
    proof { assert(v is Stale); }
    let v=classify_partial_observation(Some(&rec),&b,Some(node),&current_effect);
    proof { assert(v is Unknown); }
    let changed_effect=[CurrentEffect{reference:marker,observation:FileObservation::Observed{content_digest:marker_a,byte_count:8}}];
    proof { assert(effect_changed_at(rec.effects@,changed_effect@,0,0)); }
    let v=classify_partial_observation(Some(&rec),&b,Some(node),&changed_effect);
    proof { assert(v is Stale); }
    let v=classify_partial_observation(None,&b,Some(node),&current_effect);
    proof { assert(v is Unknown); }
    let missing_after=PartialExecutionObservation{schema_version:1,inputs_before:&b,inputs_after:&b,
        executable_digest_before:Some(digest_a),executable_digest_after:None,effects:&[]};
    let actual_change=classify_partial_observation(Some(&missing_after),&b,Some(digest_b),&[]);
    proof { assert(actual_change is Stale); }
    let same_observed=classify_partial_observation(Some(&missing_after),&b,Some(digest_a),&[]);
    proof { assert(same_observed is Unknown); }
}
#[cfg(cockpit_verus_negative)]
fn false_same_bytes() {
    let a_bytes=[b'A'];
    let b_bytes=[b'B'];
    proof {
        assert(a_bytes@[0]==b'A' && b_bytes@[0]==b'B');
        assert(a_bytes@ != b_bytes@);
    }
    let a=FileObservation::Observed{content_digest:&a_bytes,byte_count:1};
    let b=FileObservation::Observed{content_digest:&b_bytes,byte_count:1};
    let changed=observation_payload_changed(&a,&b);
    assert(!changed);
}
#[cfg(cockpit_verus_negative_observation_missing_obligation)]
fn false_missing_has_no_obligation() {
    let refs=[ObservedReference{reference:b"file",origins:&[ReferenceOrigin::DeclaredInput],observation:FileObservation::Unavailable}];
    let obs=InputObservations{schema_version:1,unsupported_cwd:false,invalid_declared_reference:false,truncated:false,references:&refs};
    let obligation=has_explicit_input_obligation(&obs);
    assert(!obligation);
}
#[cfg(cockpit_verus_negative_observation_partial_complete)]
fn false_partial_accept() {
    let refs=[ObservedReference{reference:b"file",origins:&[ReferenceOrigin::DeclaredInput],observation:FileObservation::Observed{content_digest:b"same",byte_count:4}}];
    let obs=InputObservations{schema_version:1,unsupported_cwd:false,invalid_declared_reference:false,truncated:false,references:&refs};
    let rec=PartialExecutionObservation{schema_version:1,inputs_before:&obs,inputs_after:&obs,
        executable_digest_before:None,executable_digest_after:None,effects:&[]};
    let result=classify_partial_observation(Some(&rec),&obs,None,&[]);
    proof { assert(result is Complete); }
}
fn same_origin_set_despite_order_and_duplicates() {
    let a = [ReferenceOrigin::DeclaredInput, ReferenceOrigin::ExplicitPathArgument];
    let b = [ReferenceOrigin::ExplicitPathArgument, ReferenceOrigin::DeclaredInput, ReferenceOrigin::ExplicitPathArgument];
    proof {
        assert forall|o:ReferenceOrigin| #[trigger] origin_member(a@,o) <==> #[trigger] origin_member(b@,o) by {
            match o {
                ReferenceOrigin::DeclaredInput => {
                    assert(a@[0]==o);
                    assert(b@[1]==o);
                },
                ReferenceOrigin::ExplicitPathArgument => {
                    assert(a@[1]==o);
                    assert(b@[0]==o);
                },
                ReferenceOrigin::DirectScriptArgument => {
                    assert forall|i:int| 0<=i<a@.len() implies #[trigger] a@[i]!=o by { assert(i==0 || i==1); }
                    assert forall|i:int| 0<=i<b@.len() implies #[trigger] b@[i]!=o by { assert(i==0 || i==1 || i==2); }
                },
            }
        };
        assert(origin_set_equal(a@,b@));
    }
    let same = compare_origins(&a,&b);
    assert(same);
}
#[cfg(cockpit_verus_negative_origin_singletons)]
fn different_origin_singletons_cannot_equal() {
    let a=[ReferenceOrigin::DeclaredInput];
    let b=[ReferenceOrigin::DirectScriptArgument];
    proof {
        assert(origin_member(a@,ReferenceOrigin::DeclaredInput));
        assert(!origin_member(b@,ReferenceOrigin::DeclaredInput));
    }
    let same=compare_origins(&a,&b);
    assert(same);
}
#[cfg(cockpit_verus_negative_origin_subset)]
fn missing_origin_member_cannot_equal() {
    let a=[ReferenceOrigin::DeclaredInput];
    let b=[ReferenceOrigin::DeclaredInput, ReferenceOrigin::ExplicitPathArgument];
    proof {
        assert(!origin_member(a@,ReferenceOrigin::ExplicitPathArgument));
        assert(origin_member(b@,ReferenceOrigin::ExplicitPathArgument));
    }
    let same=compare_origins(&a,&b);
    assert(same);
}
#[cfg(cockpit_verus_negative_origin_empty)]
fn empty_origin_set_cannot_equal_nonempty() {
    let a:[ReferenceOrigin;0]=[];
    let b=[ReferenceOrigin::ExplicitPathArgument];
    proof {
        assert(!origin_member(a@,ReferenceOrigin::ExplicitPathArgument));
        assert(origin_member(b@,ReferenceOrigin::ExplicitPathArgument));
    }
    let same=compare_origins(&a,&b);
    assert(same);
}
#[cfg(cockpit_verus_negative_origin_same_observed)]
fn different_origins_cannot_be_same_observed_bytes() {
    let a=[ObservedReference{reference:b"file",origins:&[ReferenceOrigin::DeclaredInput],observation:FileObservation::Observed{content_digest:b"digest",byte_count:4}}];
    let b=[ObservedReference{reference:b"file",origins:&[ReferenceOrigin::DirectScriptArgument],observation:FileObservation::Observed{content_digest:b"digest",byte_count:4}}];
    let recorded=InputObservations{schema_version:1,unsupported_cwd:false,invalid_declared_reference:false,truncated:false,references:&a};
    let current=InputObservations{schema_version:1,unsupported_cwd:false,invalid_declared_reference:false,truncated:false,references:&b};
    proof {
        assert(origin_member(a@[0].origins@,ReferenceOrigin::DeclaredInput));
        assert(!origin_member(b@[0].origins@,ReferenceOrigin::DeclaredInput));
        assert(!origin_set_equal(a@[0].origins@,b@[0].origins@));
        assert(!same_entry(a@[0],b@[0]));
        assert(!same_sequence(a@,b@));
    }
    let result=compare_observations(&recorded,&current);
    proof { assert(result is SameObservedBytes); }
}


    fn first_argument_bytes<'a,'b>(args:&'a [&'b [u8]]) -> (first:Option<&'a &'b [u8]>)
        ensures match first {
            Some(value) => args@.len()>0 && (*value)@==args@[0]@,
            None => args@.len()==0,
        }
    {
        observation_first_argument!(args)
    }

    fn first_argument_is_independent_of_trailing_bytes(left:&[&[u8]],right:&[&[u8]])
        requires left@.len()>0, right@.len()>0, left@[0]@==right@[0]@,
    {
        let a=first_argument_bytes(left);
        let b=first_argument_bytes(right);
        proof {
            assert(a.is_some() && b.is_some());
            assert((*a.unwrap())@==(*b.unwrap())@);
        }
    }

    fn empty_argument_list_has_no_script() {
        let args:[&[u8];0]=[];
        let first=first_argument_bytes(&args);
        assert(first.is_none());
    }

    #[cfg(cockpit_verus_negative_observation_first_script_with_trailing)]
    fn direct_script_with_trailing_arguments_cannot_be_missing() {
        let script=[b'h',b'e',b'l',b'p',b'e',b'r',b'.',b'j',b's'];
        let trailing=[b'a',b'r',b'g'];
        let args:[&[u8];2]=[&script,&trailing];
        let first=first_argument_bytes(&args);
        proof {
            assert(args@.len()==2);
            assert(first.is_some());
            assert(first.is_none());
        }
    }
}
