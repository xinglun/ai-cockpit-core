use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct CargoTestSuite {
    declared: usize,
    verdicts: BTreeMap<String, Vec<TestVerdict>>,
    terminal: Option<TestSuiteTerminal>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum TestVerdict {
    Passed,
    Ignored,
    Failed,
    Measured,
}

struct TestSuiteTerminal {
    filtered: usize,
    passed: usize,
    failed: usize,
    ignored: usize,
    measured: usize,
}

fn libtest_suite_start(line: &str) -> Option<usize> {
    let (count, unit) = line.strip_prefix("running ")?.split_once(' ')?;
    let count = decimal_count(count)?;
    (unit == if count == 1 { "test" } else { "tests" }).then_some(count)
}

fn decimal_count(text: &str) -> Option<usize> {
    (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse::<usize>().ok())
        .flatten()
}

fn libtest_terminal(line: &str) -> Option<TestSuiteTerminal> {
    let terminal = libtest_terminal_counts(line.strip_prefix("test result: ok. ")?)?;
    (terminal.failed == 0).then_some(terminal)
}

fn libtest_terminal_counts(mut rest: &str) -> Option<TestSuiteTerminal> {
    let mut next_count = |suffix| {
        let (count, tail) = rest.split_once(suffix)?;
        rest = tail;
        decimal_count(count)
    };
    let passed = next_count(" passed; ")?;
    let failed = next_count(" failed; ")?;
    let ignored = next_count(" ignored; ")?;
    let measured = next_count(" measured; ")?;
    let filtered = next_count(" filtered out; finished in ")?;
    let (seconds, fraction) = rest.strip_suffix('s')?.split_once('.')?;
    decimal_count(seconds)?;
    decimal_count(fraction)?;
    Some(TestSuiteTerminal {
        filtered,
        passed,
        failed,
        ignored,
        measured,
    })
}

fn libtest_verdict(line: &str) -> Option<(&str, TestVerdict)> {
    let line = line.strip_prefix("test ")?;
    for (suffix, verdict) in [
        (" ... ok", TestVerdict::Passed),
        (" ... ignored", TestVerdict::Ignored),
        (" ... FAILED", TestVerdict::Failed),
    ] {
        if let Some(name) = line.strip_suffix(suffix).filter(|name| !name.is_empty()) {
            return Some((name, verdict));
        }
    }
    for (separator, verdict) in [
        (" ... ignored, ", TestVerdict::Ignored),
        (" ... bench: ", TestVerdict::Measured),
    ] {
        if let Some((name, _)) = line
            .rsplit_once(separator)
            .filter(|(name, _)| !name.is_empty())
        {
            return Some((name, verdict));
        }
    }
    None
}

pub fn cargo_test_suites(stdout: &str) -> (Vec<CargoTestSuite>, bool) {
    suites_with_terminal(stdout, libtest_terminal)
}

fn suites_with_terminal(
    stdout: &str,
    terminal: fn(&str) -> Option<TestSuiteTerminal>,
) -> (Vec<CargoTestSuite>, bool) {
    let mut suites = Vec::new();
    let mut current: Option<CargoTestSuite> = None;
    let mut malformed = false;
    for line in stdout.lines() {
        if let Some(declared) = libtest_suite_start(line) {
            if let Some(orphan) = current.take() {
                malformed |= orphan.terminal.is_none();
                suites.push(orphan);
            }
            current = Some(CargoTestSuite {
                declared,
                ..CargoTestSuite::default()
            });
            continue;
        }
        if line.starts_with("test result: ") {
            if let Some(mut suite) = current.take() {
                suite.terminal = terminal(line);
                malformed |= suite.terminal.is_none();
                suites.push(suite);
            } else {
                malformed = true;
            }
            continue;
        }
        if let Some((name, verdict)) = libtest_verdict(line) {
            let mut unbound = CargoTestSuite::default();
            let suite = current.as_mut().unwrap_or(&mut unbound);
            suite
                .verdicts
                .entry(name.to_owned())
                .or_default()
                .push(verdict);
            if current.is_none() {
                suites.push(unbound);
            }
        }
    }
    if let Some(orphan) = current {
        malformed = true;
        suites.push(orphan);
    }
    (suites, malformed)
}

fn complete_failed_suites(stdout: &str) -> Option<Vec<CargoTestSuite>> {
    const MAX_BYTES: usize = 64 * 1024;
    const MAX_LINES: usize = 1024;
    const MAX_LINE_BYTES: usize = 2048;
    const MAX_VERDICTS: usize = 256;
    if stdout.len() > MAX_BYTES {
        return None;
    }
    let mut verdicts = 0;
    for (index, line) in stdout.lines().enumerate() {
        if index >= MAX_LINES || line.len() > MAX_LINE_BYTES {
            return None;
        }
        if libtest_verdict(line).is_some() {
            verdicts += 1;
            if verdicts > MAX_VERDICTS {
                return None;
            }
        }
    }

    fn failure_terminal(line: &str) -> Option<TestSuiteTerminal> {
        let terminal = libtest_terminal_counts(line.strip_prefix("test result: FAILED. ")?)?;
        (terminal.failed > 0).then_some(terminal)
    }
    let (suites, malformed) = suites_with_terminal(stdout, |line| {
        libtest_terminal(line).or_else(|| failure_terminal(line))
    });
    if malformed
        || !stdout
            .lines()
            .rfind(|line| !line.trim().is_empty())
            .is_some_and(|line| failure_terminal(line).is_some())
    {
        return None;
    }
    let (last, earlier) = suites.split_last()?;
    let terminal = last.terminal.as_ref()?;
    let count = |status| {
        last.verdicts
            .values()
            .flatten()
            .filter(|verdict| **verdict == status)
            .count()
    };
    let consistent = earlier.iter().all(|suite| {
        suite_has_consistent_successful_terminal(suite)
            && suite
                .verdicts
                .values()
                .all(|observations| observations.len() == 1)
    }) && terminal.failed == count(TestVerdict::Failed)
        && terminal.passed == count(TestVerdict::Passed)
        && terminal.ignored == count(TestVerdict::Ignored)
        && terminal.measured == count(TestVerdict::Measured)
        && last
            .verdicts
            .values()
            .all(|observations| observations.len() == 1)
        && last.verdicts.len() == last.declared;
    consistent.then_some(suites)
}

pub fn single_reported_failed_suite(stdout: &str) -> bool {
    complete_failed_suites(stdout).is_some()
}

pub fn registered_failed_selectors(
    stdout: &str,
    expected: &BTreeSet<String>,
) -> Option<Vec<String>> {
    let suites = complete_failed_suites(stdout)?;
    let [suite] = suites.as_slice() else {
        return None;
    };
    if !suite.verdicts.keys().eq(expected.iter()) {
        return None;
    }
    Some(
        suite
            .verdicts
            .iter()
            .filter(|(_, verdicts)| verdicts.as_slice() == [TestVerdict::Failed])
            .map(|(name, _)| name.clone())
            .collect(),
    )
}

pub fn suite_has_consistent_successful_terminal(suite: &CargoTestSuite) -> bool {
    let Some(terminal) = suite.terminal.as_ref() else {
        return false;
    };
    let count = |status| {
        suite
            .verdicts
            .values()
            .flatten()
            .filter(|verdict| **verdict == status)
            .count()
    };
    terminal.passed == count(TestVerdict::Passed)
        && terminal.failed == count(TestVerdict::Failed)
        && terminal.ignored == count(TestVerdict::Ignored)
        && terminal.measured == count(TestVerdict::Measured)
        && terminal
            .passed
            .checked_add(terminal.ignored)
            .and_then(|total| total.checked_add(terminal.measured))
            == Some(suite.declared)
}

pub fn selector_has_unique_successful_verdict(suites: &[CargoTestSuite], selector: &str) -> bool {
    let mut matches = suites.iter().filter_map(|suite| {
        suite
            .verdicts
            .get(selector)
            .map(|verdicts| (suite, verdicts.as_slice()))
    });
    let Some((suite, verdicts)) = matches.next() else {
        return false;
    };
    if verdicts.len() != 1 || verdicts[0] != TestVerdict::Passed {
        return false;
    }
    matches.next().is_none() && suite_has_consistent_successful_terminal(suite)
}

pub fn selector_verdict_count(suites: &[CargoTestSuite], selector: &str) -> usize {
    suites
        .iter()
        .filter_map(|suite| suite.verdicts.get(selector))
        .map(Vec::len)
        .sum()
}

impl CargoTestSuite {
    pub fn has_terminal(&self) -> bool {
        self.terminal.is_some()
    }

    pub fn has_passing_terminal(&self) -> bool {
        self.terminal
            .as_ref()
            .is_some_and(|terminal| terminal.passed > 0)
    }
}

pub fn single_exact_success(stdout: &str, selector: &str) -> Option<usize> {
    let (suites, malformed) = cargo_test_suites(stdout);
    let [suite] = suites.as_slice() else {
        return None;
    };
    let terminal = suite.terminal.as_ref()?;
    if malformed
        || suite.declared != 1
        || terminal.passed != 1
        || !selector_has_unique_successful_verdict(&suites, selector)
        || !stdout
            .lines()
            .rfind(|line| !line.trim().is_empty())
            .is_some_and(|line| libtest_terminal(line).is_some())
    {
        return None;
    }
    Some(terminal.filtered)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostic_accepts_only_the_complete_sole_exact_verdict() {
        let stdout = "running 1 test\r\ntest proof ... ok\r\n\r\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 12 filtered out; finished in 0.02s\r\n";
        assert_eq!(single_exact_success(stdout, "proof"), Some(12));
        assert_eq!(single_exact_success(stdout, "foreign"), None);
        assert_eq!(
            single_exact_success(&format!("{stdout}{stdout}"), "proof"),
            None
        );
        assert_eq!(
            single_exact_success(&stdout.replace("12 filtered", "x filtered"), "proof"),
            None
        );
        assert_eq!(
            single_exact_success(&stdout.replace("1 passed", "0 passed"), "proof"),
            None
        );
        assert_eq!(
            single_exact_success(
                &stdout.replace("test proof ... ok", "test proof ... despite\nok"),
                "proof"
            ),
            None
        );
        assert_eq!(
            single_exact_success(&format!("{stdout}test extra ... ok"), "proof"),
            None
        );
        assert_eq!(
            single_exact_success(&format!("{stdout}second suite tail"), "proof"),
            None
        );
    }
}
