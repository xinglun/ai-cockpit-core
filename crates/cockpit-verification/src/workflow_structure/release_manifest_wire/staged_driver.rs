use super::{
    Fields, Node, WORKFLOW_SHA, action, artifact, checkout, disallow, exact, expect, job, map,
    node, ordered, ordinary, run, step, with_value,
};

const ARTIFACT_INPUT: &str = "${{ needs.release_preflight.outputs.staged_driver_artifact_id }}";
const DRIVER_DIR: &str = "${{ runner.temp }}/staged-release-driver-download";
const DRIVER_UPLOAD: &str = "staged-release-driver-${{ github.run_id }}-${{ github.run_attempt }}";
const WORKFLOW_REVISION: &str =
    "${{ needs.release_preflight.outputs.staged_driver_workflow_revision }}";
const DOWNLOAD_IF: &str = "needs.release_preflight.outputs.staged_driver_run_id == github.run_id &&
    needs.release_preflight.outputs.staged_driver_workflow_revision == github.workflow_sha &&
    needs.release_preflight.outputs.staged_driver_attempt != '' &&
    fromJSON(needs.release_preflight.outputs.staged_driver_attempt) > 0 &&
    fromJSON(needs.release_preflight.outputs.staged_driver_attempt) <= fromJSON(github.run_attempt) &&
    needs.release_preflight.outputs.staged_driver_artifact_id != ''";
const SEAL: &str = r#"cargo run --locked --quiet --manifest-path target/release-preflight-driver-source/tests/ci/gate-plan-artifact/Cargo.toml --target-dir "$RUNNER_TEMP/release-preflight-driver" --bin cockpit-ci-verify-release-helper -- seal-staged-driver"#;
const CHECKS: &[(&str, Option<&str>, &str)] = &[
    ("missing_staged_driver", None, "/usr/bin/false"),
    (
        "staged_driver_source_mode",
        None,
        r#"/usr/bin/test -f "$RUNNER_TEMP/staged-release-driver-download/cockpit-ci-verify-release-helper" -a ! -L "$RUNNER_TEMP/staged-release-driver-download/cockpit-ci-verify-release-helper""#,
    ),
    (
        "verify_staged_driver",
        Some(r#"/usr/bin/sha256sum --strict --check "{0}""#),
        "${{ needs.release_preflight.outputs.staged_driver_sha256 }}  ${{ runner.temp }}/staged-release-driver-download/cockpit-ci-verify-release-helper",
    ),
    (
        "install_staged_driver",
        None,
        r#"/usr/bin/install -D -m 0500 -- "$RUNNER_TEMP/staged-release-driver-download/cockpit-ci-verify-release-helper" "$RUNNER_TEMP/staged-release-driver/debug/cockpit-ci-verify-release-helper""#,
    ),
];

pub(crate) fn validate_staged_driver_native_launch(
    job: &str,
    id: &str,
    shell: Option<&str>,
    source: &str,
) -> Option<Result<(), String>> {
    if !matches!(
        job,
        "aggregate" | "verify" | "staged_adopter_acceptance" | "staged_adopter_upgrade_acceptance"
    ) {
        return None;
    }
    let (_, required_shell, command) = CHECKS.iter().find(|(step, _, _)| *step == id)?;
    Some(if *required_shell == shell && *command == source.trim() {
        Ok(())
    } else {
        Err(format!("{id} must use the exact staged driver bootstrap"))
    })
}

pub(super) fn validate(
    jobs: &Fields<'_>,
    producer: &Fields<'_>,
    steps: &[Node<'_>],
    binder: usize,
) -> Result<(), String> {
    expect(producer, "runs-on", "ubuntu-24.04")?;
    verify_producer(producer, steps, binder)
        .map_err(|error| format!("release_preflight: {error}"))?;
    verify_aggregate(jobs).map_err(|error| format!("aggregate: {error}"))?;
    verify_candidate(jobs).map_err(|error| format!("verify: {error}"))?;
    for (name, lane, expected) in [
        (
            "staged_adopter_acceptance",
            "install",
            &["restore", "run", "seal"][..],
        ),
        (
            "staged_adopter_upgrade_acceptance",
            "upgrade",
            &[
                "resolve-pair",
                "restore",
                "run",
                "record-not-applicable",
                "seal",
            ][..],
        ),
    ] {
        verify_consumer(jobs, name, lane, expected).map_err(|error| format!("{name}: {error}"))?;
    }
    Ok(())
}

fn verify_producer(producer: &Fields<'_>, steps: &[Node<'_>], binder: usize) -> Result<(), String> {
    let outputs = map(producer, "outputs")?;
    expect(
        outputs,
        "staged_driver_artifact_id",
        "${{ steps.upload_staged_driver.outputs.artifact-id }}",
    )?;
    for (output, field) in [
        ("staged_driver_sha256", "sha256"),
        ("staged_driver_workflow_revision", "workflow_revision"),
        ("staged_driver_run_id", "run_id"),
        ("staged_driver_attempt", "attempt"),
    ] {
        expect(
            outputs,
            output,
            &format!("${{{{ steps.seal_staged_driver.outputs.{field} }}}}"),
        )?;
    }
    let trusted = checkout(
        steps,
        "target/release-preflight-driver-source",
        WORKFLOW_SHA,
        false,
    )?;
    ordinary(trusted.1)?;
    expect(trusted.1, "id", "preflight_driver_source")?;
    let seal = run(steps, SEAL)?;
    ordinary(seal.1)?;
    expect(seal.1, "id", "seal_staged_driver")?;
    exact(
        map(seal.1, "env")?,
        &[(
            "WORKFLOW_CHECKOUT",
            "${{ steps.preflight_driver_source.outputs.commit }}",
        )],
    )?;
    let upload = artifact(steps, DRIVER_UPLOAD, "actions/upload-artifact")?;
    ordinary(upload.1)?;
    expect(upload.1, "id", "upload_staged_driver")?;
    exact(
        map(upload.1, "with")?,
        &[
            ("name", DRIVER_UPLOAD),
            (
                "path",
                "${{ runner.temp }}/release-preflight-driver/debug/cockpit-ci-verify-release-helper",
            ),
            ("if-no-files-found", "error"),
            ("retention-days", "7"),
        ],
    )?;
    ordered(&[trusted.0, binder, seal.0, upload.0])
}

fn verify_consumer(
    jobs: &Fields<'_>,
    name: &str,
    lane: &str,
    expected: &[&str],
) -> Result<(), String> {
    let (consumer, steps) = job(
        jobs,
        name,
        &[
            "aggregate",
            "release_input_preflight",
            "release_policy",
            "release_preflight",
            "source_quality",
            "verify",
        ],
    )?;
    expect(consumer, "runs-on", "ubuntu-24.04")?;
    exact(
        map(consumer, "permissions")?,
        &[("contents", "read"), ("actions", "read")],
    )?;
    let mut positions = verify_bootstrap(steps)?;
    for operation in expected {
        let command = format!(
            r#""$RUNNER_TEMP/staged-release-driver/debug/cockpit-ci-verify-release-helper" dispatch-staged {lane} {operation}"#
        );
        let dispatch = run(steps, &command)?;
        disallow(dispatch.1, &["continue-on-error", "working-directory"])?;
        expect(
            map(dispatch.1, "env")?,
            "RELEASE_VERIFY_WORKFLOW_CHECKOUT",
            WORKFLOW_REVISION,
        )?;
        if *operation == "seal" {
            expect(
                dispatch.1,
                "if",
                "always() && steps.install_staged_driver.outcome == 'success'",
            )?;
        }
        positions.push(dispatch.0);
    }
    let diagnostic = step(steps, "bounded staged failure diagnostics", |fields| {
        super::value(fields, "id", "release_failure_diagnostics")
    })?;
    let compiler = step(steps, "bounded staged failure compiler", |fields| {
        super::value(fields, "id", "release_failure_recorder")
    })?;
    expect(compiler.1, "if", "failure()")?;
    expect(
        compiler.1,
        "run",
        r#"rustc --edition=2024 -D warnings "$GITHUB_WORKSPACE/target/release-diagnostic-source/tests/ci/workflow-tools.rs" -o "$RUNNER_TEMP/ci-release-diagnostics.exe""#,
    )?;
    expect(
        diagnostic.1,
        "if",
        "failure() && steps.release_failure_recorder.outcome == 'success'",
    )?;
    expect(diagnostic.1, "shell", "bash")?;
    disallow(diagnostic.1, &["continue-on-error", "working-directory"])?;
    let diagnostic_source = node(diagnostic.1, "run")?.scalar()?;
    if !diagnostic_source
        .starts_with(r#""$RUNNER_TEMP/ci-release-diagnostics.exe" release-failure "#)
    {
        return Err("staged release diagnostics must use immutable workflow tools".into());
    }
    positions.extend([compiler.0, diagnostic.0]);
    for (index, item) in steps.iter().enumerate() {
        if item.map()?.contains_key("run") && !positions.contains(&index) {
            return Err(
                "unexpected staged execution; one preflight driver must serve both lanes".into(),
            );
        }
    }
    ordered(&positions)
}

fn verify_aggregate(jobs: &Fields<'_>) -> Result<(), String> {
    let aggregate = map(jobs, "aggregate")?;
    let dependencies = node(aggregate, "needs")?
        .seq()?
        .iter()
        .map(Node::scalar)
        .collect::<Result<Vec<_>, _>>()?;
    if dependencies
        != [
            "build",
            "release_input_preflight",
            "release_preflight",
            "source_quality",
        ]
    {
        return Err("release aggregation must wait for build and full source quality".into());
    }
    expect(aggregate, "runs-on", "ubuntu-24.04")?;
    exact(
        map(aggregate, "permissions")?,
        &[("contents", "read"), ("actions", "read")],
    )?;
    let steps = node(aggregate, "steps")?.seq()?;
    let mut positions = verify_bootstrap(steps)?;
    let dispatch = run(
        steps,
        r#""$RUNNER_TEMP/staged-release-driver/debug/cockpit-ci-verify-release-helper" aggregate-release-candidate"#,
    )?;
    ordinary(dispatch.1)?;
    exact(
        map(dispatch.1, "env")?,
        &[
            ("RELEASE_VERIFY_WORKFLOW_CHECKOUT", WORKFLOW_REVISION),
            (
                "PLAN_MODE",
                "${{ needs.release_input_preflight.outputs.plan_mode }}",
            ),
            (
                "HEAD_REVISION",
                "${{ needs.release_input_preflight.outputs.head_revision }}",
            ),
            (
                "RELEASE_SOURCE_REVISION",
                "${{ needs.release_input_preflight.outputs.release_source_revision }}",
            ),
            ("INPUT_TO_TAG", "${{ github.event.inputs.to_tag }}"),
        ],
    )?;
    positions.push(dispatch.0);
    let upload = artifact(steps, "ai-cockpit-candidate", "actions/upload-artifact")?;
    for (index, item) in steps.iter().enumerate() {
        if item.map()?.contains_key("run") && !positions.contains(&index) {
            return Err("release aggregation must not rebuild or invoke another driver".into());
        }
    }
    positions.push(upload.0);
    ordered(&positions)
}

fn verify_candidate(jobs: &Fields<'_>) -> Result<(), String> {
    let (consumer, steps) = job(
        jobs,
        "verify",
        &[
            "aggregate",
            "release_input_preflight",
            "release_preflight",
            "source_quality",
        ],
    )?;
    expect(consumer, "runs-on", "ubuntu-24.04")?;
    exact(
        map(consumer, "permissions")?,
        &[("contents", "read"), ("actions", "read")],
    )?;
    let mut positions = verify_bootstrap(steps)?;
    let dispatch = run(
        steps,
        r#""$RUNNER_TEMP/staged-release-driver/debug/cockpit-ci-verify-release-helper" validate-release-candidate"#,
    )?;
    disallow(dispatch.1, &["continue-on-error", "if"])?;
    expect(dispatch.1, "working-directory", "${{ runner.temp }}")?;
    exact(
        map(dispatch.1, "env")?,
        &[("RELEASE_VERIFY_WORKFLOW_CHECKOUT", WORKFLOW_REVISION)],
    )?;
    positions.push(dispatch.0);
    for (index, item) in steps.iter().enumerate() {
        if item.map()?.contains_key("run") && !positions.contains(&index) {
            return Err(
                "release candidate verification must not rebuild or invoke another driver".into(),
            );
        }
    }
    ordered(&positions)
}

fn verify_bootstrap(steps: &[Node<'_>]) -> Result<Vec<usize>, String> {
    let download = step(steps, "same-run staged driver download", |fields| {
        with_value(fields, "artifact-ids", ARTIFACT_INPUT)
    })?;
    action(download.1, "actions/download-artifact")?;
    disallow(download.1, &["continue-on-error"])?;
    expect(download.1, "id", "download_staged_driver")?;
    let condition = node(download.1, "if")?.scalar()?;
    if !condition
        .split_ascii_whitespace()
        .eq(DOWNLOAD_IF.split_ascii_whitespace())
    {
        return Err("staged driver must use the sealed same-run producer attempt".into());
    }
    exact(
        map(download.1, "with")?,
        &[("artifact-ids", ARTIFACT_INPUT), ("path", DRIVER_DIR)],
    )?;
    let mut positions = vec![download.0];
    for (id, shell, command) in CHECKS {
        let check = step(steps, id, |fields| super::value(fields, "id", id))?;
        disallow(check.1, &["continue-on-error", "working-directory", "uses"])?;
        if *id == "missing_staged_driver" {
            expect(
                check.1,
                "if",
                "steps.download_staged_driver.outcome != 'success'",
            )?;
        } else {
            disallow(check.1, &["if"])?;
        }
        match shell {
            Some(required) => expect(check.1, "shell", required)?,
            None => disallow(check.1, &["shell"])?,
        }
        if node(check.1, "run")?.scalar()?.trim() != *command {
            return Err(format!("{id} must use the exact staged driver bootstrap"));
        }
        positions.push(check.0);
    }
    Ok(positions)
}

#[cfg(test)]
#[path = "staged_driver/tests.rs"]
mod tests;
