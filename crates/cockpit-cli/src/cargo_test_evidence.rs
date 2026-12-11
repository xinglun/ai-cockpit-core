use crate::gate_root_diagnostic::{GateRootDiagnostic, RootCause};
use std::collections::BTreeSet;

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

fn exact_selectors(harness: &[String]) -> impl Iterator<Item = &str> {
    harness
        .iter()
        .map(String::as_str)
        .filter(|arg| !arg.trim().is_empty() && !arg.starts_with('-'))
}

pub(crate) fn exact_selector_registered(command: &[String]) -> bool {
    cargo_test_harness(command).is_none_or(|(_, harness)| {
        !harness.iter().any(|arg| arg == "--exact") || exact_selectors(harness).next().is_some()
    })
}

pub(crate) fn require_execution(
    gate_id: &str,
    command: &[String],
    stdout: &str,
) -> Result<(), Box<GateRootDiagnostic>> {
    let Some((cargo, harness)) = cargo_test_harness(command) else {
        return Ok(());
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
                "Replace the inspection-only command with the required real test invocation in the source manifest. Do not drop the gate or relax its assertions.",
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
    if harness.iter().any(|arg| arg == "--exact") {
        let observed = stdout
            .lines()
            .filter_map(|line| line.strip_prefix("test ")?.strip_suffix(" ... ok"))
            .collect::<BTreeSet<_>>();
        if !exact_selector_registered(command) {
            return Err(failure(
                "exact Cargo gate has no registered test selector".into(),
                Some("exact Cargo command omitted its required selector"),
                false,
            ));
        }
        let missing = exact_selectors(harness)
            .filter(|name| !observed.contains(name))
            .collect::<Vec<_>>();
        if !missing.is_empty() {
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
