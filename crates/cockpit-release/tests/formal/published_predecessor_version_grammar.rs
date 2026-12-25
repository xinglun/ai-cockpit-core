use vstd::prelude::*;
#[path = "../../src/published_predecessor/version_rule.rs"]
mod rule;
use rule::{predecessor_decimal_digit, predecessor_decimal_component, predecessor_tag_version, predecessor_version_array};

verus! {
spec fn digit(b:u8)->bool { b'0' <= b && b <= b'9' }
spec fn decimal(bytes:Seq<u8>, start:int, end:int)->nat
    decreases end-start
{
    if end<=start { 0 }
    else { decimal(bytes,start,end-1)*10 + (bytes[end-1] as int - 48) as nat }
}
spec fn valid_component(bytes:Seq<u8>, start:int, end:int)->bool {
    0<=start<end<=bytes.len()
    && (forall|j:int| start<=j<end ==> digit(#[trigger] bytes[j]))
    && (end==bytes.len() || !digit(bytes[end]))
    && (end==start+1 || bytes[start]!=b'0')
    && decimal(bytes,start,end)<=u64::MAX
}
proof fn decimal_prefix_monotone(bytes:Seq<u8>, start:int, short:int, long:int)
    requires 0<=start<=short<=long<=bytes.len()
    ensures decimal(bytes,start,short)<=decimal(bytes,start,long)
    decreases long-short
{
    if short<long {
        decimal_prefix_monotone(bytes,start,short,long-1);
        reveal(decimal);
        assert(decimal(bytes,start,long)>=decimal(bytes,start,long-1));
    }
}
proof fn maximal_digit_prefix_beyond(bytes:Seq<u8>, start:int, target:int, end:int)
    requires 0<=start<=target<bytes.len(),
       (forall|j:int| start<=j<=target ==> digit(#[trigger] bytes[j])),
       valid_component(bytes,start,end)
    ensures end>target
{
    if end<=target { assert(digit(bytes[end])); }
}

fn component(bytes:&[u8], start:usize)->(r:Option<(u64,usize)>)
    ensures match r {
        Some((value,end)) => valid_component(bytes@,start as int,end as int)
            && value == decimal(bytes@,start as int,end as int),
        None => forall|end:int| !valid_component(bytes@,start as int,end),
    }
{
    predecessor_decimal_component!(verus_exec_expr, bytes, start, i, value, next_value,
        [proof {
          assert forall|end:int| !valid_component(bytes@,start as int,end) by {
              if valid_component(bytes@,start as int,end) { assert(digit(bytes@[start as int])); }
          }
        }],
        [proof {
          assert forall|end:int| !valid_component(bytes@, start as int,end) by {
             if valid_component(bytes@,start as int,end) {
                 assert(digit(bytes@[start as int]));
                 assert(digit(bytes@[start+1]));
                 if end==start+1 { assert(digit(bytes@[end])); }
             }
          }
        }],
        [invariant
            start < bytes.len(), start <= i <= bytes.len(),
            digit(bytes@[start as int]),
            bytes@[start as int]!=b'0' || start+1==bytes.len() || !digit(bytes@[start+1]),
            forall|j:int| start<=j<i ==> digit(#[trigger] bytes@[j]),
            value == decimal(bytes@,start as int,i as int),
            decreases bytes.len()-i],
        [proof {
           assert(digit(bytes@[i as int]));
           assert forall|j:int| start<=j<=i implies digit(#[trigger] bytes@[j]) by {}
           reveal(decimal);
           assert(decimal(bytes@,start as int,i+1) == next_value);
           assert forall|end:int| !valid_component(bytes@,start as int,end) by {
              if valid_component(bytes@,start as int,end) {
                  maximal_digit_prefix_beyond(bytes@,start as int,i as int,end);
                  decimal_prefix_monotone(bytes@,start as int,i+1,end);
                  assert(decimal(bytes@,start as int,end)>u64::MAX);
              }
           }
        }],
        [proof {
            reveal(decimal);
            assert(decimal(bytes@,start as int,i+1)==next_value);
        }],
        [proof {
            assert(i>start);
            if bytes@[start as int]==b'0' && i>start+1 {
                assert(digit(bytes@[start+1]));
            }
        }])
}

proof fn component_end_unique(bytes:Seq<u8>, start:int, left:int, right:int)
    requires valid_component(bytes,start,left), valid_component(bytes,start,right)
    ensures left==right
{
    if left<right { assert(digit(bytes[left])); }
    else if right<left { assert(digit(bytes[right])); }
}

spec fn tag_positions(bytes:Seq<u8>, i:int,j:int)->bool {
    1<i<j<bytes.len()
    && bytes[0]==b'v'
    && bytes[i]==b'.' && bytes[j]==b'.'
    && valid_component(bytes,1,i)
    && valid_component(bytes,i+1,j)
    && valid_component(bytes,j+1,bytes.len() as int)
}
proof fn tag_positions_have_unique_splits(bytes:Seq<u8>,i:int,j:int,a:int,b:int)
    requires tag_positions(bytes,i,j), tag_positions(bytes,a,b)
    ensures i==a && j==b
{
    component_end_unique(bytes,1,i,a);
    component_end_unique(bytes,i+1,j,b);
}
fn tag_version(bytes:&[u8])->(result:Option<(u64,u64,u64)>)
    ensures result.is_some() <==> (exists|x:int,y:int| tag_positions(bytes@,x,y)),
      forall|x:int,y:int| tag_positions(bytes@,x,y) ==> result == Some((
          decimal(bytes@,1,x) as u64,
          decimal(bytes@,x+1,y) as u64,
          decimal(bytes@,y+1,bytes@.len() as int) as u64
      ))
{
    predecessor_tag_version!(verus_exec_expr,bytes,a,i,b,j,c,k,parsed,
        [proof { assert forall|x:int,y:int| !tag_positions(bytes@,x,y) by {} }],
        [proof { assert forall|x:int,y:int| !tag_positions(bytes@,x,y) by {
            if tag_positions(bytes@,x,y) { assert(!valid_component(bytes@,1,x)); }
        }}],
        [proof { assert forall|x:int,y:int| !tag_positions(bytes@,x,y) by {
            if tag_positions(bytes@,x,y) { component_end_unique(bytes@,1,i as int,x); }
        }}],
        [proof { assert forall|x:int,y:int| !tag_positions(bytes@,x,y) by {
            if tag_positions(bytes@,x,y) { component_end_unique(bytes@,1,i as int,x); assert(!valid_component(bytes@,i+1,y)); }
        }}],
        [proof { assert forall|x:int,y:int| !tag_positions(bytes@,x,y) by {
            if tag_positions(bytes@,x,y) {
                component_end_unique(bytes@,1,i as int,x);
                component_end_unique(bytes@,i+1,j as int,y);
            }
        }}],
        [proof { assert forall|x:int,y:int| !tag_positions(bytes@,x,y) by {
            if tag_positions(bytes@,x,y) {
                component_end_unique(bytes@,1,i as int,x);
                component_end_unique(bytes@,i+1,j as int,y);
                assert(!valid_component(bytes@,j+1,bytes@.len() as int));
            }
        }}],
        [proof { assert forall|x:int,y:int| !tag_positions(bytes@,x,y) by {
            if tag_positions(bytes@,x,y) {
                component_end_unique(bytes@,1,i as int,x);
                component_end_unique(bytes@,i+1,j as int,y);
                component_end_unique(bytes@,j+1,k as int,bytes@.len() as int);
            }
        }}],
        [proof {
            assert(tag_positions(bytes@,i as int,j as int));
            assert(exists|x:int,y:int| tag_positions(bytes@,x,y));
            assert forall|x:int,y:int| tag_positions(bytes@,x,y) implies parsed == (
                decimal(bytes@,1,x) as u64,
                decimal(bytes@,x+1,y) as u64,
                decimal(bytes@,y+1,bytes@.len() as int) as u64
            ) by {
                tag_positions_have_unique_splits(bytes@,i as int,j as int,x,y);
            }
        }])
}

fn version(bytes:&[u8])->(r:Option<[u64;3]>)
    ensures r.is_some() <==> (exists|x:int,y:int| tag_positions(bytes@,x,y)),
      forall|x:int,y:int| tag_positions(bytes@,x,y) ==> r == Some([
          decimal(bytes@,1,x) as u64,
          decimal(bytes@,x+1,y) as u64,
          decimal(bytes@,y+1,bytes@.len() as int) as u64
      ])
{
    predecessor_version_array!(tag_version(bytes))
}

#[cfg(cockpit_verus_negative)]
fn nonliteral_prefix_cannot_be_a_version() {
    let mut bytes=Vec::<u8>::new();
    bytes.push(86u8);
    bytes.push(49u8);
    bytes.push(46u8);
    bytes.push(50u8);
    bytes.push(46u8);
    bytes.push(51u8);
    proof { assert(bytes@ =~= seq![86u8,49u8,46u8,50u8,46u8,51u8]); }
    proof {
        assert forall|x:int,y:int| !tag_positions(bytes@,x,y) by {}
    }
    let result = version(bytes.as_slice());
    assert(result.is_none());
    assert(result.is_some());
}

#[cfg(cockpit_verus_negative_predecessor_grammar_leading_zero)]
fn multiple_digit_leading_zero_cannot_be_a_version() {
    let mut bytes=Vec::<u8>::new();
    bytes.push(118u8);
    bytes.push(48u8);
    bytes.push(49u8);
    bytes.push(46u8);
    bytes.push(50u8);
    bytes.push(46u8);
    bytes.push(51u8);
    proof { assert(bytes@ =~= seq![118u8,48u8,49u8,46u8,50u8,46u8,51u8]); }
    proof {
        assert forall|x:int,y:int| !tag_positions(bytes@,x,y) by {
            if tag_positions(bytes@,x,y) {
                assert(bytes@[1]==b'0');
                assert(x==2);
                assert(bytes@[2]!=b'.');
            }
        }
    }
    let result = version(bytes.as_slice());
    assert(result.is_none());
    assert(result.is_some());
}

#[cfg(cockpit_verus_negative_predecessor_grammar_separator)]
fn non_dot_separator_cannot_be_a_version() {
    let mut bytes=Vec::<u8>::new();
    bytes.push(118u8);
    bytes.push(49u8);
    bytes.push(45u8);
    bytes.push(50u8);
    bytes.push(46u8);
    bytes.push(51u8);
    proof { assert(bytes@ =~= seq![118u8,49u8,45u8,50u8,46u8,51u8]); }
    proof {
        assert forall|x:int,y:int| !tag_positions(bytes@,x,y) by {
            if tag_positions(bytes@,x,y) {
                assert(x==4);
                assert(!digit(bytes@[2]));
            }
        }
    }
    let result = version(bytes.as_slice());
    assert(result.is_none());
    assert(result.is_some());
}

#[cfg(cockpit_verus_negative_predecessor_grammar_fourth)]
fn fourth_component_cannot_be_a_version() {
    let mut bytes=Vec::<u8>::new();
    bytes.push(118u8);
    bytes.push(49u8);
    bytes.push(46u8);
    bytes.push(50u8);
    bytes.push(46u8);
    bytes.push(51u8);
    bytes.push(46u8);
    bytes.push(52u8);
    proof { assert(bytes@ =~= seq![118u8,49u8,46u8,50u8,46u8,51u8,46u8,52u8]); }
    proof {
        assert forall|x:int,y:int| !tag_positions(bytes@,x,y) by {
            if tag_positions(bytes@,x,y) {
                assert(x==2 || x==4 || x==6);
                if x>2 { assert(digit(bytes@[2])); }
                assert(y==4 || y==6);
                if y>4 { assert(digit(bytes@[4])); }
                assert(digit(bytes@[6]));
            }
        }
    }
    let result = version(bytes.as_slice());
    assert(result.is_none());
    assert(result.is_some());
}

#[cfg(cockpit_verus_negative_predecessor_grammar_value)]
fn canonical_tag_cannot_return_wrong_value() {
    let mut bytes=Vec::<u8>::new();
    bytes.push(118u8);
    bytes.push(49u8);
    bytes.push(46u8);
    bytes.push(50u8);
    bytes.push(46u8);
    bytes.push(51u8);
    proof { assert(bytes@ =~= seq![118u8,49u8,46u8,50u8,46u8,51u8]); }
    proof {
        reveal_with_fuel(decimal,3);
        assert(decimal(bytes@,1,1)==0);
        assert(decimal(bytes@,3,3)==0);
        assert(decimal(bytes@,5,5)==0);
        assert(decimal(bytes@,1,2)==1);
        assert(decimal(bytes@,3,4)==2);
        assert(decimal(bytes@,5,6)==3);
        assert(valid_component(bytes@,1,2));
        assert(valid_component(bytes@,3,4));
        assert(valid_component(bytes@,5,6));
        assert(tag_positions(bytes@,2,4));
    }
    let result = version(bytes.as_slice());
    assert(result==Some([1u64,2,3]));
    assert(result==Some([1u64,2,4]));
}

#[cfg(cockpit_verus_negative_predecessor_grammar_overflow)]
fn u64_overflow_component_cannot_be_accepted() {
    let mut bytes=Vec::<u8>::new();
    bytes.push(49u8);
    bytes.push(56u8);
    bytes.push(52u8);
    bytes.push(52u8);
    bytes.push(54u8);
    bytes.push(55u8);
    bytes.push(52u8);
    bytes.push(52u8);
    bytes.push(48u8);
    bytes.push(55u8);
    bytes.push(51u8);
    bytes.push(55u8);
    bytes.push(48u8);
    bytes.push(57u8);
    bytes.push(53u8);
    bytes.push(53u8);
    bytes.push(49u8);
    bytes.push(54u8);
    bytes.push(49u8);
    bytes.push(54u8);
    proof {
        assert(bytes@ =~= seq![49u8,56u8,52u8,52u8,54u8,55u8,52u8,52u8,48u8,55u8,51u8,55u8,48u8,57u8,53u8,53u8,49u8,54u8,49u8,54u8]);
        reveal_with_fuel(decimal,3);
        assert(decimal(bytes@,0,0)==0);
        assert(decimal(bytes@,0,1)==1nat);
        assert(decimal(bytes@,0,2)==18nat);
        assert(decimal(bytes@,0,3)==184nat);
        assert(decimal(bytes@,0,4)==1844nat);
        assert(decimal(bytes@,0,5)==18446nat);
        assert(decimal(bytes@,0,6)==184467nat);
        assert(decimal(bytes@,0,7)==1844674nat);
        assert(decimal(bytes@,0,8)==18446744nat);
        assert(decimal(bytes@,0,9)==184467440nat);
        assert(decimal(bytes@,0,10)==1844674407nat);
        assert(decimal(bytes@,0,11)==18446744073nat);
        assert(decimal(bytes@,0,12)==184467440737nat);
        assert(decimal(bytes@,0,13)==1844674407370nat);
        assert(decimal(bytes@,0,14)==18446744073709nat);
        assert(decimal(bytes@,0,15)==184467440737095nat);
        assert(decimal(bytes@,0,16)==1844674407370955nat);
        assert(decimal(bytes@,0,17)==18446744073709551nat);
        assert(decimal(bytes@,0,18)==184467440737095516nat);
        assert(decimal(bytes@,0,19)==1844674407370955161nat);
        assert(decimal(bytes@,0,20)==18446744073709551616nat);
        assert forall|j:int| 0<=j<bytes@.len() implies digit(#[trigger] bytes@[j]) by {}
        assert forall|end:int| !valid_component(bytes@,0,end) by {
            if valid_component(bytes@,0,end) {
                if end<bytes@.len() { assert(digit(bytes@[end])); }
                assert(end==20);
                assert(decimal(bytes@,0,end)>u64::MAX);
            }
        }
    }
    let result=component(bytes.as_slice(),0);
    assert(result.is_none());
    assert(result.is_some());
}
}
