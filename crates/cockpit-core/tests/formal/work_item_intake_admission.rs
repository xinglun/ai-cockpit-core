use vstd::prelude::*;

#[path = "../../src/governance/work_item_intake_rule.rs"]
mod rule;

verus! {
    spec fn contains_exact(items: Seq<&str>, id: &str) -> bool {
        exists |i: int| 0 <= i < items.len() && items[i]@ == id@
    }
    spec fn exact_optional(value: Option<&str>, expected: &str) -> bool {
        value.is_some() && value.unwrap()@ == expected@
    }

    enum WorkItemDeliverable<'a> { RepositoryWork, ProjectOperation(&'a str) }

    fn intake_contains_id(items: &[&str], id: &str) -> (found: bool)
        ensures found <==> contains_exact(items@, id),
    {
        let mut index = 0;
        while index < items.len()
            invariant
                0 <= index <= items.len(),
                forall |i: int| 0 <= i < index ==> items@[i]@ != id@,
            decreases items.len() - index,
        {
            if items[index] == id {
                proof { assert(items@[index as int]@ == id@); assert(contains_exact(items@, id)); }
                return true;
            }
            index += 1;
        }
        false
    }

    fn classify_only_exact_typed_repository_or_proved_capability(
        deliverable: Option<&WorkItemDeliverable<'_>>,
        mapping: Option<Option<&[&str]>>,
        capabilities: &[&str],
        non_capabilities: &[&str],
    ) -> (decision: u8)
        ensures decision == match deliverable {
            None => 0u8,
            Some(WorkItemDeliverable::RepositoryWork) => 1u8,
            Some(WorkItemDeliverable::ProjectOperation(operation)) => match mapping {
                None => 3u8,
                Some(None) => 2u8,
                Some(Some(required)) => if contains_exact(non_capabilities@, *operation)
                    || (exists |i: int| 0 <= i < required@.len() && contains_exact(non_capabilities@, required@[i]))
                {
                    2
                } else if required@.len() == 0
                    || (exists |i: int| 0 <= i < required@.len() && !contains_exact(capabilities@, required@[i]))
                {
                    3
                } else {
                    1
                },
            },
        },
    {
        let facts = match (deliverable, mapping) {
            (Some(WorkItemDeliverable::ProjectOperation(operation)), Some(required)) => Some(match required {
                None => work_item_intake_admission!(capability_unmapped),
                Some(required) => {
                    let mut current = work_item_intake_admission!(
                        capability_initial_model, *operation, required, non_capabilities, intake_contains_id
                    );
                    let mut index = 0;
                    while index < required.len()
                        invariant
                            0 <= index <= required.len(),
                            current.0,
                            current.1 <==> contains_exact(non_capabilities@, *operation)
                                || (exists |i: int| 0 <= i < index && contains_exact(non_capabilities@, required@[i])),
                            current.2 <==> required@.len() == 0
                                || (exists |i: int| 0 <= i < index && !contains_exact(capabilities@, required@[i])),
                        decreases required.len() - index,
                    {
                        current = work_item_intake_admission!(
                            capability_step_model, current, required[index], capabilities,
                            non_capabilities, intake_contains_id
                        );
                        index += 1;
                    }
                    current
                },
            }),
            _ => None,
        };
        work_item_intake_admission!(
            typed, deliverable, facts, WorkItemDeliverable::RepositoryWork, WorkItemDeliverable::ProjectOperation(_)
        )
    }

    fn admitted_project_requires_exact_current_declaration_and_mapping_key(
        operation: &str,
        canonical_declaration_root: &str,
        canonical_snapshot_root: &str,
        repository: Option<&str>,
        snapshot: Option<&str>,
        expected_repository: &str,
        expected_snapshot: &str,
        mapping: Option<(&str, &[&str])>,
        capabilities: &[&str],
        non_capabilities: &[&str],
    ) -> (decision: u8)
        ensures
            decision == 1 ==> canonical_declaration_root@ == canonical_snapshot_root@
                && exact_optional(repository, expected_repository)
                && exact_optional(snapshot, expected_snapshot)
                && mapping.is_some() && mapping.unwrap().0@ == operation@
                && mapping.unwrap().1@.len() > 0
                && !contains_exact(non_capabilities@, operation)
                && (forall |i: int| 0 <= i < mapping.unwrap().1@.len()
                    ==> contains_exact(capabilities@, mapping.unwrap().1@[i])
                        && !contains_exact(non_capabilities@, mapping.unwrap().1@[i])),
    {
        let bound = work_item_intake_admission!(root_binding, canonical_declaration_root, canonical_snapshot_root)
            && work_item_intake_admission!(
            declaration_binding, repository, snapshot, expected_repository, expected_snapshot
        );
        let required = if bound {
            match mapping {
                Some((key, required)) if work_item_intake_admission!(mapping_key, operation, key) => Some(Some(required)),
                Some(_) => None,
                None => Some(None),
            }
        } else {
            None
        };
        classify_only_exact_typed_repository_or_proved_capability(
            Some(&WorkItemDeliverable::ProjectOperation(operation)), required, capabilities, non_capabilities
        )
    }

    #[cfg(cockpit_verus_negative)]
    fn untyped_or_unproved_intake_cannot_be_reported_as_admitted() {
        let operation = WorkItemDeliverable::ProjectOperation("op.approved");
        let untyped = classify_only_exact_typed_repository_or_proved_capability(None, None, &[], &[]);
        let unknown = classify_only_exact_typed_repository_or_proved_capability(Some(&operation), None, &[], &[]);
        let unsupported = classify_only_exact_typed_repository_or_proved_capability(Some(&operation), Some(None), &[], &[]);
        proof { assert(untyped == 1 || unknown == 1 || unsupported == 1); }
    }
}

fn main() {}
