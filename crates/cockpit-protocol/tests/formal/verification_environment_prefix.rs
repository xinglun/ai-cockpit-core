use vstd::prelude::*;
#[path = "../../src/verification_environment_prefix_rule.rs"]
mod rule;
use rule::{assignment_name_byte, assignment_scan, environment_prefix_count, environment_target_index,
    literal_environment_program};
verus! {
spec fn name_byte(byte:u8, i:int)->bool {
    byte == b'_' || b'A' <= byte <= b'Z' || b'a' <= byte <= b'z'
        || i > 0 && b'0' <= byte <= b'9'
}
spec fn assignment_spec(bytes:Seq<u8>)->bool {
    exists|separator:int| 0 <= separator && separator+1 < bytes.len() && #[trigger] bytes[separator] == b'='
        && forall|j:int| 0 <= j < separator ==> name_byte(#[trigger] bytes[j],j)
}
fn assignment_bytes(bytes:&[u8])->(accepted:bool)
    ensures accepted == assignment_spec(bytes@)
{
    assignment_scan!(verus_exec_expr, bytes, i,
       [invariant i <= bytes.len(),
         forall|j:int| 0 <= j < i ==> name_byte(#[trigger] bytes@[j],j) decreases bytes.len()-i],
       [proof {
          if i + 1 < bytes.len() {
             assert(bytes@[i as int] == b'=');
             assert(assignment_spec(bytes@));
          } else {
             assert forall|s:int| 0 <= s && s+1 < bytes@.len() && #[trigger] bytes@[s] == b'=' implies
                 !(forall|j:int| 0<=j<s ==> name_byte(#[trigger] bytes@[j],j)) by {
                 if s < i { assert(name_byte(bytes@[s],s)); }
             }
          }
       }],
       [proof {
         assert(!name_byte(bytes@[i as int], i as int));
         assert forall|s:int| 0 <= s && s+1 < bytes@.len() && #[trigger] bytes@[s] == b'=' implies
             !(forall|j:int| 0<=j<s ==> name_byte(#[trigger] bytes@[j],j)) by {
             if s < i { assert(name_byte(bytes@[s],s)); }
             else if s > i { assert(!name_byte(bytes@[i as int], i as int)); }
         }
       }],
       [proof { assert forall|s:int| 0 <= s < bytes@.len() implies bytes@[s] != b'=' by {
           assert(name_byte(bytes@[s],s));
       } }])
}
fn is_environment_assignment(value:&Vec<u8>)->(result:bool)
    ensures result == assignment_spec(value@)
{ assignment_bytes(value.as_slice()) }
spec fn prefix_spec(args:Seq<Vec<u8>>, count:int)->bool {
    0 <= count <= args.len()
    && (forall|j:int| 0<=j<count ==> assignment_spec(#[trigger] args[j]@))
    && (count == args.len() || !assignment_spec(args[count]@))
}
fn prefix_count(args:&[Vec<u8>])->(count:usize)
    ensures prefix_spec(args@, count as int)
{
    environment_prefix_count!(verus_exec_expr, args, i,
       [invariant i <= args.len(), forall|j:int| 0<=j<i ==> assignment_spec(#[trigger] args@[j]@) decreases args.len()-i],
       [],
       [proof { assert(assignment_spec(args@[i as int]@)); }],
       [])
}
proof fn prefix_spec_unique(args:Seq<Vec<u8>>, a:int, b:int)
    requires prefix_spec(args,a), prefix_spec(args,b)
    ensures a==b
{
    if a < b {
       assert(assignment_spec(args[a]@));
    } else if b < a {
       assert(assignment_spec(args[b]@));
    }
}
spec fn exact_target_index(program:Seq<u8>, args:Seq<Vec<u8>>, target:Option<usize>)->bool {
    match target {
      Some(i) => program == seq![b'e',b'n',b'v'] && i>0 && i < args.len()
             && prefix_spec(args,i as int),
      None => program != seq![b'e',b'n',b'v'] ||
       forall|i:int| prefix_spec(args,i) ==> i == 0 || i == args.len()
    }
}
fn environment_prefixed_target_index(program:&[u8], args:&[Vec<u8>])->(result:Option<usize>)
    ensures exact_target_index(program@,args@,result)
{
    let is_env = literal_environment_program!(program);
    proof { if is_env { assert(program@ =~= seq![b'e',b'n',b'v']); } else if program@ == seq![b'e',b'n',b'v'] { assert(program@.len()==3); assert(program@[0]==b'e' && program@[1]==b'n' && program@[2]==b'v'); } }
    let count = prefix_count(args);
    let result = environment_target_index!(is_env,count,args.len());
    proof {
       if result.is_none() && is_env {
          assert forall|i:int| prefix_spec(args@,i) implies i==0 || i==args.len() by {
              prefix_spec_unique(args@,i,count as int);
          }
       }
    }
    result
}

fn exact_prefix_positive() {
    let mut a = Vec::new();
    let mut b = Vec::new();
    let mut c = Vec::new();
    let mut d = Vec::new();
    a.push(b'='); a.push(b'x');
    b.push(b'_'); b.push(b'1'); b.push(b'='); b.push(b'=');
    c.push(b'n'); c.push(b'o'); c.push(b'd'); c.push(b'e');
    d.push(b'x'); d.push(b'='); d.push(b'y');
    let mut args = Vec::new();
    args.push(a); args.push(b); args.push(c); args.push(d);
    proof {
      assert(args@[0]@ =~= seq![b'=',b'x']);
      assert(args@[1]@ =~= seq![b'_',b'1',b'=',b'=']);
      assert(args@[2]@ =~= seq![b'n',b'o',b'd',b'e']);
      assert(assignment_spec(args@[0]@));
      assert(assignment_spec(args@[1]@));
      assert(!assignment_spec(args@[2]@));
      assert(prefix_spec(args@,2));
    }
    let mut p = Vec::new(); p.push(b'e');p.push(b'n');p.push(b'v');
    proof { assert(p@ =~= seq![b'e',b'n',b'v']); }
    let result = environment_prefixed_target_index(p.as_slice(),args.as_slice());
    proof {
       if let Some(i)= result { prefix_spec_unique(args@,i as int,2); }
       else { assert(prefix_spec(args@,2)); assert(args@.len() == 4); assert(false); }
    }
    assert(result == Some(2usize));
}
#[cfg(cockpit_verus_negative)]
fn environment_prefix_rejects_zero_assignment() {
    let mut args=Vec::<Vec<u8>>::new();
    let mut t0 = Vec::new();
    t0.push(110u8);
    t0.push(111u8);
    t0.push(100u8);
    t0.push(101u8);
    args.push(t0);
    let mut t1 = Vec::new();
    t1.push(104u8);
    t1.push(101u8);
    t1.push(108u8);
    t1.push(112u8);
    t1.push(101u8);
    t1.push(114u8);
    t1.push(46u8);
    t1.push(106u8);
    t1.push(115u8);
    args.push(t1);
    let mut p=Vec::new();
    p.push(101u8);
    p.push(110u8);
    p.push(118u8);
    proof {
       assert(args@[0]@ =~= seq![110u8,111u8,100u8,101u8]);
       assert(!assignment_spec(args@[0]@));
       assert(args@[1]@ =~= seq![104u8,101u8,108u8,112u8,101u8,114u8,46u8,106u8,115u8]);
       assert(p@ =~= seq![101u8,110u8,118u8]);
       assert(args@.len()==2);
       assert(prefix_spec(args@,0));
    }
    let result = environment_prefixed_target_index(p.as_slice(),args.as_slice());
    proof { if let Some(i)=result { prefix_spec_unique(args@,i as int,0); assert(false); } }
    assert(result.is_none());
    assert(result.is_some());
}
#[cfg(cockpit_verus_negative_env_prefix_all_assignment)]
fn environment_prefix_rejects_all_assignment() {
    let mut args=Vec::<Vec<u8>>::new();
    let mut t0 = Vec::new();
    t0.push(65u8);
    t0.push(61u8);
    t0.push(120u8);
    args.push(t0);
    let mut t1 = Vec::new();
    t1.push(66u8);
    t1.push(61u8);
    t1.push(121u8);
    args.push(t1);
    let mut p=Vec::new();
    p.push(101u8);
    p.push(110u8);
    p.push(118u8);
    proof {
       assert(args@[0]@ =~= seq![65u8,61u8,120u8]);
       assert(assignment_spec(args@[0]@));
       assert(args@[1]@ =~= seq![66u8,61u8,121u8]);
       assert(assignment_spec(args@[1]@));
       assert(p@ =~= seq![101u8,110u8,118u8]);
       assert(args@.len()==2);
       assert(prefix_spec(args@,2));
    }
    let result = environment_prefixed_target_index(p.as_slice(),args.as_slice());
    proof { if let Some(i)=result { prefix_spec_unique(args@,i as int,2); assert(false); } }
    assert(result.is_none());
    assert(result.is_some());
}
#[cfg(cockpit_verus_negative_env_prefix_empty_args)]
fn environment_prefix_rejects_empty_args() {
    let mut args=Vec::<Vec<u8>>::new();
    let mut p=Vec::new();
    p.push(101u8);
    p.push(110u8);
    p.push(118u8);
    proof {
       assert(p@ =~= seq![101u8,110u8,118u8]);
       assert(args@.len()==0);
       assert(prefix_spec(args@,0));
    }
    let result = environment_prefixed_target_index(p.as_slice(),args.as_slice());
    proof { if let Some(i)=result { prefix_spec_unique(args@,i as int,0); assert(false); } }
    assert(result.is_none());
    assert(result.is_some());
}
#[cfg(cockpit_verus_negative_env_prefix_not_literal)]
fn environment_prefix_rejects_not_literal() {
    let mut args=Vec::<Vec<u8>>::new();
    let mut t0 = Vec::new();
    t0.push(65u8);
    t0.push(61u8);
    t0.push(120u8);
    args.push(t0);
    let mut t1 = Vec::new();
    t1.push(110u8);
    t1.push(111u8);
    t1.push(100u8);
    t1.push(101u8);
    args.push(t1);
    let mut p=Vec::new();
    p.push(69u8);
    p.push(78u8);
    p.push(86u8);
    proof {
       assert(args@[0]@ =~= seq![65u8,61u8,120u8]);
       assert(assignment_spec(args@[0]@));
       assert(args@[1]@ =~= seq![110u8,111u8,100u8,101u8]);
       assert(!assignment_spec(args@[1]@));
       assert(p@ =~= seq![69u8,78u8,86u8]);
       assert(args@.len()==2);
       assert(prefix_spec(args@,1));
    }
    let result = environment_prefixed_target_index(p.as_slice(),args.as_slice());
    assert(result.is_none());
    assert(result.is_some());
}
#[cfg(cockpit_verus_negative_env_prefix_empty_value)]
fn environment_prefix_rejects_empty_value() {
    let mut args=Vec::<Vec<u8>>::new();
    let mut t0 = Vec::new();
    t0.push(65u8);
    t0.push(61u8);
    args.push(t0);
    let mut t1 = Vec::new();
    t1.push(110u8);
    t1.push(111u8);
    t1.push(100u8);
    t1.push(101u8);
    args.push(t1);
    let mut p=Vec::new();
    p.push(101u8);
    p.push(110u8);
    p.push(118u8);
    proof {
       assert(args@[0]@ =~= seq![65u8,61u8]);
       assert(!assignment_spec(args@[0]@));
       assert(args@[1]@ =~= seq![110u8,111u8,100u8,101u8]);
       assert(p@ =~= seq![101u8,110u8,118u8]);
       assert(args@.len()==2);
       assert(prefix_spec(args@,0));
    }
    let result = environment_prefixed_target_index(p.as_slice(),args.as_slice());
    proof { if let Some(i)=result { prefix_spec_unique(args@,i as int,0); assert(false); } }
    assert(result.is_none());
    assert(result.is_some());
}
#[cfg(cockpit_verus_negative_env_prefix_digit_first)]
fn environment_prefix_rejects_digit_first() {
    let mut args=Vec::<Vec<u8>>::new();
    let mut t0 = Vec::new();
    t0.push(49u8);
    t0.push(65u8);
    t0.push(61u8);
    t0.push(120u8);
    args.push(t0);
    let mut t1 = Vec::new();
    t1.push(110u8);
    t1.push(111u8);
    t1.push(100u8);
    t1.push(101u8);
    args.push(t1);
    let mut p=Vec::new();
    p.push(101u8);
    p.push(110u8);
    p.push(118u8);
    proof {
       assert(args@[0]@ =~= seq![49u8,65u8,61u8,120u8]);
       assert(!assignment_spec(args@[0]@));
       assert(args@[1]@ =~= seq![110u8,111u8,100u8,101u8]);
       assert(p@ =~= seq![101u8,110u8,118u8]);
       assert(args@.len()==2);
       assert(prefix_spec(args@,0));
    }
    let result = environment_prefixed_target_index(p.as_slice(),args.as_slice());
    proof { if let Some(i)=result { prefix_spec_unique(args@,i as int,0); assert(false); } }
    assert(result.is_none());
    assert(result.is_some());
}
#[cfg(cockpit_verus_negative_env_prefix_non_ascii_name)]
fn environment_prefix_rejects_non_ascii_name() {
    let mut args=Vec::<Vec<u8>>::new();
    let mut t0 = Vec::new();
    t0.push(195u8);
    t0.push(169u8);
    t0.push(61u8);
    t0.push(120u8);
    args.push(t0);
    let mut t1 = Vec::new();
    t1.push(110u8);
    t1.push(111u8);
    t1.push(100u8);
    t1.push(101u8);
    args.push(t1);
    let mut p=Vec::new();
    p.push(101u8);
    p.push(110u8);
    p.push(118u8);
    proof {
       assert(args@[0]@ =~= seq![195u8,169u8,61u8,120u8]);
       assert(!assignment_spec(args@[0]@));
       assert(args@[1]@ =~= seq![110u8,111u8,100u8,101u8]);
       assert(p@ =~= seq![101u8,110u8,118u8]);
       assert(args@.len()==2);
       assert(prefix_spec(args@,0));
    }
    let result = environment_prefixed_target_index(p.as_slice(),args.as_slice());
    proof { if let Some(i)=result { prefix_spec_unique(args@,i as int,0); assert(false); } }
    assert(result.is_none());
    assert(result.is_some());
}
#[cfg(cockpit_verus_negative_env_prefix_ordered_tail)]
fn environment_prefix_rejects_ordered_tail() {
    let mut args=Vec::<Vec<u8>>::new();
    let mut t0 = Vec::new();
    t0.push(65u8);
    t0.push(61u8);
    t0.push(120u8);
    args.push(t0);
    let mut t1 = Vec::new();
    t1.push(110u8);
    t1.push(111u8);
    t1.push(100u8);
    t1.push(101u8);
    args.push(t1);
    let mut t2 = Vec::new();
    t2.push(66u8);
    t2.push(61u8);
    t2.push(121u8);
    args.push(t2);
    let mut p=Vec::new();
    p.push(101u8);
    p.push(110u8);
    p.push(118u8);
    proof {
       assert(args@[0]@ =~= seq![65u8,61u8,120u8]);
       assert(assignment_spec(args@[0]@));
       assert(args@[1]@ =~= seq![110u8,111u8,100u8,101u8]);
       assert(!assignment_spec(args@[1]@));
       assert(args@[2]@ =~= seq![66u8,61u8,121u8]);
       assert(p@ =~= seq![101u8,110u8,118u8]);
       assert(args@.len()==3);
       assert(prefix_spec(args@,1));
    }
    let result = environment_prefixed_target_index(p.as_slice(),args.as_slice());
    proof { if let Some(i)=result { prefix_spec_unique(args@,i as int,1); } else { assert(prefix_spec(args@,1)); assert(false); } }
    assert(result == Some(1usize));
    assert(result == Some(2usize));
}
#[cfg(cockpit_verus_negative_env_prefix_empty_name)]
fn environment_prefix_cannot_reject_empty_name() {
    let mut args=Vec::<Vec<u8>>::new();
    let mut t0 = Vec::new();
    t0.push(61u8);
    t0.push(120u8);
    args.push(t0);
    let mut t1 = Vec::new();
    t1.push(110u8);
    t1.push(111u8);
    t1.push(100u8);
    t1.push(101u8);
    args.push(t1);
    let mut p=Vec::new();
    p.push(101u8);
    p.push(110u8);
    p.push(118u8);
    proof {
       assert(args@[0]@ =~= seq![61u8,120u8]);
       assert(assignment_spec(args@[0]@));
       assert(args@[1]@ =~= seq![110u8,111u8,100u8,101u8]);
       assert(!assignment_spec(args@[1]@));
       assert(p@ =~= seq![101u8,110u8,118u8]);
       assert(args@.len()==2);
       assert(prefix_spec(args@,1));
    }
    let result = environment_prefixed_target_index(p.as_slice(),args.as_slice());
    proof { if let Some(i)=result { prefix_spec_unique(args@,i as int,1); } else { assert(prefix_spec(args@,1)); assert(false); } }
    assert(result == Some(1usize));
    assert(result.is_none());
}
#[cfg(cockpit_verus_negative_env_prefix_second_equal)]
fn environment_prefix_cannot_reject_second_equal() {
    let mut args=Vec::<Vec<u8>>::new();
    let mut t0 = Vec::new();
    t0.push(65u8);
    t0.push(61u8);
    t0.push(61u8);
    args.push(t0);
    let mut t1 = Vec::new();
    t1.push(110u8);
    t1.push(111u8);
    t1.push(100u8);
    t1.push(101u8);
    args.push(t1);
    let mut p=Vec::new();
    p.push(101u8);
    p.push(110u8);
    p.push(118u8);
    proof {
       assert(args@[0]@ =~= seq![65u8,61u8,61u8]);
       assert(assignment_spec(args@[0]@));
       assert(args@[1]@ =~= seq![110u8,111u8,100u8,101u8]);
       assert(!assignment_spec(args@[1]@));
       assert(p@ =~= seq![101u8,110u8,118u8]);
       assert(args@.len()==2);
       assert(prefix_spec(args@,1));
    }
    let result = environment_prefixed_target_index(p.as_slice(),args.as_slice());
    proof { if let Some(i)=result { prefix_spec_unique(args@,i as int,1); } else { assert(prefix_spec(args@,1)); assert(false); } }
    assert(result == Some(1usize));
    assert(result.is_none());
}
}
