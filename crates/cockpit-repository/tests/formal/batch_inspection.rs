use vstd::prelude::*;

#[path = "../../src/task_authorization/batch_inspection_rule.rs"]
mod rule;

use rule::batch_inspection_route;

verus! {
    fn classify_batch_inspection(
        reserved: Result<(), u64>,
        prior: Option<u64>,
        exact_inspection: bool,
        prior_uncertain: bool,
    ) -> (result: Result<(bool, Option<u64>), u64>)
        ensures
            result == (match reserved {
                Err(code) => Err(code),
                Ok(()) => Ok((
                    prior.is_some() && !exact_inspection && prior_uncertain,
                    if exact_inspection { prior } else { None },
                )),
            }),
    {
        batch_inspection_route!(reserved, prior, _already_inspected => exact_inspection,
            _previously_recorded => prior_uncertain)
    }

    fn only_reserved_uncertainty_can_be_recorded() {
        let unreserved = classify_batch_inspection(Err(7), Some(13), false, true);
        let fresh = classify_batch_inspection(Ok(()), Some(13), false, true);
        let exact = classify_batch_inspection(Ok(()), Some(13), true, false);
        let conflict = classify_batch_inspection(Ok(()), Some(13), false, false);
        let missing = classify_batch_inspection(Ok(()), None, false, true);
        proof {
            assert(unreserved == Err(7));
            assert(fresh == Ok((true, None)));
            assert(exact == Ok((false, Some(13))));
            assert(conflict == Ok((false, None)) && missing == Ok((false, None)));
        }
    }

    #[cfg(cockpit_verus_negative)]
    fn conflicting_inspection_cannot_append() {
        let changed = classify_batch_inspection(Ok(()), Some(13), false, false);
        proof {
            assert(changed == Ok((true, None)));
        }
    }
}

fn main() {}
