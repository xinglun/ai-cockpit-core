use vstd::prelude::*;

#[path = "../../src/governance/work_item_intake_rule.rs"]
mod rule;

verus! {
    fn classify_only_exact_typed_repository_or_proved_capability(
        typed: bool,
        repository_work: bool,
        facts_known: bool,
        mapping_exists: bool,
        excluded: bool,
        unproven: bool,
    ) -> (decision: u8)
        ensures
            !typed ==> decision == 0,
            typed && repository_work ==> decision == 1,
            typed && !repository_work && !facts_known ==> decision == 3,
            typed && !repository_work && facts_known && (!mapping_exists || excluded) ==> decision == 2,
            typed && !repository_work && facts_known && mapping_exists && !excluded && unproven ==> decision == 3,
            decision == 1 <==> typed && (repository_work || (facts_known && mapping_exists && !excluded && !unproven)),
    {
        work_item_intake_admission!(typed, repository_work, facts_known, mapping_exists, excluded, unproven)
    }

    #[cfg(cockpit_verus_negative)]
    fn untyped_or_unproved_intake_cannot_be_reported_as_admitted() {
        let untyped = classify_only_exact_typed_repository_or_proved_capability(false, true, true, true, false, false);
        let unknown = classify_only_exact_typed_repository_or_proved_capability(true, false, false, true, false, false);
        let unsupported = classify_only_exact_typed_repository_or_proved_capability(true, false, true, false, false, false);
        proof { assert(untyped == 1 || unknown == 1 || unsupported == 1); }
    }
}

fn main() {}
