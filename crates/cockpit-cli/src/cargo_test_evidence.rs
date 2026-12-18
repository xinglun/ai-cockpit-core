use crate::gate_root_diagnostic::{GateRootDiagnostic, RootCause};
use cockpit_verification::cargo_suite_evidence::{
    CargoTestSuite, cargo_test_suites, selector_has_unique_successful_verdict,
    selector_verdict_count, suite_has_consistent_successful_terminal,
};
#[path = "governance_rule_publication_gate_contract.rs"]
mod governance_rule_publication_gate_contract;
pub(crate) use governance_rule_publication_gate_contract::RULE_PUBLICATION_NATIVE;
use governance_rule_publication_gate_contract::{RULE_PUBLICATION_COMMAND, RULE_PUBLICATION_GATE};

pub(crate) fn rule_publication_requires_unix_evidence(gate_id: &str, command: &[String]) -> bool {
    gate_id == RULE_PUBLICATION_GATE
        && command
            .iter()
            .map(String::as_str)
            .eq(RULE_PUBLICATION_COMMAND.iter().copied())
}

pub(crate) fn required_rule_publication_cases(gate_id: &str) -> Option<&'static [&'static str]> {
    (gate_id == RULE_PUBLICATION_GATE).then_some(RULE_PUBLICATION_NATIVE)
}

fn cargo_test_harness(command: &[String]) -> Option<(&[String], &[String])> {
    command
        .iter()
        .take(2)
        .map(String::as_str)
        .eq(["cargo", "test"])
        .then(|| {
            command
                .iter()
                .position(|arg| arg == "--")
                .map_or((command, &[][..]), |split| {
                    (&command[..split], &command[split + 1..])
                })
        })
}

pub(crate) fn exact_selector_registered(command: &[String]) -> bool {
    cargo_test_harness(command)
        .is_none_or(|(_, harness)| crate::no_warnings::exact_harness_selectors(harness).is_ok())
}

#[derive(Debug, serde::Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub(crate) enum CargoFailureDiagnostic {
    CargoCompileFailure,
    RegisteredLibtestFailure { failed_selectors: Vec<String> },
}

pub(crate) fn report_failed_cargo(
    command: &[String],
    stdout: &str,
    stderr: &str,
) -> Option<CargoFailureDiagnostic> {
    const MAX_BYTES: usize = 64 * 1024;
    const MAX_SELECTORS: usize = 16;
    if stdout.len() > MAX_BYTES || stderr.len() > MAX_BYTES {
        return None;
    }
    let (cargo, harness) = cargo_test_harness(command)?;
    if cargo.iter().any(|arg| arg == "--no-run") {
        return None;
    }
    let selected = crate::no_warnings::exact_harness_selectors(harness).ok()??;
    if selected.len() > MAX_SELECTORS
        || selected.iter().any(|name| {
            name.len() > 256
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"_:.-".contains(&byte))
        })
    {
        return None;
    }
    let stderr = crate::no_warnings::strip_ansi_csi(stderr);
    let runner = stderr.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("Running unittests ") || line.starts_with("Running tests/")
    });
    let failed_suite = stderr
        .lines()
        .any(|line| line.starts_with("error: test failed, to rerun pass "));
    let compile = stderr
        .lines()
        .any(|line| line.starts_with("error: could not compile "));
    match (runner, failed_suite, compile) {
        (false, false, true) if stdout.trim().is_empty() => {
            Some(CargoFailureDiagnostic::CargoCompileFailure)
        }
        (true, true, false) => {
            let failed_selectors =
                cockpit_verification::cargo_suite_evidence::registered_failed_selectors(
                    stdout, &selected,
                )?;
            Some(CargoFailureDiagnostic::RegisteredLibtestFailure { failed_selectors })
        }
        _ => None,
    }
}

pub(crate) fn require_execution(
    gate_id: &str,
    command: &[String],
    stdout: &str,
) -> Result<(), Box<GateRootDiagnostic>> {
    let publication_cases = required_rule_publication_cases(gate_id);
    let (cargo, harness) = match cargo_test_harness(command) {
        Some(parts) => parts,
        None if publication_cases.is_some() => (command, &[][..]),
        None => return Ok(()),
    };
    let registry = "tests/ci/repository_gate_manifest.json";
    let failure = |fact: String, known: Option<&str>, custom: bool| {
        let evidence_command = if known.is_none() && !custom {
            Some(
                cargo
                    .iter()
                    .cloned()
                    .chain(["--".into(), "--list".into()])
                    .collect(),
            )
        } else {
            None
        };
        let (root_cause, next_action) = if let Some(cause) = known {
            (
                RootCause::Located {
                    owner: "registered Cargo command",
                    cause: cause.into(),
                },
                "Repair the registered invocation at its source: execute real tests and place every exact selector after --. Do not drop the gate or relax its assertions.",
            )
        } else if custom {
            (
                RootCause::NotLocated,
                "Inspect the named governance fixture mode and its completion evidence. Repair the mode or producer that did not execute; do not add a marker without executing the fixture.",
            )
        } else {
            (
                RootCause::NotLocated,
                "List tests for the same Cargo target and toolchain first. Compare the expected selector with the source and platform cfg, then repair the target, registration, or missing implementation at its source. Do not loosen the assertion or skip the gate.",
            )
        };
        Box::new(GateRootDiagnostic {
            code: "gate_test_execution_unconfirmed",
            checkpoint: "after_native_exit_before_gate_pass",
            gate_id: gate_id.into(),
            blocking_fact: fact,
            root_cause,
            authority_source: format!(
                "{registry} gate command and its complete captured Cargo stdout; child process exit 0 alone is not a test result"
            ),
            next_action: next_action.into(),
            evidence_command,
            verification_command: command.to_vec(),
        })
    };
    if cargo.iter().any(|arg| arg == "--no-run") || harness.iter().any(|arg| arg == "--list") {
        return Err(failure(
            "Cargo was asked to list or compile tests, not execute them".into(),
            Some("inspection-only Cargo option registered as an execution gate"),
            false,
        ));
    }
    if cargo
        .windows(2)
        .any(|args| args == ["--test", "governance_integrity_fixture_tool"])
    {
        if let [mode] = harness {
            let marker = format!("native governance fixture executed: {mode}");
            if stdout.lines().any(|line| line == marker) {
                return Ok(());
            }
        }
        return Err(failure(
            "the native governance fixture did not confirm its registered mode".into(),
            None,
            true,
        ));
    }
    let requires_suite_attribution =
        publication_cases.is_some() || harness.iter().any(|arg| arg == "--exact");
    let (suites, any_passed) = if requires_suite_attribution {
        let (suites, malformed_suites) = cargo_test_suites(stdout);
        if malformed_suites {
            return Err(failure(
                "Cargo stdout contained an unterminated, unbound, or duplicate test-suite boundary"
                    .into(),
                None,
                false,
            ));
        }
        let any_passed = suites.iter().any(CargoTestSuite::has_passing_terminal);
        (suites, any_passed)
    } else {
        let any_passed = stdout.lines().any(|line| {
            line.strip_prefix("test result: ok. ")
                .and_then(|line| line.split_once(" passed; "))
                .and_then(|(passed, _)| passed.parse::<usize>().ok())
                .is_some_and(|passed| passed > 0)
        });
        (Vec::new(), any_passed)
    };
    if !any_passed {
        return Err(failure(
            "Cargo exited successfully but published no passing test".into(),
            None,
            false,
        ));
    }
    if let Some(cases) = publication_cases {
        if !stdout
            .lines()
            .rfind(|line| !line.trim().is_empty())
            .is_some_and(|line| {
                line.starts_with("test result: ok. ") && line.contains(" passed; 0 failed; ")
            })
        {
            return Err(failure(
                "required rule publication suite did not finish successfully".into(),
                None,
                false,
            ));
        }
        if !command
            .iter()
            .map(String::as_str)
            .eq(RULE_PUBLICATION_COMMAND.iter().copied())
        {
            return Err(failure(
                "registered rule publication command was filtered or replaced".into(),
                Some("required unfiltered suite changed"),
                false,
            ));
        }
        for case in cases {
            if !selector_has_unique_successful_verdict(&suites, case) {
                return Err(failure(
                    format!(
                        "no unique successful execution for required native Cargo test: {case}"
                    ),
                    None,
                    false,
                ));
            }
        }
    }
    if harness.iter().any(|arg| arg == "--exact") {
        let selectors = match crate::no_warnings::exact_harness_selectors(harness) {
            Ok(Some(selectors)) => selectors,
            Ok(None) => unreachable!("exact test mode was selected"),
            Err(reason) => return Err(failure(reason.into(), Some(reason), false)),
        };
        let duplicates = selectors
            .iter()
            .map(String::as_str)
            .filter(|name| selector_verdict_count(&suites, name) > 1)
            .collect::<Vec<_>>();
        if !duplicates.is_empty() {
            return Err(failure(
                format!(
                    "ambiguous successful execution for exact Cargo selector(s): {}",
                    duplicates.join(", ")
                ),
                None,
                false,
            ));
        }
        let missing = selectors
            .iter()
            .map(String::as_str)
            .filter(|name| !selector_has_unique_successful_verdict(&suites, name))
            .collect::<Vec<_>>();
        if !missing.is_empty() {
            if harness.iter().any(|arg| arg == "--nocapture")
                && missing.iter().any(|name| {
                    let prefix = format!("test {name} ... ");
                    stdout
                        .lines()
                        .zip(stdout.lines().skip(1))
                        .any(|(line, next)| {
                            next == "ok"
                                && line
                                    .strip_prefix(&prefix)
                                    .is_some_and(|payload| !payload.is_empty())
                        })
                })
            {
                let mut diagnostic = failure(
                    "test output split a named Cargo verdict across stdout lines".into(),
                    Some("uncaptured test output mixed with the Cargo verdict stream"),
                    false,
                );
                diagnostic.root_cause = RootCause::Located {
                    owner: "selected Cargo test output",
                    cause: "uncaptured test output split a named verdict in stdout".into(),
                };
                diagnostic.next_action = "Write test diagnostics or measurement JSON to stderr (or an artifact), then rerun the same exact selector. Keep the complete named verdict on stdout.".into();
                return Err(diagnostic);
            }
            return Err(failure(
                format!(
                    "no successful execution for exact Cargo selector(s): {}",
                    missing.join(", ")
                ),
                None,
                false,
            ));
        }
    }
    if requires_suite_attribution
        && suites
            .iter()
            .filter(|suite| suite.has_terminal())
            .any(|suite| !suite_has_consistent_successful_terminal(suite))
    {
        return Err(failure(
            "Cargo suite verdict counts disagree with its terminal or declared test count".into(),
            None,
            false,
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(items: &[&str]) -> Vec<String> {
        items.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn registered_unix_development_gate_rejects_zero_and_partial_execution() {
        let manifest: serde_json::Value = serde_json::from_str(include_str!(
            "../../../tests/ci/repository_gate_manifest.json"
        ))
        .unwrap();
        let id = "ci_hci_verified_no_change_development";
        let typed_manifest = cockpit_verification::gate_plan::load_manifest(
            cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
        )
        .unwrap();
        let required = typed_manifest
            .gates
            .iter()
            .map(|gate| gate.id.clone())
            .collect::<Vec<_>>();
        let select = |path: &str, release| {
            use cockpit_verification::incremental_impact::{
                ChangeKind, ChangedPath, select_manifest_development_gates,
            };
            select_manifest_development_gates(
                &typed_manifest,
                &required,
                &[ChangedPath {
                    path: path.into(),
                    kind: ChangeKind::Modified,
                }],
                release,
            )
            .gate_ids
            .iter()
            .any(|selected| selected == id)
        };
        assert!(select(
            "crates/cockpit-cli/tests/support/native_local_gate_process.rs",
            false
        ));
        assert!(!select("docs/reference/parallel-work-items.md", false));
        assert!(select("docs/reference/parallel-work-items.md", true));
        let definition = manifest["gates"]
            .as_array()
            .unwrap()
            .iter()
            .find(|gate| gate["id"] == id)
            .unwrap();
        let command: Vec<String> = serde_json::from_value(definition["command"].clone()).unwrap();
        let zero = "running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out";
        assert!(require_execution(id, &command, zero).is_err());
        let mut names = command
            .iter()
            .skip_while(|arg| *arg != "--")
            .skip(1)
            .filter(|arg| *arg != "--exact")
            .collect::<Vec<_>>();
        assert_eq!(names.len(), 3);
        let full = format!(
            "running 3 tests\n{}test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s",
            names
                .iter()
                .map(|name| format!("test {name} ... ok\n"))
                .collect::<String>()
        );
        assert!(require_execution(id, &command, &full).is_ok());
        for omitted in names.drain(..) {
            let missing = full
                .replace(&format!("test {omitted} ... ok\n"), "")
                .replace("running 3", "running 2")
                .replace("3 passed", "2 passed");
            assert!(
                require_execution(id, &command, &missing).is_err(),
                "{omitted}"
            );
        }
    }

    #[test]
    fn gate_requires_real_successful_tests_and_each_exact_selector() {
        let exact = argv(&["cargo", "test", "--", "--exact", "a", "b"]);
        let empty = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; finished in 0.00s";
        assert!(require_execution("gate_a", &exact, empty).is_err());
        let partial = "running 2 tests\ntest a ... ok\ntest b ... ignored\ntest result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s";
        assert_eq!(
            require_execution("gate_a", &exact, partial)
                .unwrap_err()
                .blocking_fact,
            "no successful execution for exact Cargo selector(s): b"
        );
        let executed = "running 2 tests\ntest a ... ok\ntest b ... ok\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
        assert!(require_execution("gate_a", &exact, executed).is_ok());
        let duplicated = executed
            .replace("running 2 tests", "running 3 tests")
            .replace("test a ... ok\n", "test a ... ok\ntest a ... ok\n")
            .replace("2 passed", "3 passed");
        assert!(require_execution("gate_a", &exact, &duplicated).is_err());

        assert!(
            require_execution("gate_a", &argv(&["cargo", "test", "--no-run"]), executed).is_err()
        );
        assert!(
            require_execution(
                "gate_a",
                &argv(&["cargo", "test", "--", "--list"]),
                executed
            )
            .is_err()
        );
    }

    #[test]
    fn exact_test_evidence_is_bound_to_its_own_successful_suite() {
        let exact = argv(&[
            "cargo", "test", "-p", "fixture", "--test", "first", "--test", "second", "--",
            "--exact", "wanted",
        ]);
        let orphaned = "running 1 test\ntest wanted ... ok\nrunning 1 test\ntest unrelated ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
        assert!(require_execution("gate_a", &exact, orphaned).is_err());

        let complete = "running 1 test\ntest wanted ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\nrunning 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 1 filtered out; finished in 0.00s";
        assert!(require_execution("gate_a", &exact, complete).is_ok());

        let duplicate = "running 1 test\ntest wanted ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\nrunning 1 test\ntest wanted ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
        assert!(require_execution("gate_a", &exact, duplicate).is_err());
        for malformed in [
            format!("test wanted ... ok\n{complete}"),
            complete.replace("0 failed", "1 failed"),
            complete.replace("; finished in 0.00s", ""),
            complete.replace("running 1 test", "running 2 tests"),
            complete.replace("running 0 tests", "running 1 test"),
            complete.replace("test wanted ... ok", "test wanted ... FAILED"),
            complete.replace("test wanted ... ok", "test wanted ... ignored, unavailable"),
        ] {
            assert!(require_execution("gate_a", &exact, &malformed).is_err());
        }

        let ignored_exact = argv(&[
            "cargo",
            "test",
            "-p",
            "fixture",
            "--test",
            "ignored_cases",
            "--",
            "--ignored",
            "--exact",
            "module::eligible_case",
        ]);
        let included = "running 2 tests\ntest module::eligible_case ... ok\ntest module::unselected_case ... ignored, requires native fixture\ntest result: ok. 1 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s";
        assert!(require_execution("gate_a", &ignored_exact, included).is_ok());
    }

    #[test]
    fn captured_stdout_diagnostics_never_replace_a_named_test_verdict() {
        let exact = argv(&["cargo", "test", "--", "--exact", "sample", "--nocapture"]);
        let mixed = "running 1 test\ntest sample ... {\"metric\":1}\nok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
        let failure = require_execution("sample", &exact, mixed).unwrap_err();
        assert!(failure.next_action.contains("stderr"));
        assert!(matches!(failure.root_cause, RootCause::Located { .. }));
        let intact = "running 1 test\ntest sample ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
        assert!(require_execution("sample", &exact, intact).is_ok());
    }

    #[test]
    fn existing_non_exact_harness_formats_keep_their_success_semantics() {
        let quiet = argv(&["cargo", "test", "--quiet"]);
        let quiet_dots = "running 3 tests\n...\ntest result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s";
        assert!(require_execution("quiet", &quiet, quiet_dots).is_ok());

        let doctest = argv(&["cargo", "test", "--doc"]);
        let rustdoc_suite = "running 1 test\ntest src/lib.rs - crate::api (line 12) ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s";
        assert!(require_execution("doctest", &doctest, rustdoc_suite).is_ok());

        let ordinary = argv(&["cargo", "test"]);
        let zero_then_positive = "running 0 tests\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s\nrunning 1 test\n.\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
        assert!(require_execution("ordinary", &ordinary, zero_then_positive).is_ok());
    }

    #[test]
    fn named_suite_parser_ignores_captured_payload_and_unrelated_interleaved_lines() {
        let exact = argv(&["cargo", "test", "--", "--exact", "sample"]);
        let captured = "running 1 test\ntest sample ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
        assert!(require_execution("captured", &exact, captured).is_ok());

        let interleaved = "running 1 test\nstdout: test fabricated ... ok\ntest sample ... ok\nthread 'sample' printed diagnostic: test forged ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
        assert!(require_execution("interleaved", &exact, interleaved).is_ok());
    }

    #[test]
    fn unfiltered_rule_publication_gate_requires_the_named_live_case_in_actual_stdout() {
        let command = argv(RULE_PUBLICATION_COMMAND);
        let footer = "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s";
        let case = RULE_PUBLICATION_NATIVE[0];
        assert!(
            require_execution(
                RULE_PUBLICATION_GATE,
                &command,
                &format!("running 2 tests\ntest sibling ... ok\n{footer}")
            )
            .is_err()
        );
        assert!(
            require_execution(
                RULE_PUBLICATION_GATE,
                &command,
                &format!("running 2 tests\ntest {case} ... ignored\n{footer}")
            )
            .is_err()
        );
        assert!(
            require_execution(
                RULE_PUBLICATION_GATE,
                &command,
                &format!("running 2 tests\ntest {case} ... ok\ntest {case} ... ok\n{footer}")
            )
            .is_err()
        );
        assert!(
            require_execution(
                RULE_PUBLICATION_GATE,
                &command,
                &format!("running 1 test\ntest {case} ... FAILED\n{footer}")
            )
            .is_err()
        );
        let named = format!("running 2 tests\ntest sibling ... ok\ntest {case} ... ok\n{footer}");
        assert!(require_execution(RULE_PUBLICATION_GATE, &command, &named).is_ok());
        let mut filtered = command.clone();
        filtered.extend(["--".into(), "--skip".into(), case.into()]);
        assert!(require_execution(RULE_PUBLICATION_GATE, &filtered, &named).is_err());
        assert!(require_execution(RULE_PUBLICATION_GATE, &argv(&["other-tool"]), &named).is_err());
    }

    #[test]
    fn custom_fixture_needs_its_exact_mode_marker() {
        let command = argv(&[
            "cargo",
            "test",
            "--test",
            "governance_integrity_fixture_tool",
            "--",
            "--one",
        ]);
        assert!(require_execution("gate_a", &command, "").is_err());
        assert!(
            require_execution(
                "gate_a",
                &command,
                "native governance fixture executed: --other"
            )
            .is_err()
        );
        assert!(
            require_execution(
                "gate_a",
                &command,
                "native governance fixture executed: --one"
            )
            .is_ok()
        );
    }
}
