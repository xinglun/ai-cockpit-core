use super::*;

const CI: &str = include_str!("../../../../.github/workflows/ci.yml");
const CHANNEL: &str = include_str!("../../../../rust-toolchain.toml");

#[test]
fn workflow_cargo_test_requires_lock_before_test_arguments() {
    let channel = CHANNEL
        .lines()
        .find_map(|line| line.strip_prefix("channel = "))
        .expect("toolchain channel")
        .trim_matches('"');
    let workflows = ["cargo test --locked -p cockpit-core --test conformance -- --test-threads=1"];
    assert_eq!(
        validate_named_workflow_structure(
            CI,
            WorkflowFile::Workflow,
            Some(channel),
            Some(b".github/workflows/ci.yml")
        ),
        Ok(())
    );
    for canonical in workflows {
        assert_eq!(CI.matches(canonical).count(), 1);
        let missing = canonical.replacen(" --locked", "", 1);
        let after_separator = if missing.contains(" -- ") {
            missing.replacen(" -- ", " -- --locked ", 1)
        } else {
            format!("{missing} -- --locked")
        };
        for unlocked in [missing, after_separator] {
            let mutant = CI.replace(canonical, &unlocked);
            let result = validate_named_workflow_structure(
                &mutant,
                WorkflowFile::Workflow,
                Some(channel),
                Some(b".github/workflows/ci.yml"),
            );
            assert!(
                result.is_err_and(|error| error.contains("--locked")),
                "the actual Cargo launch must reject an unlocked dependency graph: {unlocked}"
            );
        }
    }
}

#[test]
fn windows_native_registry_requires_lock_before_test_arguments() {
    use super::windows_native_checks::{CHECKS, has_locked_cargo_options};
    assert_eq!(CHECKS.len(), 14);
    for check in CHECKS {
        assert!(has_locked_cargo_options(check.arguments), "{}", check.name);
        let unlocked = check.arguments.replacen(" --locked", "", 1);
        assert!(!has_locked_cargo_options(&unlocked));
        let late = if unlocked.contains(" -- ") {
            unlocked.replacen(" -- ", " -- --locked ", 1)
        } else {
            format!("{unlocked} -- --locked")
        };
        assert!(!has_locked_cargo_options(&late));
    }
}
