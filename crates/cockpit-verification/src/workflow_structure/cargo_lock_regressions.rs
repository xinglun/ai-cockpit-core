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
    let workflows = [
        "cargo test --locked -p cockpit-agent --all-targets",
        "cargo test --locked -p cockpit-repository --test receipt_store --test verification_context --test verification_service",
        "cargo test --locked -p cockpit-core --test conformance -- --test-threads=1",
    ];
    assert_eq!(
        validate_workflow_structure(CI, WorkflowFile::Workflow, Some(channel)),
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
            let result =
                validate_workflow_structure(&mutant, WorkflowFile::Workflow, Some(channel));
            assert!(
                result.is_err_and(|error| error.contains("--locked")),
                "the actual Cargo launch must reject an unlocked dependency graph: {unlocked}"
            );
        }
    }
}
