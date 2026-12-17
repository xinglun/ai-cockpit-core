use super::windows_agent_adapter_failure_phase::{
    C6_ROSTER, C7_CASE_COUNT, CASE_INNER_CODE_BASE, COMPILE_INNER_CODE, CaseOrdinal, Phase,
    TARGET_INNER_CODE_BASE, TARGET_ORDINAL_SHIFT, TEST_INNER_CODE, TargetOrdinal,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) const C7_CASE_SET_DIGEST: &str =
    "6756bdc5cdfbd33b5ed6a18e306af41fcb0c7e8b4cc1d36026ceb87f0c13a1d9";

impl TargetOrdinal {
    fn observed_cargo_hint(value: &str) -> Option<Self> {
        let index = if value == "--lib" {
            C6_ROSTER
                .iter()
                .position(|(key, _)| *key == "lib:cockpit_agent")
        } else {
            C6_ROSTER.iter().position(|(key, _)| {
                value.strip_prefix("--test ") == key.strip_prefix("test:")
                    && key.starts_with("test:")
            })
        }?;
        Self::new(u8::try_from(index + 1).ok()?)
    }
}

impl Phase {
    pub(super) fn encode_inner(self, child_rc: i32) -> Option<i32> {
        let code = match self {
            Self::Compile => COMPILE_INNER_CODE,
            Self::Test => TEST_INNER_CODE,
            Self::TestTarget(ordinal) => {
                TARGET_INNER_CODE_BASE | (i32::from(ordinal.get()) << TARGET_ORDINAL_SHIFT)
            }
            Self::LibraryCase(case) => {
                CASE_INNER_CODE_BASE | (i32::from(case.get()) << TARGET_ORDINAL_SHIFT)
            }
        };
        (child_rc == 101).then_some(code)
    }
}

const MAX_SUITE_CASES: usize = 512;

#[derive(Clone, Copy, Eq, PartialEq)]
enum Verdict {
    Passed,
    Failed,
    Ignored,
}

#[derive(Default)]
enum Section {
    #[default]
    Verdicts,
    Details,
    FailedNames,
}

#[derive(Default)]
struct Suite {
    declared: usize,
    cases: BTreeMap<String, Verdict>,
    names: BTreeSet<String>,
    section: Section,
}

#[derive(Default)]
pub(super) struct Markers {
    suite: Option<Suite>,
    tests: u8,
    cargo_tests: u8,
    target: Option<TargetOrdinal>,
    cargo_build: u8,
    library_case: Option<CaseOrdinal>,
    invalid: bool,
}

impl Markers {
    pub(super) fn add(&mut self, text: &str, stdout: bool) {
        let Some(line) = text.strip_suffix('\n') else {
            self.invalid = true;
            return;
        };
        let line = line.strip_suffix('\r').unwrap_or(line);
        if stdout && !self.suite_line(line) {
            self.invalid = true;
        }
        if let Some(body) = line.strip_prefix("error: test failed, to rerun pass ") {
            let exact = body
                .strip_prefix("`-p cockpit-agent ")
                .and_then(|value| value.strip_suffix('`'));
            if stdout || !exact.is_some_and(test_target) {
                self.invalid = true;
            } else {
                self.cargo_tests = self.cargo_tests.saturating_add(1);
                self.target = exact.and_then(TargetOrdinal::observed_cargo_hint);
            }
        } else if let Some(body) = line.strip_prefix("error: could not compile ") {
            if stdout || !cargo_compile(body) {
                self.invalid = true;
            } else {
                self.cargo_build = self.cargo_build.saturating_add(1);
            }
        }
    }

    fn suite_line(&mut self, line: &str) -> bool {
        if let Some(body) = line.strip_prefix("running ") {
            let Some(number) = body
                .strip_suffix(" tests")
                .or_else(|| body.strip_suffix(" test"))
                .and_then(count)
            else {
                return false;
            };
            let declared = number as usize;
            if self.suite.is_some() || self.tests != 0 || declared > MAX_SUITE_CASES {
                return false;
            }
            self.suite = Some(Suite {
                declared,
                ..Suite::default()
            });
            return true;
        }
        if line.starts_with("test result:") {
            let Some(suite) = self.suite.take() else {
                return false;
            };
            let Some((failed, filtered)) = suite.footer(line) else {
                return false;
            };
            if failed {
                self.library_case = suite.case_ordinal(filtered, C7_CASE_SET_DIGEST);
            }
            self.tests = self.tests.saturating_add(u8::from(failed));
            return true;
        }
        let Some(suite) = &mut self.suite else {
            return !line.starts_with("test ") && line != "failures:";
        };
        suite.record(line)
    }

    pub(super) fn project(stdout: &Self, stderr: &Self) -> Option<Phase> {
        if stdout.invalid || stderr.invalid || stdout.suite.is_some() {
            return None;
        }
        match (stdout.tests, stderr.cargo_tests, stderr.cargo_build) {
            (1, 1, 0) => Some(match (stderr.target, stdout.library_case) {
                (Some(target), Some(case)) if target.get() == 1 => Phase::LibraryCase(case),
                (target, _) => target.map_or(Phase::Test, Phase::TestTarget),
            }),
            (0, 0, 1) => Some(Phase::Compile),
            _ => None,
        }
    }
}

impl Suite {
    fn record(&mut self, line: &str) -> bool {
        match self.section {
            Section::Verdicts => {
                if line == "failures:" {
                    if self.cases.len() != self.declared
                        || !self
                            .cases
                            .values()
                            .any(|verdict| *verdict == Verdict::Failed)
                    {
                        return false;
                    }
                    self.section = Section::Details;
                    return true;
                }
                if line.is_empty() {
                    return true;
                }
                let Some((name, status)) = line
                    .strip_prefix("test ")
                    .and_then(|body| body.split_once(" ... "))
                else {
                    return false;
                };
                let verdict = match status {
                    "ok" => Verdict::Passed,
                    "FAILED" => Verdict::Failed,
                    "ignored" => Verdict::Ignored,
                    text if text.starts_with("ignored, ") => Verdict::Ignored,
                    _ => return false,
                };
                self.cases.len() < self.declared
                    && test_name(name)
                    && self.cases.insert(name.to_owned(), verdict).is_none()
            }
            Section::Details => {
                if line == "failures:" {
                    self.section = Section::FailedNames;
                }
                true
            }
            Section::FailedNames => {
                line.is_empty()
                    || line.strip_prefix("    ").is_some_and(|name| {
                        self.cases.get(name) == Some(&Verdict::Failed)
                            && self.names.insert(name.to_owned())
                    })
            }
        }
    }

    fn case_ordinal(&self, filtered: usize, expected_set_digest: &str) -> Option<CaseOrdinal> {
        if self.declared != C7_CASE_COUNT
            || self.cases.len() != C7_CASE_COUNT
            || self.names.len() != 1
            || filtered != 0
            || !matches!(self.section, Section::FailedNames)
            || self
                .cases
                .values()
                .any(|verdict| *verdict == Verdict::Ignored)
        {
            return None;
        }
        let name = self.names.first()?;
        if self.cases.get(name) != Some(&Verdict::Failed)
            || self
                .cases
                .values()
                .filter(|verdict| **verdict == Verdict::Failed)
                .count()
                != 1
        {
            return None;
        }
        let mut canonical = Sha256::new();
        for observed in self.cases.keys() {
            canonical.update(observed.as_bytes());
            canonical.update(b"\n");
        }
        if format!("{:x}", canonical.finalize()) != expected_set_digest {
            return None;
        }
        let index = self.cases.keys().position(|observed| observed == name)?;
        CaseOrdinal::new(u8::try_from(index + 1).ok()?)
    }

    fn footer(&self, line: &str) -> Option<(bool, usize)> {
        let (failed, fields) = if let Some(fields) = line.strip_prefix("test result: FAILED. ") {
            (true, fields)
        } else {
            (false, line.strip_prefix("test result: ok. ")?)
        };
        let [passed, failed_count, ignored, measured, filtered] = summary(fields)?;
        let expected = |verdict| self.cases.values().filter(|case| **case == verdict).count();
        let exact = self.cases.len() == self.declared
            && measured == 0
            && passed == expected(Verdict::Passed)
            && failed_count == expected(Verdict::Failed)
            && ignored == expected(Verdict::Ignored);
        (exact
            && if failed {
                failed_count != 0
                    && matches!(self.section, Section::FailedNames)
                    && self.names.len() == failed_count
            } else {
                failed_count == 0 && matches!(self.section, Section::Verdicts)
            })
        .then_some((failed, filtered))
    }
}

fn count(value: &str) -> Option<u32> {
    (value.len() <= 6 && value.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| value.parse().ok())
        .flatten()
}

fn test_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 192
        && name.split("::").all(|segment| {
            !segment.is_empty()
                && segment
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
}

fn summary(mut value: &str) -> Option<[usize; 5]> {
    let mut values = [0; 5];
    for (slot, label) in values.iter_mut().zip([
        " passed; ",
        " failed; ",
        " ignored; ",
        " measured; ",
        " filtered out; finished in ",
    ]) {
        let (number, rest) = value.split_once(label)?;
        *slot = count(number)? as usize;
        value = rest;
    }
    let duration = value.strip_suffix('s')?;
    let (integer, fraction) = duration.split_once('.').unwrap_or((duration, "0"));
    (count(integer).is_some() && fraction.len() <= 3 && count(fraction).is_some()).then_some(values)
}

fn identifier(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn test_target(value: &str) -> bool {
    value == "--lib"
        || ["--test ", "--bin ", "--example ", "--bench "]
            .into_iter()
            .any(|kind| value.strip_prefix(kind).is_some_and(identifier))
}

fn cargo_compile(value: &str) -> bool {
    let Some((name, reason)) = value.strip_prefix('`').and_then(|v| v.split_once('`')) else {
        return false;
    };
    let Some((target, rest)) = reason.split_once(" due to ") else {
        return false;
    };
    let Some(errors) = rest
        .strip_suffix(" previous errors")
        .or_else(|| rest.strip_suffix(" previous error"))
    else {
        return false;
    };
    let target = target.is_empty()
        || target
            .strip_prefix(" (")
            .and_then(|v| v.strip_suffix(')'))
            .is_some_and(|v| {
                matches!(v, "lib" | "lib test")
                    || ["test \"", "bin \"", "example \"", "bench \""]
                        .into_iter()
                        .any(|prefix| {
                            v.strip_prefix(prefix)
                                .and_then(|v| v.strip_suffix('"'))
                                .is_some_and(identifier)
                        })
            });
    identifier(name) && target && count(errors).is_some_and(|n| n > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_windows_library_case_ordinal_requires_observed_population_and_scope() {
        let names = (1..=C7_CASE_COUNT)
            .map(|name| format!("fixture::case_{name:02}"))
            .collect::<Vec<_>>();
        let digest = format!("{:x}", Sha256::digest((names.join("\n") + "\n").as_bytes()));
        let mut suite = Suite {
            declared: names.len(),
            section: Section::FailedNames,
            cases: names
                .iter()
                .map(|name| (name.clone(), Verdict::Passed))
                .collect(),
            ..Suite::default()
        };
        let failed = names[4].clone();
        suite.cases.insert(failed.clone(), Verdict::Failed);
        suite.names.insert(failed);
        let terminal = "test result: FAILED. 21 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s";
        assert_eq!(suite.footer(terminal), Some((true, 0)));
        let expected = CaseOrdinal::new(5);
        assert_eq!(suite.case_ordinal(0, &digest), expected);
        assert_eq!(suite.case_ordinal(1, &digest), None);
        assert_eq!(suite.case_ordinal(0, C7_CASE_SET_DIGEST), None);
        assert_eq!(
            suite.footer(&terminal.replace("0 filtered out", "1 filtered out")),
            Some((true, 1))
        );
        suite.names.insert(names[0].clone());
        suite.cases.insert(names[0].clone(), Verdict::Failed);
        assert_eq!(suite.case_ordinal(0, &digest), None);
        assert_eq!(suite.footer(terminal), None);

        let target = TargetOrdinal::new(1);
        let mut stdout = Markers {
            tests: 1,
            library_case: expected,
            ..Markers::default()
        };
        let mut stderr = Markers {
            cargo_tests: 1,
            target,
            ..Markers::default()
        };
        assert_eq!(
            Markers::project(&stdout, &stderr),
            expected.map(Phase::LibraryCase)
        );
        stderr.target = TargetOrdinal::new(2);
        assert_eq!(
            Markers::project(&stdout, &stderr),
            stderr.target.map(Phase::TestTarget)
        );
        stderr.target = target;
        stdout.suite = Some(Suite::default());
        assert_eq!(Markers::project(&stdout, &stderr), None);
        stdout.suite = None;
        stdout.add("running 1 test\n", true);
        assert_eq!(Markers::project(&stdout, &stderr), None);
        assert_eq!(
            expected.and_then(|case| Phase::LibraryCase(case).encode_inner(0)),
            None
        );
        assert_eq!(Phase::decode_inner(0x5b00_0065), None);
        assert_eq!(Phase::decode_inner(0x5b17_0065), None);
        assert_eq!(Phase::decode_inner(0x5b01_0066), None);
        assert_eq!(
            expected
                .and_then(|case| Phase::LibraryCase(case).encode_inner(101))
                .and_then(Phase::decode_inner),
            expected.map(Phase::LibraryCase)
        );
    }

    #[test]
    fn windows_agent_adapter_phase_requires_complete_unique_cargo_child_terminals() {
        assert_windows_library_case_ordinal_requires_observed_population_and_scope();
        let footer = "test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n";
        let running = "running 1 test\n";
        let row = "test example_case ... FAILED\n";
        let details = "failures:\n\n---- example_case stdout ----\nsynthetic\n\nfailures:\n    example_case\n\n";
        let cargo_test = format!(
            "error: test failed, to rerun pass {0}-p cockpit-agent --test outcome_host_command{0}\n",
            char::from(96)
        );
        let compile = format!(
            "error: could not compile {0}cockpit-agent{0} (test \"context\") due to 1 previous error\n",
            char::from(96)
        );
        let observe = |stdout: String, stderr: String| {
            let (mut out, mut err) = (Markers::default(), Markers::default());
            for line in stdout.split_inclusive('\n') {
                out.add(line, true);
            }
            for line in stderr.split_inclusive('\n') {
                err.add(line, false);
            }
            Markers::project(&out, &err)
        };
        let full = format!("{running}{row}{details}{footer}");
        let cargo_test = cargo_test.as_str();
        let compile = compile.as_str();
        let complete_pass = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\n";
        assert_eq!(
            observe(
                format!("{complete_pass}{full}").replace('\n', "\r\n"),
                cargo_test.into()
            ),
            TargetOrdinal::new(10).map(Phase::TestTarget),
        );
        assert_eq!(
            observe(
                full.clone(),
                cargo_test.replace("--test outcome_host_command", "--lib")
            ),
            TargetOrdinal::new(1).map(Phase::TestTarget)
        );
        assert_eq!(
            observe(
                full.clone(),
                cargo_test.replace("--test outcome_host_command", "--test unknown")
            ),
            Some(Phase::Test)
        );
        assert_eq!(observe(String::new(), compile.into()), Some(Phase::Compile));
        for (out, err) in [
            (full.clone(), String::new()),
            (footer.into(), cargo_test.into()),
            (format!("{running}{details}{footer}"), cargo_test.into()),
            (
                format!("{running}{row}{row}{details}{footer}"),
                cargo_test.into(),
            ),
            (
                full.replace("running 1 test", "running 2 tests"),
                cargo_test.into(),
            ),
            (
                full.replace("    example_case", "    unrelated"),
                cargo_test.into(),
            ),
            (
                full.replace("synthetic", &format!("{running}{row}{footer}")),
                cargo_test.into(),
            ),
            (full.replace("synthetic", footer), cargo_test.into()),
            (full.trim_end().into(), cargo_test.into()),
            (format!("{full}{footer}"), cargo_test.into()),
            (full.clone(), format!("{cargo_test}{cargo_test}")),
            (full.clone(), format!("{cargo_test}{compile}")),
            (String::new(), format!("{compile}{compile}")),
            (full.clone(), cargo_test.replace("cockpit-agent", "foreign")),
            (String::new(), compile.trim_end().into()),
        ] {
            assert_eq!(observe(out, err), None);
        }
        for phase in [Phase::Compile, Phase::Test] {
            assert_eq!(phase.encode_inner(0), None);
            assert_eq!(phase.encode_inner(102), None);
            assert_eq!(
                Phase::decode_inner(phase.encode_inner(101).unwrap()),
                Some(phase)
            );
        }
        assert_eq!(Phase::decode_inner(0x5903_0065), None);
        assert_eq!(Phase::decode_inner(0x5a00_0065), None);
        assert_eq!(Phase::decode_inner(0x5a0b_0065), None);
        assert_eq!(Phase::decode_inner(0x5a01_0066), None);
    }
}
