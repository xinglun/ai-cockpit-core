pub(super) enum AcceptanceReference {
    Unknown,
    Duplicate,
    Current,
}

macro_rules! acceptance_reference_route {
    ($ids:expr, $seen:expr => $id:expr,
     $declared_ids:ident, $candidate:ident => $is_declared:expr,
     $prior:ident, $entry:ident => $insertion:expr) => {{
        let id = $id;
        let declared = {
            let $declared_ids = $ids;
            let $candidate = id;
            $is_declared
        };
        let state = $seen;
        if declared {
            let (first, updated) = {
                let $prior = state;
                let $entry = id;
                $insertion
            };
            (acceptance_reference_route!(true, first), updated)
        } else {
            (AcceptanceReference::Unknown, state)
        }
    }};
    ($ids:expr, $seen:expr => $id:expr) => {
        acceptance_reference_route!(
            $ids, $seen => $id,
            ids, candidate => ids.iter().any(|known| known == candidate),
            prior, entry => {
                let first = prior.insert(entry.to_string());
                (first, prior)
            }
        ).0
    };
    ($declared:expr, $first_reference:expr) => {
        if !$declared {
            AcceptanceReference::Unknown
        } else if !$first_reference {
            AcceptanceReference::Duplicate
        } else {
            AcceptanceReference::Current
        }
    };
}

pub(super) use acceptance_reference_route;

#[cfg(test)]
mod tests {
    use super::AcceptanceReference;
    use std::collections::BTreeSet;

    #[test]
    fn acceptance_reference_inserts_only_declared_id_and_reports_repeat() {
        let ids = vec![String::from("A-1"), String::from("A-2")];
        let mut seen = BTreeSet::new();
        assert!(matches!(
            super::acceptance_reference_route!(&ids, &mut seen => "missing"),
            AcceptanceReference::Unknown
        ));
        assert!(seen.is_empty());
        assert!(matches!(
            super::acceptance_reference_route!(&ids, &mut seen => "A-1"),
            AcceptanceReference::Current
        ));
        assert_eq!(seen, BTreeSet::from([String::from("A-1")]));
        assert!(matches!(
            super::acceptance_reference_route!(&ids, &mut seen => "A-1"),
            AcceptanceReference::Duplicate
        ));
        assert!(matches!(
            super::acceptance_reference_route!(&ids, &mut seen => ""),
            AcceptanceReference::Unknown
        ));
        assert!(matches!(
            super::acceptance_reference_route!(&ids, &mut seen => "missing"),
            AcceptanceReference::Unknown
        ));
        assert_eq!(seen, BTreeSet::from([String::from("A-1")]));
        assert!(matches!(
            super::acceptance_reference_route!(&ids, &mut seen => "A-2"),
            AcceptanceReference::Current
        ));
        assert_eq!(
            seen,
            BTreeSet::from([String::from("A-1"), String::from("A-2")])
        );
    }
}
