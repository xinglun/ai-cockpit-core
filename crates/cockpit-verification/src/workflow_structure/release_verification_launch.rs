use super::Node;

pub(super) const JOB: &str = "release_verification_tests";
const COMPILE: &str = "compile_native_bootstrap";
const BIND: &str = "bind_native_toolchain";
const EXECUTE: &str = "execute_release_tests";
const ADMISSION: &str = "github.event_name == 'workflow_dispatch' && github.ref == 'refs/heads/main' && github.event.repository.default_branch == 'main' && github.workflow_sha == github.sha && github.actor == github.repository_owner && github.triggering_actor == github.repository_owner && github.run_attempt == '1'";
const OWNER: &str = "cargo run --locked -p cockpit-cli --bin cockpit-verification-dispatch -- execute-release-tests-only";

pub(super) fn validate_shape(root: &Node<'_>) -> Result<(), String> {
    let root = root.map()?;
    let on = root
        .get("on")
        .ok_or("Release verification requires an on mapping")?
        .map()?;
    let permissions = root
        .get("permissions")
        .ok_or("Release verification requires content-read permissions")?
        .map()?;
    let jobs = root
        .get("jobs")
        .ok_or("Release verification requires one job")?
        .map()?;
    if on.len() != 1
        || !on.contains_key("workflow_dispatch")
        || permissions.len() != 1
        || permissions.get("contents").map(Node::scalar).transpose()? != Some("read")
        || jobs.len() != 1
    {
        return Err("Release verification requires manual dispatch, one job and only content-read permissions".into());
    }
    let job = jobs
        .get(JOB)
        .ok_or("Release verification owner job missing")?
        .map()?;
    if job.contains_key("permissions")
        || job.contains_key("continue-on-error")
        || job.get("if").map(Node::scalar).transpose()? != Some(ADMISSION)
    {
        return Err("Release verification job must preserve its exact owner-only default-branch admission and read-only permissions".into());
    }
    let [controller, candidate, toolchain, compile, bind, execute] = job
        .get("steps")
        .ok_or("Release verification owned steps missing")?
        .seq()?
    else {
        return Err("Release verification requires its six ordered owned steps".into());
    };
    for step in [controller, candidate, toolchain, compile, bind, execute] {
        let fields = step.map()?;
        if fields.contains_key("if") || fields.contains_key("continue-on-error") {
            return Err(
                "Release verification owned steps may neither skip nor tolerate failure".into(),
            );
        }
    }
    for (step, prefix) in [
        (controller, "actions/checkout@"),
        (candidate, "actions/checkout@"),
        (toolchain, "dtolnay/rust-toolchain@"),
    ] {
        if !step
            .map()?
            .get("uses")
            .map(Node::scalar)
            .transpose()?
            .is_some_and(|value| value.starts_with(prefix))
        {
            return Err(
                "Release verification requires its ordered checkout and toolchain actions".into(),
            );
        }
    }
    for (step, path, commit) in [
        (controller, "controller", "${{ github.workflow_sha }}"),
        (candidate, "candidate", "${{ inputs.source_sha }}"),
    ] {
        let fields = step.map()?;
        let git_env = fields
            .get("env")
            .ok_or("Release verification checkout must preserve committed file bytes")?
            .map()?;
        if git_env.len() != 3 {
            return Err(
                "Release verification checkout must only override line ending conversion".into(),
            );
        }
        for (key, expected) in [
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "core.autocrlf"),
            ("GIT_CONFIG_VALUE_0", "false"),
        ] {
            if git_env.get(key).map(Node::scalar).transpose()? != Some(expected) {
                return Err(
                    "Release verification checkout must preserve committed file bytes".into(),
                );
            }
        }
        let options = fields
            .get("with")
            .ok_or("Release verification checkout requires explicit options")?
            .map()?;
        for (key, expected) in [
            ("path", path),
            ("ref", commit),
            ("persist-credentials", "false"),
            ("lfs", "false"),
            ("submodules", "false"),
        ] {
            if options.get(key).map(Node::scalar).transpose()? != Some(expected) {
                return Err(
                    "Release verification must use separate exact credential-free checkouts".into(),
                );
            }
        }
    }
    for (step, id) in [(compile, COMPILE), (bind, BIND), (execute, EXECUTE)] {
        let step = step.map()?;
        if step.get("id").map(Node::scalar).transpose()? != Some(id)
            || step
                .get("working-directory")
                .map(Node::scalar)
                .transpose()?
                != Some("controller")
            || !step.contains_key("run")
            || step.contains_key("shell")
        {
            return Err("Release verification requires its ordered native controller steps".into());
        }
    }
    Ok(())
}

pub(super) fn validate_launch(
    job: &str,
    step: &str,
    command: &str,
    rust_pin: Option<&str>,
) -> Option<Result<(), String>> {
    if job != JOB {
        return None;
    }
    let valid = match step {
        COMPILE => rust_pin.is_some_and(|pin| {
            command
                == format!("rustup run {pin} rustc --edition 2024 -D warnings tests/ci/workflow-tools.rs -o ../release-tests-bootstrap.exe")
        }),
        BIND => command == "../release-tests-bootstrap.exe release-test-native-toolchain",
        EXECUTE => command == OWNER,
        _ => return None,
    };
    Some(valid.then_some(()).ok_or_else(|| {
        "Release verification must launch the exact pinned native controller step".into()
    }))
}

#[cfg(test)]
mod tests {
    use crate::workflow_structure::{WorkflowFile, validate_workflow_structure};

    const WORKFLOW: &str = include_str!("../../../../.github/workflows/release-verification.yml");

    #[test]
    fn permanent_release_verification_bootstrap_is_confined_to_reviewed_launch_sites() {
        let kind = WorkflowFile::ReleaseVerification;
        let verify = |yaml: &str| validate_workflow_structure(yaml, kind, Some("1.100.1"));
        assert_eq!(verify(WORKFLOW), Ok(()));
        assert!(
            validate_workflow_structure(WORKFLOW, WorkflowFile::Workflow, Some("1.100.1")).is_err()
        );
        for changed in [
            WORKFLOW.replace("rustup run 1.100.1", "rustup run stable"),
            WORKFLOW.replace("release-test-native-toolchain", "unknown-native-command"),
            WORKFLOW.replace("execute-release-tests-only", "publish"),
            WORKFLOW.replace("id: execute_release_tests", "id: unregistered_step"),
            WORKFLOW.replace(
                "id: bind_native_toolchain",
                "id: bind_native_toolchain\n        if: false",
            ),
            WORKFLOW.replace("contents: read", "contents: write"),
            WORKFLOW.replace("github.triggering_actor == github.repository_owner", "true"),
            WORKFLOW.replace("persist-credentials: false", "persist-credentials: true"),
            WORKFLOW.replace("core.autocrlf", "credential.helper"),
            WORKFLOW.replace("workflow_dispatch:", "push:"),
        ] {
            assert_ne!(changed, WORKFLOW);
            assert!(verify(&changed).is_err());
        }
    }
}
