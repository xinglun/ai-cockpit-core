#[path = "../../src/verification_input_reference_lexical_rule.rs"]
mod observation_rule;
use observation_rule::{observation_relative_reference_bad_at, observation_relative_reference_lexical};
use vstd::prelude::*;
verus! {
spec fn forbidden_reference_byte(b:u8) -> bool { b == b'\\' || b == b':' || b == 0 }
spec fn empty_component_at(s:Seq<u8>,i:int) -> bool {
    s[i]==b'/' && (i==0 || i+1==s.len() || s[i-1]==b'/')
}
spec fn dot_component_at(s:Seq<u8>,i:int) -> bool {
    s[i]==b'.' && (i==0 || s[i-1]==b'/')
        && (i+1==s.len() || s[i+1]==b'/'
            || (s[i+1]==b'.' && (i+2==s.len() || s[i+2]==b'/')))
}
spec fn bad_reference_at(s:Seq<u8>,i:int) -> bool {
    forbidden_reference_byte(s[i]) || empty_component_at(s,i) || dot_component_at(s,i)
}
spec fn reference_lexical_patterns(s:Seq<u8>) -> bool {
    s.len()>0 && s[0]!=b'-'
        && forall|i:int| 0<=i<s.len() ==> !#[trigger] bad_reference_at(s,i)
}
fn observation_relative_reference_bad_at_fn(bytes:&[u8],i:usize) -> (bad:bool)
    requires i<bytes.len(),
    ensures bad==bad_reference_at(bytes@,i as int),
{
    observation_relative_reference_bad_at!(bytes,i)
}

spec fn reference_component_bounds(s:Seq<u8>,start:int,end:int) -> bool {
    0<=start<=end<=s.len()
        && (start==0 || s[start-1]==b'/')
        && (end==s.len() || s[end]==b'/')
        && forall|j:int| start<=j<end ==> #[trigger] s[j]!=b'/'
}
spec fn bad_reference_component(s:Seq<u8>,start:int,end:int) -> bool {
    start==end
        || (end==start+1 && s[start]==b'.')
        || (end==start+2 && s[start]==b'.' && s[start+1]==b'.')
}
spec fn reference_exact_lexical_components(s:Seq<u8>) -> bool {
    s.len()>0 && s[0]!=b'-'
        && (forall|i:int| 0<=i<s.len() ==> !#[trigger] forbidden_reference_byte(s[i]))
        && (forall|start:int,end:int| #[trigger] reference_component_bounds(s,start,end)
            ==> !bad_reference_component(s,start,end))
}
proof fn bad_component_has_local_witness(s:Seq<u8>,start:int,end:int)
    requires s.len()>0, reference_component_bounds(s,start,end), bad_reference_component(s,start,end),
    ensures exists|i:int| 0<=i<s.len() && #[trigger] bad_reference_at(s,i),
{
    if start==end {
        if start==0 {
            assert(s[0]==b'/');
            assert(empty_component_at(s,0));
            assert(bad_reference_at(s,0));
        } else if start==s.len() {
            assert(s[start-1]==b'/');
            assert(empty_component_at(s,start-1));
            assert(bad_reference_at(s,start-1));
        } else {
            assert(s[start-1]==b'/' && s[start]==b'/');
            assert(empty_component_at(s,start));
            assert(bad_reference_at(s,start));
        }
    } else {
        if end==start+1 {
            assert(s[start]==b'.');
            assert(dot_component_at(s,start));
        } else {
            assert(end==start+2 && s[start]==b'.' && s[start+1]==b'.');
            assert(dot_component_at(s,start));
        }
        assert(bad_reference_at(s,start));
    }
}
proof fn local_component_has_bad_bounds(s:Seq<u8>,i:int)
    requires 0<=i<s.len(), empty_component_at(s,i) || dot_component_at(s,i),
    ensures exists|start:int,end:int| #[trigger] reference_component_bounds(s,start,end)
        && bad_reference_component(s,start,end),
{
    if empty_component_at(s,i) {
        if i==0 {
            assert(reference_component_bounds(s,0,0));
            assert(bad_reference_component(s,0,0));
        } else if i+1==s.len() {
            assert(reference_component_bounds(s,i+1,i+1));
            assert(bad_reference_component(s,i+1,i+1));
        } else {
            assert(s[i-1]==b'/' && s[i]==b'/');
            assert(reference_component_bounds(s,i,i));
            assert(bad_reference_component(s,i,i));
        }
    } else {
        assert(s[i]==b'.');
        if i+1==s.len() || s[i+1]==b'/' {
            assert forall|j:int| i<=j<i+1 implies #[trigger] s[j]!=b'/' by { assert(j==i); }
            assert(reference_component_bounds(s,i,i+1));
            assert(bad_reference_component(s,i,i+1));
        } else {
            assert(s[i+1]==b'.' && i+2<=s.len());
            assert forall|j:int| i<=j<i+2 implies #[trigger] s[j]!=b'/' by { assert(j==i || j==i+1); }
            assert(reference_component_bounds(s,i,i+2));
            assert(bad_reference_component(s,i,i+2));
        }
    }
}
proof fn lexical_patterns_match_exact_slash_components(s:Seq<u8>)
    ensures reference_lexical_patterns(s) <==> reference_exact_lexical_components(s),
{
    if reference_lexical_patterns(s) {
        assert forall|i:int| 0<=i<s.len() implies !#[trigger] forbidden_reference_byte(s[i]) by {
            assert(!bad_reference_at(s,i));
        }
        assert forall|start:int,end:int| #[trigger] reference_component_bounds(s,start,end)
            implies !bad_reference_component(s,start,end) by {
            if bad_reference_component(s,start,end) {
                bad_component_has_local_witness(s,start,end);
                let i=choose|i:int|0<=i<s.len() && #[trigger] bad_reference_at(s,i);
                assert(!bad_reference_at(s,i));
                assert(false);
            }
        }
        assert(reference_exact_lexical_components(s));
    } else if reference_exact_lexical_components(s) {
        assert forall|i:int| 0<=i<s.len() implies !#[trigger] bad_reference_at(s,i) by {
            assert(!forbidden_reference_byte(s[i]));
            if bad_reference_at(s,i) {
                local_component_has_bad_bounds(s,i);
                let (start,end)=choose|start:int,end:int| #[trigger] reference_component_bounds(s,start,end)
                    && bad_reference_component(s,start,end);
                assert(!bad_reference_component(s,start,end));
                assert(false);
            }
        }
        assert(reference_lexical_patterns(s));
    }
}

fn ordinary_reference_lexical_bytes(bytes:&[u8])->(accepted:bool)
    ensures accepted <==> reference_lexical_patterns(bytes@),
        accepted <==> reference_exact_lexical_components(bytes@),
{
    proof { lexical_patterns_match_exact_slash_components(bytes@); }
    observation_relative_reference_lexical!(verus_exec_expr,bytes,i,
        [invariant bytes@.len()>0, bytes@[0]!=b'-', 0<=i<=bytes.len(),
            reference_lexical_patterns(bytes@) <==> reference_exact_lexical_components(bytes@),
            forall|j:int| 0<=j<i ==> !#[trigger] bad_reference_at(bytes@,j)
         decreases bytes.len()-i],
        [proof {
             assert(bad_reference_at(bytes@,i as int));
             assert(!reference_lexical_patterns(bytes@));
         }],
        [proof { assert(reference_lexical_patterns(bytes@)); }])
}

#[cfg(cockpit_verus_negative)]
fn ordinary_reference_rejects_empty() {
    let bytes:[u8;0]=[];
    let accepted=ordinary_reference_lexical_bytes(&bytes);
    proof {
        assert(!reference_lexical_patterns(bytes@));
        assert(!accepted);
        assert(accepted);
    }
}

#[cfg(cockpit_verus_negative_reference_lexical_leading_hyphen)]
fn ordinary_reference_rejects_leading_hyphen() {
    let bytes:[u8;2]=[b'-',b'a'];
    let accepted=ordinary_reference_lexical_bytes(&bytes);
    proof {
        assert(!reference_lexical_patterns(bytes@));
        assert(!accepted);
        assert(accepted);
    }
}

#[cfg(cockpit_verus_negative_reference_lexical_backslash)]
fn ordinary_reference_rejects_backslash() {
    let bytes:[u8;3]=[b'a',b'\\',b'b'];
    let accepted=ordinary_reference_lexical_bytes(&bytes);
    proof {
        assert(bad_reference_at(bytes@,1));
        assert(!accepted);
        assert(accepted);
    }
}

#[cfg(cockpit_verus_negative_reference_lexical_colon)]
fn ordinary_reference_rejects_colon() {
    let bytes:[u8;3]=[b'a',b':',b'b'];
    let accepted=ordinary_reference_lexical_bytes(&bytes);
    proof {
        assert(bad_reference_at(bytes@,1));
        assert(!accepted);
        assert(accepted);
    }
}

#[cfg(cockpit_verus_negative_reference_lexical_nul)]
fn ordinary_reference_rejects_nul() {
    let bytes:[u8;3]=[b'a',0u8,b'b'];
    let accepted=ordinary_reference_lexical_bytes(&bytes);
    proof {
        assert(bad_reference_at(bytes@,1));
        assert(!accepted);
        assert(accepted);
    }
}

#[cfg(cockpit_verus_negative_reference_lexical_leading_slash)]
fn ordinary_reference_rejects_leading_slash() {
    let bytes:[u8;2]=[b'/',b'a'];
    let accepted=ordinary_reference_lexical_bytes(&bytes);
    proof {
        assert(bad_reference_at(bytes@,0));
        assert(!accepted);
        assert(accepted);
    }
}

#[cfg(cockpit_verus_negative_reference_lexical_trailing_slash)]
fn ordinary_reference_rejects_trailing_slash() {
    let bytes:[u8;2]=[b'a',b'/'];
    let accepted=ordinary_reference_lexical_bytes(&bytes);
    proof {
        assert(bad_reference_at(bytes@,1));
        assert(!accepted);
        assert(accepted);
    }
}

#[cfg(cockpit_verus_negative_reference_lexical_double_slash)]
fn ordinary_reference_rejects_double_slash() {
    let bytes:[u8;4]=[b'a',b'/',b'/',b'b'];
    let accepted=ordinary_reference_lexical_bytes(&bytes);
    proof {
        assert(bad_reference_at(bytes@,2));
        assert(!accepted);
        assert(accepted);
    }
}

#[cfg(cockpit_verus_negative_reference_lexical_dot_component)]
fn ordinary_reference_rejects_dot_component() {
    let bytes:[u8;5]=[b'a',b'/',b'.',b'/',b'b'];
    let accepted=ordinary_reference_lexical_bytes(&bytes);
    proof {
        assert(bad_reference_at(bytes@,2));
        assert(!accepted);
        assert(accepted);
    }
}

#[cfg(cockpit_verus_negative_reference_lexical_dotdot_component)]
fn ordinary_reference_rejects_dotdot_component() {
    let bytes:[u8;6]=[b'a',b'/',b'.',b'.',b'/',b'b'];
    let accepted=ordinary_reference_lexical_bytes(&bytes);
    proof {
        assert(bad_reference_at(bytes@,2));
        assert(!accepted);
        assert(accepted);
    }
}

fn ordinary_reference_preserves_lexically_legal_boundaries() {
    let bytes=[b'a',b'/',b'-',b'.',b'.',b'.',b'/',b'.',b'x',b'.',0xc3u8,0xa9u8,b' '];
    proof {
        assert forall|i:int| 0<=i<bytes@.len() implies !#[trigger] bad_reference_at(bytes@,i) by {
            assert(0<=i<13);
            assert(i==0 || i==1 || i==2 || i==3 || i==4 || i==5 || i==6 || i==7 || i==8 || i==9 || i==10 || i==11 || i==12);
        }
        assert(reference_lexical_patterns(bytes@));
    }
    let accepted=ordinary_reference_lexical_bytes(&bytes);
    assert(accepted);
}
}
