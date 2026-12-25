use crate::gate_root_diagnostic::{GateRootDiagnostic, RootCause};
use std::collections::BTreeMap;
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

pub(crate) fn require_execution(
    gate_id: &str,
    command: &[String],
    stdout: &str,
) -> Result<(), Box<GateRootDiagnostic>> {
    require_release_host_execution(gate_id, command, stdout, true)
}

pub(crate) fn require_release_host_execution(
    gate_id: &str,
    command: &[String],
    stdout: &str,
    require_unix_publication_case: bool,
) -> Result<(), Box<GateRootDiagnostic>> {
    let publication_cases =
        required_rule_publication_cases(gate_id).filter(|_| require_unix_publication_case);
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
    let any_passed = stdout.lines().any(|line| {
        line.strip_prefix("test result: ok. ")
            .and_then(|line| line.split_once(" passed; "))
            .and_then(|(passed, _)| passed.parse::<usize>().ok())
            .is_some_and(|passed| passed > 0)
    });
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
            let verdict = format!("test {case} ... ok");
            if stdout.lines().filter(|line| *line == verdict).count() != 1 {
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
        let mut observed = BTreeMap::<&str, usize>::new();
        for name in stdout
            .lines()
            .filter_map(|line| line.strip_prefix("test ")?.strip_suffix(" ... ok"))
        {
            *observed.entry(name).or_default() += 1;
        }
        let selectors = match crate::no_warnings::exact_harness_selectors(harness) {
            Ok(Some(selectors)) => selectors,
            Ok(None) => unreachable!("exact test mode was selected"),
            Err(reason) => return Err(failure(reason.into(), Some(reason), false)),
        };
        let missing = selectors
            .iter()
            .map(String::as_str)
            .filter(|name| !observed.contains_key(name))
            .collect::<Vec<_>>();
        let duplicates = selectors
            .iter()
            .map(String::as_str)
            .filter(|name| observed.get(name).is_some_and(|count| *count > 1))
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
        let full = names
            .iter()
            .map(|name| format!("test {name} ... ok\n"))
            .collect::<String>()
            + "test result: ok. 3 passed; 0 failed; 0 ignored";
        assert!(require_execution(id, &command, &full).is_ok());
        for omitted in names.drain(..) {
            let missing = full
                .replace(&format!("test {omitted} ... ok\n"), "")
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
        let partial =
            "test a ... ok\ntest b ... ignored\ntest result: ok. 1 passed; 0 failed; 1 ignored";
        assert_eq!(
            require_execution("gate_a", &exact, partial)
                .unwrap_err()
                .blocking_fact,
            "no successful execution for exact Cargo selector(s): b"
        );
        let executed =
            "test a ... ok\ntest b ... ok\ntest result: ok. 2 passed; 0 failed; 0 ignored";
        assert!(require_execution("gate_a", &exact, executed).is_ok());
        let duplicated = format!("test a ... ok\n{executed}");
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
    fn captured_stdout_diagnostics_never_replace_a_named_test_verdict() {
        let exact = argv(&["cargo", "test", "--", "--exact", "sample", "--nocapture"]);
        let mixed = "running 1 test\ntest sample ... {\"metric\":1}\nok\ntest result: ok. 1 passed; 0 failed; 0 ignored";
        let failure = require_execution("sample", &exact, mixed).unwrap_err();
        assert!(failure.next_action.contains("stderr"));
        assert!(matches!(failure.root_cause, RootCause::Located { .. }));
        let intact =
            "running 1 test\ntest sample ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored";
        assert!(require_execution("sample", &exact, intact).is_ok());
    }

    #[test]
    fn unfiltered_rule_publication_gate_requires_the_named_live_case_in_actual_stdout() {
        let command = argv(RULE_PUBLICATION_COMMAND);
        let footer = "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out";
        let case = RULE_PUBLICATION_NATIVE[0];
        assert!(
            require_execution(
                RULE_PUBLICATION_GATE,
                &command,
                &format!("test sibling ... ok\n{footer}")
            )
            .is_err()
        );
        assert!(
            require_execution(
                RULE_PUBLICATION_GATE,
                &command,
                &format!("test {case} ... ignored\n{footer}")
            )
            .is_err()
        );
        assert!(
            require_execution(
                RULE_PUBLICATION_GATE,
                &command,
                &format!("test {case} ... ok\ntest {case} ... ok\n{footer}")
            )
            .is_err()
        );
        assert!(
            require_execution(
                RULE_PUBLICATION_GATE,
                &command,
                &format!("test {case} ... FAILED\n{footer}")
            )
            .is_err()
        );
        let named = format!("test sibling ... ok\ntest {case} ... ok\n{footer}");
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
