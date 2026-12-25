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
    if !matches!(job, "aggregate" | "verify" | "staged_adopter_acceptance") {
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
    expect(
        producer,
        "runs-on",
        crate::workflow_structure::workflow_profile::PROFILE
            .platform("x86_64-unknown-linux-gnu")
            .runner_image
            .as_str(),
    )?;
    verify_producer(producer, steps, binder)
        .map_err(|error| format!("release_preflight: {error}"))?;
    verify_aggregate(jobs).map_err(|error| format!("aggregate: {error}"))?;
    verify_candidate(jobs).map_err(|error| format!("verify: {error}"))?;
    if jobs.contains_key("staged_adopter_upgrade_acceptance") {
        return Err("staged install and upgrade require one runner".into());
    }
    verify_consumer(jobs, "staged_adopter_acceptance")
        .map_err(|error| format!("staged_adopter_acceptance: {error}"))?;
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

fn verify_consumer(jobs: &Fields<'_>, name: &str) -> Result<(), String> {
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
    expect(
        consumer,
        "runs-on",
        crate::workflow_structure::workflow_profile::PROFILE
            .platform("x86_64-unknown-linux-gnu")
            .runner_image
            .as_str(),
    )?;
    exact(
        map(consumer, "permissions")?,
        &[("contents", "read"), ("actions", "read")],
    )?;
    let mut positions = verify_bootstrap(steps)?;
    let driver = r#""$RUNNER_TEMP/staged-release-driver/debug/cockpit-ci-verify-release-helper""#;
    for (operation, id, condition) in [
        (
            "dispatch-staged upgrade resolve-pair",
            "staged_release_pair",
            None,
        ),
        (
            "dispatch-staged install restore",
            "restore_staged_install",
            Some("github.run_attempt > 1"),
        ),
        (
            "dispatch-staged upgrade restore",
            "restore_staged_upgrade",
            Some("github.run_attempt > 1"),
        ),
        ("run-staged-pair", "staged_pair", None),
        (
            "dispatch-staged install seal",
            "seal_staged_install",
            Some("always() && steps.install_staged_driver.outcome == 'success'"),
        ),
        (
            "dispatch-staged upgrade seal",
            "seal_staged_upgrade",
            Some("always() && steps.install_staged_driver.outcome == 'success'"),
        ),
    ] {
        let command = format!("{driver} {operation}");
        let dispatch = run(steps, &command)?;
        disallow(dispatch.1, &["continue-on-error", "working-directory"])?;
        expect(dispatch.1, "id", id)?;
        if let Some(condition) = condition {
            expect(dispatch.1, "if", condition)?;
        } else {
            disallow(dispatch.1, &["if"])?;
        }
        let env = map(dispatch.1, "env")?;
        for (key, value) in [
            ("RELEASE_VERIFY_WORKFLOW_CHECKOUT", WORKFLOW_REVISION),
            (
                "RELEASE_PLAN_DIGEST",
                "${{ needs.release_input_preflight.outputs.plan_digest }}",
            ),
            (
                "RELEASE_SOURCE_REVISION",
                "${{ needs.release_input_preflight.outputs.release_source_revision }}",
            ),
            ("CANDIDATE_DIR", "${{ github.workspace }}/dist"),
        ] {
            expect(env, key, value)?;
        }
        if id == "staged_pair" {
            for (key, value) in [
                (
                    "INSTALL_RESUME_ACCEPTANCE",
                    "${{ steps.restore_staged_install.outputs.resume }}",
                ),
                (
                    "UPGRADE_RESUME_ACCEPTANCE",
                    "${{ steps.restore_staged_upgrade.outputs.resume }}",
                ),
                (
                    "FROM_TAG",
                    "${{ steps.staged_release_pair.outputs.from_tag }}",
                ),
                ("TO_TAG", "${{ steps.staged_release_pair.outputs.to_tag }}"),
                ("ACCEPTANCE_ATTEMPT", "${{ github.run_attempt }}"),
            ] {
                expect(env, key, value)?;
            }
        }
        positions.push(dispatch.0);
    }
    let install_seal = positions[positions.len() - 2];
    let upgrade_seal = positions[positions.len() - 1];
    for (output, seal) in [
        ("staged-adopter-acceptance", install_seal),
        ("staged-adopter-upgrade", upgrade_seal),
    ] {
        let name = format!("{output}-${{{{ github.run_id }}}}-${{{{ github.run_attempt }}}}");
        let upload = artifact(steps, &name, "actions/upload-artifact")?;
        expect(upload.1, "if", "always()")?;
        if !with_value(
            upload.1,
            "path",
            &format!("${{{{ runner.temp }}}}/{output}/"),
        )? || !with_value(upload.1, "if-no-files-found", "error")?
            || upload.0 <= seal
        {
            return Err(format!(
                "{output} evidence requires its own prior seal and exact path"
            ));
        }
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
    expect(
        aggregate,
        "runs-on",
        crate::workflow_structure::workflow_profile::PROFILE
            .platform("x86_64-unknown-linux-gnu")
            .runner_image
            .as_str(),
    )?;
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
            (
                "INPUT_SOURCE_ONLY_RELEASE_BRANCH",
                "${{ github.event.inputs.source_only_release_branch || 'false' }}",
            ),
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
    expect(
        consumer,
        "runs-on",
        crate::workflow_structure::workflow_profile::PROFILE
            .platform("x86_64-unknown-linux-gnu")
            .runner_image
            .as_str(),
    )?;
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
