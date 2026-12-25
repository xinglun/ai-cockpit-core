#[path = "../../src/version_consistency/candidate_version_rule.rs"]
mod rule;
use rule::{candidate_lock_fields, candidate_lock_nonempty_field, candidate_lock_package_stale, candidate_lock_scan, candidate_manifest_version};
use vstd::prelude::*;

verus! {
    spec fn exact_bytes(left: Seq<u8>, right: Seq<u8>) -> bool { left == right }
    spec fn byte_count(value: Seq<u8>, minimum: usize) -> bool { value.len() >= minimum }
    spec fn byte_at(value: Seq<u8>, index: usize) -> u8 { value[index as int] }

    proof fn candidate_manifest_preserves_exact_nonempty_version(
        observed: Option<Seq<u8>>, wanted: Seq<u8>,
    ) -> (selected: Option<(Seq<u8>, bool)>)
        ensures selected == match observed {
            Some(version) => if version.len() == 0 { None } else { Some((version, version == wanted)) },
            None => None,
        },
    {
        let empty = Seq::<u8>::empty();
        if let Some(version) = observed {
            if version.len() == 0 {
                assert(version =~= empty);
            }
        }
        candidate_manifest_version!(observed, wanted, empty, exact_bytes)
    }

    proof fn candidate_lock_staleness_requires_exact_workspace_prefix_and_version_mismatch(
        name: Seq<u8>, version: Seq<u8>, wanted: Seq<u8>,
    ) -> (stale: bool)
        ensures stale == (
            name.len() >= 8 && name.take(8) =~= seq![99u8, 111u8, 99u8, 107u8, 112u8, 105u8, 116u8, 45u8]
                && version != wanted
        ),
    {
        let stale = candidate_lock_package_stale!(name, version, wanted, exact_bytes, byte_count, byte_at);
        if name.len() >= 8 {
            let prefix = seq![99u8, 111u8, 99u8, 107u8, 112u8, 105u8, 116u8, 45u8];
            assert forall|i: int| 0 <= i < 8 implies name.take(8)[i] == name[i] by {};
            if stale {
                assert forall|i: int| 0 <= i < 8 implies name.take(8)[i] == prefix[i] by {
                    assert(i == 0 || i == 1 || i == 2 || i == 3 || i == 4 || i == 5 || i == 6 || i == 7);
                };
                assert(name.take(8) =~= prefix);
            }
        }
        stale
    }


    struct Package<'a> { name: Option<&'a [u8]>, version: Option<&'a [u8]> }

    spec fn valid_field(field: Option<&[u8]>) -> bool {
        field.is_some() && field->0@.len() > 0
    }

    spec fn well_formed(package: Package) -> bool {
        valid_field(package.name) && valid_field(package.version)
    }

    spec fn selected(package: Package, wanted: Seq<u8>) -> bool {
        well_formed(package)
            && package.name->0@.len() >= 8
            && package.name->0@.take(8) =~= seq![99u8, 111u8, 99u8, 107u8, 112u8, 105u8, 116u8, 45u8]
            && package.version->0@ != wanted
    }

    fn bytes_empty(value: &[u8]) -> (empty: bool)
        ensures empty == (value@.len() == 0),
    { value.len() == 0 }

    fn read_package<'a>(packages: &[Package<'a>], index: usize)
        -> (out: Result<(&'a [u8], &'a [u8]), (usize, bool)>)
        requires index < packages.len(),
        ensures
            match out {
                Ok((name, version)) => well_formed(packages@[index as int])
                    && packages@[index as int].name == Some(name)
                    && packages@[index as int].version == Some(version),
                Err((i, name_error)) => i == index && !well_formed(packages@[index as int])
                    && name_error == !valid_field(packages@[index as int].name),
            },
    {
        let package = &packages[index];
        candidate_lock_fields!(
            candidate_lock_nonempty_field!(package.name, bytes_empty, (index, true)),
            candidate_lock_nonempty_field!(package.version, bytes_empty, (index, false))
        )
    }

    fn equal_bytes(left: &[u8], right: &[u8]) -> (same: bool)
        ensures same == (left@ == right@),
    {
        if left.len() != right.len() { return false; }
        let mut index = 0;
        while index < left.len()
            invariant index <= left.len(), left.len() == right.len(),
                forall|i:int| 0<=i<index ==> left@[i] == right@[i],
            decreases left.len()-index,
        {
            if left[index] != right[index] { return false; }
            index += 1;
        }
        proof { assert(left@ =~= right@); }
        true
    }

    fn executable_byte_count(value: &[u8], minimum: usize) -> (result: bool)
        ensures result == (value@.len() >= minimum)
    { value.len() >= minimum }

    fn executable_byte_at(value: &[u8], index: usize) -> (result: u8)
        requires index < value.len()
        ensures result == value@[index as int]
    { value[index] }

    fn select(name: &[u8], version: &[u8], wanted: &[u8]) -> (stale: bool)
        ensures stale == (name@.len() >= 8
            && name@.take(8) =~= seq![99u8, 111u8, 99u8, 107u8, 112u8, 105u8, 116u8, 45u8]
            && version@ != wanted@),
    {
        let stale = candidate_lock_package_stale!(
            name, version, wanted, equal_bytes,
            executable_byte_count, executable_byte_at
        );
        proof {
            if name@.len() >= 8 {
                let prefix = seq![99u8, 111u8, 99u8, 107u8, 112u8, 105u8, 116u8, 45u8];
                assert forall|i:int| 0<=i<8 implies name@.take(8)[i]==name@[i] by {};
                if stale {
                    assert forall|i:int| 0<=i<8 implies name@.take(8)[i]==prefix[i] by {
                        assert(i==0 || i==1 || i==2 || i==3 || i==4 || i==5 || i==6 || i==7);
                    };
                    assert(name@.take(8) =~= prefix);
                }
            }
        }
        stale
    }

    fn insert<'a>(stale: &mut Vec<&'a [u8]>, name: &'a [u8])
        ensures final(stale)@ == old(stale)@.push(name),
    { stale.push(name); }

    spec fn stale_prefix<'a>(packages: Seq<Package<'a>>, wanted: Seq<u8>, prefix: nat) -> Seq<&'a [u8]>
        decreases prefix,
    {
        if prefix == 0 { Seq::empty() }
        else {
            let previous = stale_prefix(packages, wanted, (prefix - 1) as nat);
            let package = packages[prefix as int - 1];
            if selected(package, wanted) { previous.push(package.name->0) } else { previous }
        }
    }

    spec fn occurrence_member<'a>(names: Seq<&'a [u8]>, name: Seq<u8>) -> bool {
        exists |i: int| 0 <= i < names.len() && #[trigger] names[i]@ == name
    }

    spec fn selected_package_member<'a>(packages: Seq<Package<'a>>, wanted: Seq<u8>,
        prefix: nat, name: Seq<u8>) -> bool
    {
        exists |i: int| 0 <= i < prefix && #[trigger] selected(packages[i], wanted)
            && packages[i].name->0@ == name
    }

    proof fn occurrence_push_membership<'a>(names: Seq<&'a [u8]>, last: &'a [u8], name: Seq<u8>)
        ensures occurrence_member(names.push(last), name) <==>
            occurrence_member(names, name) || last@ == name,
    {
        let extended = names.push(last);
        if occurrence_member(extended, name) {
            let i = choose |i: int| 0 <= i < extended.len() && #[trigger] extended[i]@ == name;
            if i < names.len() {
                assert(extended[i] == names[i]);
                assert(occurrence_member(names, name));
            } else {
                assert(i == names.len());
                assert(last@ == name);
            }
        }
        if occurrence_member(names, name) {
            let i = choose |i: int| 0 <= i < names.len() && #[trigger] names[i]@ == name;
            assert(extended[i]@ == name);
            assert(occurrence_member(extended, name));
        }
        if last@ == name {
            assert(extended[names.len() as int]@ == name);
            assert(occurrence_member(extended, name));
        }
    }

    proof fn stale_prefix_membership<'a>(packages: Seq<Package<'a>>, wanted: Seq<u8>,
        prefix: nat, name: Seq<u8>)
        requires prefix <= packages.len(),
        ensures occurrence_member(stale_prefix(packages, wanted, prefix), name)
            <==> selected_package_member(packages, wanted, prefix, name),
        decreases prefix,
    {
        if prefix > 0 {
            let k = (prefix - 1) as nat;
            let package = packages[k as int];
            stale_prefix_membership(packages, wanted, k, name);
            if selected(package, wanted) {
                occurrence_push_membership(stale_prefix(packages, wanted, k), package.name->0, name);
            }
            if selected_package_member(packages, wanted, prefix, name) {
                let i = choose |i: int| 0 <= i < prefix && #[trigger] selected(packages[i], wanted)
                    && packages[i].name->0@ == name;
                if i < k {
                    assert(selected_package_member(packages, wanted, k, name));
                } else {
                    assert(i == k);
                    assert(selected(package, wanted) && package.name->0@ == name);
                }
            }
            if selected_package_member(packages, wanted, k, name) {
                let i = choose |i: int| 0 <= i < k && #[trigger] selected(packages[i], wanted)
                    && packages[i].name->0@ == name;
                assert(0 <= i < prefix && selected(packages[i], wanted) && packages[i].name->0@ == name);
                assert(selected_package_member(packages, wanted, prefix, name));
            }
            if selected(package, wanted) && package.name->0@ == name {
                assert(0 <= k < prefix);
                assert(selected_package_member(packages, wanted, prefix, name));
            }
        }
    }

    fn collect_stale_lock_packages<'a>(packages: &[Package<'a>], wanted: &[u8])
        -> (result: Result<Vec<&'a [u8]>, (usize, bool)>)
        ensures
            match result {
                Ok(stale) => (forall|i:int| 0<=i<packages@.len() ==> well_formed(packages@[i]))
                    && stale@ == stale_prefix(packages@, wanted@, packages@.len())
                    && (forall |name: Seq<u8>| #[trigger] occurrence_member(stale@, name)
                        <==> selected_package_member(packages@, wanted@, packages@.len(), name)),
                Err((index,name_error)) => index < packages@.len()
                    && !well_formed(packages@[index as int])
                    && name_error == !valid_field(packages@[index as int].name)
                    && (forall|i:int| 0<=i<index ==> well_formed(packages@[i])),
            },
    {
        let mut stale = Vec::<&'a [u8]>::new();
        let result = candidate_lock_scan!(verus_exec_expr, packages, wanted, index, stale,
            read_package, select, insert, [
                invariant index <= packages.len(),
                    forall|i:int| 0<=i<index ==> well_formed(packages@[i]),
                    stale@ == stale_prefix(packages@, wanted@, index as nat),
                decreases packages.len()-index
            ]);
        proof {
            if result.is_ok() {
                assert forall |name: Seq<u8>| #[trigger] occurrence_member(result->Ok_0@, name)
                    <==> selected_package_member(packages@, wanted@, packages@.len(), name) by {
                    stale_prefix_membership(packages@, wanted@, packages@.len(), name);
                }
            }
        }
        result
    }

    fn aggregate_retains_later_stale_and_duplicate_names() {
        let core = [99u8, 111, 99, 107, 112, 105, 116, 45, 99];
        let git = [99u8, 111, 99, 107, 112, 105, 116, 45, 103];
        let other = [99u8, 111, 99, 107, 112, 105, 116, 88, 103];
        let wanted = [50u8];
        let old = [49u8];
        let older = [48u8];
        let healthy = Package { name: Some(&core), version: Some(&wanted) };
        let stale = Package { name: Some(&git), version: Some(&old) };
        let duplicate = Package { name: Some(&git), version: Some(&older) };
        let similar = Package { name: Some(&other), version: Some(&older) };
        let pkgs = [healthy, stale, duplicate, similar];
        let result = collect_stale_lock_packages(&pkgs, &wanted);
        proof {
            let prefix = seq![99u8, 111u8, 99u8, 107u8, 112u8, 105u8, 116u8, 45u8];
            assert(pkgs@[1].name->0@.take(8) =~= prefix);
            assert(pkgs@[2].name->0@.take(8) =~= prefix);
            assert(pkgs@[3].name->0@[7] == 88u8);
            assert(pkgs@[3].name->0@.take(8)[7] == 88u8);
            assert(pkgs@[3].name->0@.take(8) != prefix);
            assert(!selected(pkgs@[0], wanted@));
            assert(selected(pkgs@[1], wanted@));
            assert(selected(pkgs@[2], wanted@));
            assert(!selected(pkgs@[3], wanted@));
            reveal_with_fuel(stale_prefix, 6);
            assert(result.is_ok());
            assert(result->Ok_0@.len() == 2);
            assert(result->Ok_0@[0]@ == git@);
            assert(result->Ok_0@[1]@ == git@);
        }
    }

    fn aggregate_rejects_malformed_later_package() {
        let healthy = Package { name: Some(b"other"), version: Some(b"2") };
        let missing = Package { name: Some(b"other"), version: None };
        let pkgs = [healthy, missing];
        let result = collect_stale_lock_packages(&pkgs, b"2");
        assert(result == Err((1usize, false)));
    }

    #[cfg(cockpit_verus_negative_lock_aggregate_omitted)]
    fn later_stale_workspace_package_can_be_omitted() {
        let core = [99u8, 111, 99, 107, 112, 105, 116, 45, 99, 111, 114, 101];
        let git = [99u8, 111, 99, 107, 112, 105, 116, 45, 103, 105, 116];
        let wanted = [50u8];
        let old = [49u8];
        let healthy = Package { name: Some(&core), version: Some(&wanted) };
        let stale = Package { name: Some(&git), version: Some(&old) };
        let pkgs = [healthy, stale];
        let result = collect_stale_lock_packages(&pkgs, &wanted);
        proof {
            let prefix = seq![99u8, 111, 99, 107, 112, 105, 116, 45];
            assert(pkgs@[1].name->0@.take(8) =~= prefix);
            assert(!selected(pkgs@[0], wanted@));
            assert(selected(pkgs@[1], wanted@));
            assert(selected_package_member(pkgs@, wanted@, pkgs@.len(), git@));
            reveal_with_fuel(stale_prefix, 4);
            assert(result.is_ok() && result->Ok_0@.len() == 1
                && occurrence_member(result->Ok_0@, git@));
        }
        assert(result.is_ok() && result->Ok_0@.len() == 0);
    }

    #[cfg(cockpit_verus_negative_lock_aggregate_invalid)]
    fn malformed_later_package_can_be_ignored() {
        let healthy = Package { name: Some(b"other"), version: Some(b"2") };
        let missing = Package { name: Some(b"other"), version: None };
        let pkgs = [healthy, missing];
        let result = collect_stale_lock_packages(&pkgs, b"2");
        assert(result.is_ok());
    }

    #[cfg(cockpit_verus_negative)]
    proof fn stale_manifest_cannot_match_target_tag() {
        let observed = Some(seq![49u8, 46u8, 50u8, 46u8, 50u8]);
        let wanted = seq![49u8, 46u8, 50u8, 46u8, 51u8];
        let admitted = candidate_manifest_preserves_exact_nonempty_version(observed, wanted) == Some((wanted, true));
        assert(admitted);
    }

    #[cfg(cockpit_verus_negative_lock_version)]
    proof fn stale_workspace_lock_package_cannot_match_target_tag() {
        let name = seq![99u8, 111u8, 99u8, 107u8, 112u8, 105u8, 116u8, 45u8, 103u8, 105u8, 116u8];
        let observed = seq![49u8, 46u8, 50u8, 46u8, 50u8];
        let wanted = seq![49u8, 46u8, 50u8, 46u8, 51u8];
        let admitted = !candidate_lock_staleness_requires_exact_workspace_prefix_and_version_mismatch(name, observed, wanted);
        assert(admitted);
    }
}

fn main() {}
