use anyhow::{Result, ensure};
use std::path::Path;

const ID: &str = "ci_process_observer_test_runner";
const COMMAND: &[&str] = &[
    "cargo",
    "test",
    "--locked",
    "-p",
    "cockpit-cli",
    "--test",
    "process_observer_arguments",
    "--test",
    "process_observer_compatibility",
    "--",
    "--test-threads=1",
];

pub(crate) fn execution_command(
    repository: &Path,
    id: &str,
    command: &[String],
) -> Result<Option<Vec<String>>> {
    build(id, command, || {
        crate::workspace_package_runner::native_observer_cargo_config(repository)
    })
}

fn build(
    id: &str,
    command: &[String],
    config: impl FnOnce() -> Result<(String, String)>,
) -> Result<Option<Vec<String>>> {
    if id != ID {
        return Ok(None);
    }
    ensure!(
        command
            .iter()
            .map(String::as_str)
            .eq(COMMAND.iter().copied()),
        "process observer gate requires its exact registered Cargo command"
    );
    let (host, runner_config) = config()?;
    let mut execution = command.to_vec();
    execution.splice(
        2..2,
        ["--config".into(), runner_config, "--target".into(), host],
    );
    Ok(Some(execution))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cockpit_verification::gate_plan::{REGISTERED_REPOSITORY_GATE_MANIFEST, load_manifest};

    #[test]
    fn candidate_observer_and_native_gate_share_exact_launch_tuple() {
        let manifest = load_manifest(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
        let declaration = manifest.gates.iter().find(|gate| gate.id == ID).unwrap();
        let observed = build(ID, &declaration.command, || {
            Ok(("native-host".into(), "bound-runner-configuration".into()))
        })
        .unwrap()
        .unwrap();
        assert_eq!(
            &observed[2..6],
            &[
                "--config",
                "bound-runner-configuration",
                "--target",
                "native-host"
            ]
        );
        assert!(
            observed[..2]
                .iter()
                .chain(&observed[6..])
                .eq(&declaration.command)
        );
        let mut changed = declaration.command.clone();
        changed.pop();
        assert!(
            build(ID, &changed, || panic!(
                "mismatched command prepared a launch"
            ))
            .is_err()
        );
        assert_eq!(
            build("unrelated_gate", &declaration.command, || panic!(
                "unrelated gate prepared an observer"
            ))
            .unwrap(),
            None
        );
    }
}
