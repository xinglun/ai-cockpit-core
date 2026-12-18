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

pub(super) const MAX_SELECTIONS: usize = 14;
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
}

pub(super) fn selector_budget(cases: &[&str]) -> bool {
    !cases.is_empty()
        && cases.len() <= MAX_SELECTORS
        && cases
            .iter()
            .try_fold(0_usize, |sum, case| sum.checked_add(case.len() + 1))
            .is_some_and(|bytes| bytes <= MAX_SELECTOR_BYTES)
}

pub(super) fn narrow<'a>(
    roster: &[&'a str],
    mut run: impl FnMut(usize, &[&str]) -> Terminal,
) -> Search<'a> {
    let mut scopes = 0;
    let mut probe = |scopes: &mut usize, cases: &[&str]| {
        if !selector_budget(cases) {
            return Terminal::Hold("selector_bound");
        }
        if *scopes >= MAX_SELECTIONS {
            return Terminal::Hold("probe_budget");
        }
        *scopes += 1;
        run(*scopes, cases)
    };
    let mut candidates = roster;
    let mut red_parent = false;
    loop {
        let name = match candidates {
            [] => {
                break Search {
                    status: "roster_unavailable",
                    name: None,
                    scopes,
                };
            }
            [one] => *one,
            many => {
                let (left, right) = many.split_at(many.len() / 2);
                let chosen = match probe(&mut scopes, left) {
                    Terminal::Red => Some(left),
                    Terminal::Clean => match probe(&mut scopes, right) {
                        Terminal::Red => Some(right),
                        Terminal::Clean => None,
                        Terminal::Hold(status) => {
                            break Search {
                                status,
                                name: None,
                                scopes,
                            };
                        }
                    },
                    Terminal::Hold(status) => {
                        break Search {
                            status,
                            name: None,
                            scopes,
                        };
                    }
                };
                let Some(chosen) = chosen else {
                    let status = if red_parent {
                        "red_scope_nonreproduced"
                    } else {
                        "subsets_nonreproduced"
                    };
                    break Search {
                        status,
                        name: None,
                        scopes,
                    };
                };
                red_parent = true;
                candidates = chosen;
                continue;
            }
        };
        if name.len() > MAX_EXPORT_NAME {
            break Search {
                status: "case_export_bound",
                name: None,
                scopes,
            };
        }
        let repeat = if red_parent { 1 } else { 2 };
        let mut final_status = Terminal::Red;
        for _ in 0..repeat {
            final_status = probe(&mut scopes, candidates);
            if final_status != Terminal::Red {
                break;
            }
        }
        break match final_status {
            Terminal::Red => Search {
                status: "exact_case_process_failed",
                name: Some(name),
                scopes,
            },
            Terminal::Clean => Search {
                status: "one_case_nonreproduced",
                name: None,
                scopes,
            },
            Terminal::Hold(status) => Search {
                status,
                name: None,
                scopes,
            },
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
