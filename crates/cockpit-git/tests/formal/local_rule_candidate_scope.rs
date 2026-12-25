#[path = "../../src/local_candidate/scope_rule.rs"]
mod scope_rule;
use scope_rule::{
    candidate_source_path_allowed, candidate_source_path_allowed_typed, configured_rule_path_bytes,
    exact_configured_rule_path, managed_ai_path,
};
use vstd::prelude::*;

verus! {
enum CandidateBoundary { OrdinaryMaterial, ConfiguredProjectRule }

fn local_rule_custody_cannot_expand_ordinary_material_or_rule_scope(
    boundary: CandidateBoundary, path: &[u8],
) -> (admitted: bool)
    ensures
        admitted <==> if boundary == CandidateBoundary::ConfiguredProjectRule {
            path@ =~= seq![46u8,97u8,105u8,47u8,103u8,111u8,118u8,101u8,114u8,110u8,97u8,110u8,99u8,101u8,47u8,114u8,117u8,108u8,101u8,115u8,46u8,116u8,111u8,109u8,108u8]
        } else {
            !(path@.len() >= 3 && path@[0] == b'.' && path@[1] == b'a' && path@[2] == b'i'
                && (path@.len() == 3 || path@[3] == b'/'))
        },
{
    let expected = configured_rule_path_bytes!();
    let admitted = candidate_source_path_allowed_typed!(boundary, path);
    proof {
        assert(expected@ =~= seq![46u8,97u8,105u8,47u8,103u8,111u8,118u8,101u8,114u8,110u8,97u8,110u8,99u8,101u8,47u8,114u8,117u8,108u8,101u8,115u8,46u8,116u8,111u8,109u8,108u8]);
        if boundary == CandidateBoundary::ConfiguredProjectRule && admitted {
            assert(path@.len() == expected@.len());
            assert forall|i: int| 0 <= i < 25 implies path@[i] == expected@[i] by {
                assert(i == 0 || i == 1 || i == 2 || i == 3 || i == 4 || i == 5 || i == 6 || i == 7 || i == 8 || i == 9 || i == 10 || i == 11 || i == 12 || i == 13 || i == 14 || i == 15 || i == 16 || i == 17 || i == 18 || i == 19 || i == 20 || i == 21 || i == 22 || i == 23 || i == 24);
            }
            assert(path@ =~= expected@);
        }
    }
    admitted
}

#[cfg(cockpit_verus_negative)]
fn ordinary_material_may_freeze_the_project_rule() {
    let admitted = local_rule_custody_cannot_expand_ordinary_material_or_rule_scope(
        CandidateBoundary::OrdinaryMaterial, configured_rule_path_bytes!()
    );
    proof { assert(admitted); }
}
}
