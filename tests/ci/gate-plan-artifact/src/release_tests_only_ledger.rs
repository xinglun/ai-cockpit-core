use std::collections::BTreeSet;

#[derive(Debug)]
pub(crate) enum Row<T> {
    Observed(T),
    NotRun(&'static str),
    Failed(&'static str),
}

#[derive(Debug)]
pub(crate) struct Ledger<T> {
    expected: Vec<String>,
    rows: Vec<(String, Row<T>)>,
}

impl<T> Ledger<T> {
    pub(crate) fn new(expected: impl IntoIterator<Item = String>) -> Result<Self, &'static str> {
        let expected: Vec<_> = expected.into_iter().collect();
        let unique = expected.iter().collect::<BTreeSet<_>>();
        if expected.is_empty()
            || unique.len() != expected.len()
            || unique.iter().any(|id| id.is_empty())
        {
            return Err("tests-only required schedule is empty or ambiguous");
        }
        Ok(Self {
            expected,
            rows: Vec::new(),
        })
    }

    pub(crate) fn record(&mut self, id: &str, row: Row<T>) -> Result<(), &'static str> {
        if self.expected.get(self.rows.len()).map(String::as_str) != Some(id) {
            return Err("tests-only stage is unknown, duplicated, or out of order");
        }
        self.rows.push((id.to_owned(), row));
        Ok(())
    }

    pub(crate) fn all_observed(&self) -> bool {
        self.rows.len() == self.expected.len()
            && self
                .rows
                .iter()
                .all(|(_, row)| matches!(row, Row::Observed(_)))
    }

    pub(crate) fn into_rows(self) -> Vec<(String, Row<T>)> {
        self.rows
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn tests_only_ledger_cannot_turn_selection_or_partial_failure_into_terminal_success() {
        use super::*;

        let mut ledger =
            Ledger::<u32>::new(["registered-a".to_owned(), "registered-b".to_owned()]).unwrap();
        assert!(ledger.record("registered-b", Row::Observed(2)).is_err());
        assert!(ledger.record("unknown", Row::Observed(3)).is_err());
        assert!(ledger.record("registered-a", Row::Observed(1)).is_ok());
        assert!(ledger.record("registered-a", Row::Observed(1)).is_err());
        assert!(!ledger.all_observed());
        assert!(
            ledger
                .record("registered-b", Row::NotRun("no-authority"))
                .is_ok()
        );
        assert!(!ledger.all_observed());

        let mut exact =
            Ledger::<u32>::new(["registered-a".to_owned(), "registered-b".to_owned()]).unwrap();
        exact.record("registered-a", Row::Observed(1)).unwrap();
        exact.record("registered-b", Row::Observed(2)).unwrap();
        assert!(exact.all_observed());
        assert!(Ledger::<u32>::new(Vec::<String>::new()).is_err());
        assert!(Ledger::<u32>::new(["duplicate".into(), "duplicate".into()]).is_err());
    }
}
