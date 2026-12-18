const MAX_CASES: usize = 4096;
const MAX_ROSTER_CASE_BYTES: usize = 512;

pub(super) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= MAX_ROSTER_CASE_BYTES
        && name.split("::").all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}

pub(super) fn roster(bytes: &[u8]) -> Result<Vec<&str>, &'static str> {
    let report = std::str::from_utf8(bytes).map_err(|_| "invalid_framing")?;
    if report.is_empty() {
        return Err("empty");
    }
    if !report.ends_with('\n') || report.contains('\r') {
        return Err("invalid_framing");
    }
    let mut cases = Vec::new();
    for line in report.lines() {
        let name = line.strip_suffix(": test").ok_or("unsupported_row")?;
        if !valid_name(name) {
            return Err("invalid_name");
        }
        if cases.last().is_some_and(|previous| *previous >= name) {
            return Err("duplicate_or_unsorted");
        }
        if cases.len() == MAX_CASES {
            return Err("over_limit");
        }
        cases.push(name);
    }
    if cases.is_empty() {
        Err("empty")
    } else {
        Ok(cases)
    }
}

const MAX_ROSTER_FOR_SEARCH: usize = 512;
const MAX_SELECTORS: usize = 256;
const MAX_SELECTOR_BYTES: usize = 48 * 1024;
const MAX_EXPORT_NAME: usize = 160;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Terminal {
    Clean,
    Red,
    Hold(&'static str),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Search<'a> {
    pub(super) status: &'static str,
    pub(super) name: Option<&'a str>,
    pub(super) scopes: usize,
    pub(super) red_scopes: usize,
    pub(super) scope_bound: usize,
    pub(super) deepest_red: Option<(usize, usize)>,
}

impl Search<'_> {
    pub(super) fn withheld(status: &'static str) -> Self {
        Self {
            status,
            name: None,
            scopes: 0,
            red_scopes: 0,
            scope_bound: 0,
            deepest_red: None,
        }
    }
}

pub(super) fn selector_budget(cases: &[&str]) -> bool {
    !cases.is_empty()
        && cases.len() <= MAX_SELECTORS
        && cases
            .iter()
            .try_fold(0_usize, |sum, case| sum.checked_add(case.len() + 1))
            .is_some_and(|bytes| bytes <= MAX_SELECTOR_BYTES)
}

fn calculated_bound(cardinality: usize) -> Option<usize> {
    match cardinality {
        0 => None,
        n if n > MAX_ROSTER_FOR_SEARCH => None,
        1 => Some(2),
        n => Some((n - 1).ilog2() as usize * 2 + 3),
    }
}

struct Tracker {
    scopes: usize,
    red_scopes: usize,
    scope_bound: usize,
    deepest_red: Option<(usize, usize)>,
}

impl Tracker {
    fn probe(
        &mut self,
        start: usize,
        cases: &[&str],
        run: &mut impl FnMut(usize, &[&str]) -> Terminal,
    ) -> Terminal {
        if !selector_budget(cases) {
            return Terminal::Hold("selector_bound");
        }
        if self.scopes >= self.scope_bound {
            return Terminal::Hold("probe_budget");
        }
        self.scopes += 1;
        let result = run(self.scopes, cases);
        if result == Terminal::Red {
            self.red_scopes += 1;
            if self
                .deepest_red
                .is_none_or(|(left, right)| right - left >= cases.len())
            {
                self.deepest_red = Some((start, start + cases.len()));
            }
        }
        result
    }

    fn conclude<'a>(&self, status: &'static str, name: Option<&'a str>) -> Search<'a> {
        Search {
            status,
            name,
            scopes: self.scopes,
            red_scopes: self.red_scopes,
            scope_bound: self.scope_bound,
            deepest_red: self.deepest_red,
        }
    }
}

pub(super) fn narrow<'a>(
    roster: &[&'a str],
    run: impl FnMut(usize, &[&str]) -> Terminal,
) -> Search<'a> {
    if roster.is_empty() {
        return Search::withheld("roster_unavailable");
    }
    let Some(scope_bound) = calculated_bound(roster.len()) else {
        return Search::withheld("selector_bound");
    };
    search_bound(roster, scope_bound, run)
}

fn search_bound<'a>(
    roster: &[&'a str],
    scope_bound: usize,
    mut run: impl FnMut(usize, &[&str]) -> Terminal,
) -> Search<'a> {
    let mut tracker = Tracker {
        scopes: 0,
        red_scopes: 0,
        scope_bound,
        deepest_red: None,
    };
    let mut candidates = roster;
    let mut start = 0;
    let mut red_parent = false;
    loop {
        let name = match candidates {
            [] => break tracker.conclude("roster_unavailable", None),
            [one] => *one,
            many => {
                let (left, right) = many.split_at(many.len() / 2);
                let chosen = match tracker.probe(start, left, &mut run) {
                    Terminal::Red => Some(left),
                    Terminal::Clean => match tracker.probe(start + left.len(), right, &mut run) {
                        Terminal::Red => {
                            start += left.len();
                            Some(right)
                        }
                        Terminal::Clean => None,
                        Terminal::Hold(status) => break tracker.conclude(status, None),
                    },
                    Terminal::Hold(status) => break tracker.conclude(status, None),
                };
                let Some(chosen) = chosen else {
                    let status = if red_parent {
                        "red_scope_nonreproduced"
                    } else {
                        "subsets_nonreproduced"
                    };
                    break tracker.conclude(status, None);
                };
                red_parent = true;
                candidates = chosen;
                continue;
            }
        };
        if name.len() > MAX_EXPORT_NAME {
            break tracker.conclude("case_export_bound", None);
        }
        let repeat = if red_parent { 1 } else { 2 };
        let mut final_status = Terminal::Red;
        for _ in 0..repeat {
            final_status = tracker.probe(start, candidates, &mut run);
            if final_status != Terminal::Red {
                break;
            }
        }
        break match final_status {
            Terminal::Red => tracker.conclude("exact_case_process_failed", Some(name)),
            Terminal::Clean => tracker.conclude("one_case_nonreproduced", None),
            Terminal::Hold(status) => tracker.conclude(status, None),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_independently_red_twice_can_be_reported() {
        let mut visited = vec![];
        let result = narrow(&["a", "b", "c", "d"], |_, subset| {
            visited.push(subset.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
            if subset.contains(&"d") {
                Terminal::Red
            } else {
                Terminal::Clean
            }
        });
        assert_eq!(result.name, Some("d"));
        assert_eq!(result.scopes, 5);
        assert_eq!(
            visited
                .iter()
                .filter(|subset| subset.as_slice() == ["d"])
                .count(),
            2
        );
    }

    #[test]
    fn all_clean_and_order_or_process_scope_dependence_are_distinct() {
        assert_eq!(
            narrow(&["a", "b"], |_, _| Terminal::Clean).status,
            "subsets_nonreproduced"
        );
        let result = narrow(&["a", "b", "c", "d"], |_, subset| {
            if subset == ["a", "b"] {
                Terminal::Red
            } else {
                Terminal::Clean
            }
        });
        assert_eq!(result.status, "red_scope_nonreproduced");
        assert_eq!(result.name, None);
        let result = narrow(&["a", "b"], |step, _| {
            if step == 1 {
                Terminal::Red
            } else {
                Terminal::Clean
            }
        });
        assert_eq!(result.status, "one_case_nonreproduced");
        assert_eq!(result.name, None);
    }

    #[test]
    fn known_14_cap_and_19_probe_worst_case_retain_deterministic_ordinals() {
        let named = (0..512).map(|n| format!("case_{n:04}")).collect::<Vec<_>>();
        let roster = named.iter().map(String::as_str).collect::<Vec<_>>();
        assert_eq!(calculated_bound(roster.len()), Some(19));
        let actual = |_step: usize, selected: &[&str]| {
            if selected.contains(&"case_0511") {
                Terminal::Red
            } else {
                Terminal::Clean
            }
        };
        let old = search_bound(&roster, 14, actual);
        assert_eq!(old.status, "probe_budget");
        assert_eq!(
            (old.scopes, old.red_scopes, old.deepest_red),
            (14, 7, Some((508, 512)))
        );
        assert_eq!(old.name, None);
        let complete = narrow(&roster, actual);
        assert_eq!(complete.name, Some("case_0511"));
        assert_eq!(
            (complete.scopes, complete.red_scopes, complete.deepest_red),
            (19, 10, Some((511, 512)))
        );
        for (index, name) in roster.iter().enumerate() {
            let visited = narrow(&roster, |_, scope| {
                if scope.contains(name) {
                    Terminal::Red
                } else {
                    Terminal::Clean
                }
            });
            assert_eq!(visited.name, Some(*name));
            assert_eq!(visited.deepest_red, Some((index, index + 1)));
            assert!(visited.scopes <= visited.scope_bound);
        }
        let mut beyond = roster.clone();
        beyond.push("case_0512");
        assert_eq!(
            narrow(&beyond, |_, _| panic!("over-limit roster started")).status,
            "selector_bound"
        );
    }

    #[test]
    fn terminal_holds_and_selector_caps_are_fail_closed() {
        let result = narrow(&["a", "b"], |_, _| Terminal::Hold("selection_mismatch"));
        assert_eq!(result.status, "selection_mismatch");
        assert_eq!(result.name, None);
        let giant = "x".repeat(512);
        assert!(!selector_budget(&vec![giant.as_str(); 128]));
        assert!(!selector_budget(&vec!["tiny"; 257]));
        assert!(!selector_budget(&[]));
    }
}
