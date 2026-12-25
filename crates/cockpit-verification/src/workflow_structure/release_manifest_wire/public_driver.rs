use super::{
    Fields, WORKFLOW_SHA, action, checkout, disallow, exact, expect, job_dependencies, map, node,
    ordered, ordinary, paths, run, step, value,
};

const OUTPUT: &str = "needs.public_acceptance_driver.outputs.";
const DESTINATION: &str = "${{ runner.temp }}/public-release-driver-download";
const TARGET: &str = "${{ runner.temp }}/release-public-driver";
const SOURCE: &str = "target/release-public-driver-source";
const BUILD: &str = r#"cargo build --locked --release --manifest-path target/release-public-driver-source/tests/ci/gate-plan-artifact/Cargo.toml --bin cockpit-ci-release-close --bin cockpit-ci-verify-release-helper"#;
const SEAL: &str = r#""$RUNNER_TEMP/release-public-driver/release/cockpit-ci-verify-release-helper" seal-public-driver"#;
const SUM: &str = r#"/usr/bin/sha256sum --strict --check "{0}""#;
const BINARIES: [(&str, &str, &str); 2] = [
    ("verify", "cockpit-ci-verify-release-helper", "sha256"),
    ("close", "cockpit-ci-release-close", "close_sha256"),
];
const INSTALL_REQUIRED: &[&str] = &[
    "build",
    "post_release_helper",
    "public_acceptance_driver",
    "publish_handoff",
    "release_input_preflight",
];

fn checks() -> Vec<(String, Option<&'static str>, String)> {
    let mut checks = vec![(
        "missing_public_driver".into(),
        None,
        "/usr/bin/false".into(),
    )];
    for (role, binary, checksum) in BINARIES {
        let download = format!("$RUNNER_TEMP/public-release-driver-download/{binary}");
        checks.extend([
            (format!("public_{role}_driver_source_mode"), None, format!(r#"/usr/bin/test -f "{download}" -a ! -L "{download}""#)),
            (format!("verify_public_{role}_driver"), Some(SUM), format!("${{{{ {OUTPUT}{checksum} }}}}  {DESTINATION}/{binary}")),
            (format!("install_public_{role}_driver"), None, format!(r#"/usr/bin/install -D -m 0500 -- "{download}" "$RUNNER_TEMP/release-public-driver/release/{binary}""#)),
        ]);
    }
    checks
}

pub(super) fn native_launch(
    job: &str,
    id: &str,
    shell: Option<&str>,
    source: &str,
) -> Option<Result<(), String>> {
    if job != "adopter_acceptance" {
        return None;
    }
    let (_, required_shell, command) = checks().into_iter().find(|(step, _, _)| step == id)?;
    Some(if required_shell == shell && command == source.trim() {
        Ok(())
    } else {
        Err(format!("{id} must use the exact public driver bootstrap"))
    })
}

pub(super) fn validate(jobs: &Fields<'_>) -> Result<(), String> {
    let (producer, steps) = job_dependencies(
        jobs,
        "public_acceptance_driver",
        &["release_input_preflight"],
    )?;
    expect(
        producer,
        "runs-on",
        crate::workflow_structure::workflow_profile::PROFILE
            .platform("x86_64-unknown-linux-gnu")
            .runner_image
            .as_str(),
    )?;
    let mode = "needs.release_input_preflight.outputs.plan_mode";
    let condition = [
        "normal_release",
        "source_only_release",
        "post_release_acceptance",
        "independent_public_acceptance",
    ]
    .map(|value| format!("{mode} == '{value}'"))
    .join(" || ");
    if !node(producer, "if")?
        .scalar()?
        .split_ascii_whitespace()
        .eq(condition.split_ascii_whitespace())
    {
        return Err(
            "public driver producer modes must match public acceptance and recovery".into(),
        );
    }
    exact(map(producer, "permissions")?, &[("contents", "read")])?;
    let outputs = map(producer, "outputs")?;
    expect(
        outputs,
        "artifact_id",
        "${{ steps.upload_public_driver.outputs.artifact-id }}",
    )?;
    for field in [
        "workflow_revision",
        "run_id",
        "attempt",
        "sha256",
        "close_sha256",
    ] {
        expect(
            outputs,
            field,
            &format!("${{{{ steps.seal_public_driver.outputs.{field} }}}}"),
        )?;
    }
    let source = checkout(steps, SOURCE, WORKFLOW_SHA, false)?;
    let build = run(steps, BUILD)?;
    let seal = run(steps, SEAL)?;
    let upload = step(steps, "sealed public driver upload", |fields| {
        value(fields, "id", "upload_public_driver")
    })?;
    for (_, step) in [source, build, seal, upload] {
        ordinary(step)?;
    }
    expect(source.1, "id", "public_driver_source")?;
    exact(map(build.1, "env")?, &[("CARGO_TARGET_DIR", TARGET)])?;
    expect(seal.1, "id", "seal_public_driver")?;
    exact(
        map(seal.1, "env")?,
        &[(
            "WORKFLOW_CHECKOUT",
            "${{ steps.public_driver_source.outputs.commit }}",
        )],
    )?;
    action(upload.1, "actions/upload-artifact")?;
    let upload_inputs = map(upload.1, "with")?;
    expect(
        upload_inputs,
        "name",
        "release-public-driver-${{ github.run_id }}-${{ github.run_attempt }}",
    )?;
    expect(upload_inputs, "if-no-files-found", "error")?;
    expect(upload_inputs, "retention-days", "30")?;
    paths(
        upload.1,
        &[
            "${{ runner.temp }}/release-public-driver/release/cockpit-ci-verify-release-helper",
            "${{ runner.temp }}/release-public-driver/release/cockpit-ci-release-close",
        ],
    )?;
    ordered(&[source.0, build.0, seal.0, upload.0])?;
    public_contract::verify(jobs)?;
    consumer(
        jobs,
        "adopter_acceptance",
        INSTALL_REQUIRED,
        &[
            "restore-public-handoff",
            "restore-public-install",
            "restore-selected-handoff",
            "restore-public-upgrade",
            "select-public-pair",
            "run-public-pair",
        ],
    )
}

#[path = "public_pair_contract.rs"]
mod public_contract;

fn consumer(
    jobs: &Fields<'_>,
    name: &str,
    needs: &[&str],
    operations: &[&str],
) -> Result<(), String> {
    let (consumer, steps) = job_dependencies(jobs, name, needs)?;
    expect(
        consumer,
        "runs-on",
        crate::workflow_structure::workflow_profile::PROFILE
            .platform("x86_64-unknown-linux-gnu")
            .runner_image
            .as_str(),
    )?;
    if !node(consumer, "if")?
        .scalar()?
        .split_ascii_whitespace()
        .take(5)
        .eq(
            "always() && needs.public_acceptance_driver.result == 'success'"
                .split_ascii_whitespace(),
        )
    {
        return Err(format!(
            "{name} must wait for a successful public driver producer"
        ));
    }
    let download = step(steps, "same-run public driver download", |fields| {
        value(fields, "id", "download_public_driver")
    })?;
    action(download.1, "actions/download-artifact")?;
    disallow(download.1, &["continue-on-error"])?;
    let condition = format!(
        "{OUTPUT}run_id == github.run_id && {OUTPUT}workflow_revision == github.workflow_sha && {OUTPUT}attempt != '' && fromJSON({OUTPUT}attempt) > 0 && fromJSON({OUTPUT}attempt) <= fromJSON(github.run_attempt) && {OUTPUT}artifact_id != ''"
    );
    if !node(download.1, "if")?
        .scalar()?
        .split_ascii_whitespace()
        .eq(condition.split_ascii_whitespace())
    {
        return Err(format!(
            "{name} must download the exact same-run public driver revision and producing attempt"
        ));
    }
    let artifact = format!("${{{{ {OUTPUT}artifact_id }}}}");
    exact(
        map(download.1, "with")?,
        &[("artifact-ids", &artifact), ("path", DESTINATION)],
    )?;
    let mut positions = vec![download.0];
    for (id, shell, command) in checks() {
        let (index, fields) = step(steps, &id, |fields| value(fields, "id", &id))?;
        disallow(fields, &["continue-on-error", "working-directory", "uses"])?;
        if id == "missing_public_driver" {
            expect(
                fields,
                "if",
                "steps.download_public_driver.outcome != 'success'",
            )?;
        } else {
            disallow(fields, &["if"])?;
        }
        match shell {
            Some(required) => expect(fields, "shell", required)?,
            None => disallow(fields, &["shell"])?,
        }
        if node(fields, "run")?.scalar()?.trim() != command {
            return Err(format!(
                "{name}/{id} must use the exact public driver bootstrap"
            ));
        }
        positions.push(index);
    }
    for operation in operations {
        let binary = if *operation == "run-public-pair" {
            "cockpit-ci-verify-release-helper"
        } else {
            "cockpit-ci-release-close"
        };
        let (index, fields) = run(
            steps,
            &format!(r#""$RUNNER_TEMP/release-public-driver/release/{binary}" {operation}"#),
        )?;
        if !matches!(
            *operation,
            "restore-public-install"
                | "restore-selected-handoff"
                | "restore-public-upgrade"
                | "select-public-pair"
        ) {
            disallow(fields, &["continue-on-error"])?;
        }
        positions.push(index);
    }
    if steps.iter().enumerate().any(|(index, step)| {
        step.map().is_ok_and(|fields| fields.contains_key("run")) && !positions.contains(&index)
    }) {
        return Err(format!(
            "{name} must not rebuild or use an alternate public driver"
        ));
    }
    ordered(&positions)
}

#[cfg(test)]
#[test]
fn public_acceptance_driver_rejects_alien_run_revision_attempt_or_digest() {
    crate::workflow_structure::test_fixtures::for_each_line_ending(
        include_str!("../../../../../.github/workflows/release.yml"),
        check_public_acceptance_mutations,
    );
}

#[cfg(test)]
fn check_public_acceptance_mutations(source: &str) {
    use crate::workflow_structure::test_fixtures::replace_between;

    super::validate_release_manifest_wiring(source).unwrap();

    let shortened = replace_between(
        source,
        "\n  public_acceptance_driver:\n",
        "\n  adopter_acceptance:\n",
        "retention-days: 30",
        "retention-days: 7",
    );
    assert!(super::validate_release_manifest_wiring(&shortened).is_err());

    for (original, altered) in [
        (
            "outputs.run_id == github.run_id",
            "outputs.run_id != github.run_id",
        ),
        (
            "outputs.workflow_revision == github.workflow_sha",
            "outputs.workflow_revision != github.workflow_sha",
        ),
        (
            "<= fromJSON(github.run_attempt)",
            "> fromJSON(github.run_attempt)",
        ),
        ("outputs.close_sha256 }}", "outputs.sha256 }}"),
        (
            "steps.upload_public_install.outcome == 'success'",
            "steps.upload_public_upgrade.outcome == 'success'",
        ),
        (
            "steps.restore_public_upgrade.outcome == 'success'",
            "steps.restore_public_install.outcome == 'success'",
        ),
        (
            "path: ${{ runner.temp }}/release-adopter-upgrade/",
            "path: ${{ runner.temp }}/release-adopter-acceptance/",
        ),
        ("outputs.artifact_id }}", "outputs.run_id }}"),
    ] {
        let changed = replace_between(
            source,
            "\n  adopter_acceptance:\n",
            "\n  release_close:\n",
            original,
            altered,
        );
        assert!(
            super::validate_release_manifest_wiring(&changed).is_err(),
            "{altered} unexpectedly passed"
        );
    }
}
