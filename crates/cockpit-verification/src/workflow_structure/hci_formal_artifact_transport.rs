use super::*;

const READ_TOKEN: &str = "${{ secrets.AI_COCKPIT_PROOF_REVIEW_AUTHORITY_READ_TOKEN }}";
const TOKEN_PRESENT: &str = "${{ secrets.AI_COCKPIT_PROOF_REVIEW_AUTHORITY_READ_TOKEN != '' }}";
const PIN_FIELDS: [(&str, &str, &str, &str); 5] = [
    (
        "HCI_AUTHORITY_REPOSITORY",
        "authority_repository",
        "AI_COCKPIT_PROOF_REVIEW_AUTHORITY_REPOSITORY",
        "proof_review_authority_repository",
    ),
    (
        "HCI_AUTHORITY_RUN_ID",
        "authority_run_id",
        "AI_COCKPIT_PROOF_REVIEW_AUTHORITY_RUN_ID",
        "proof_review_authority_run_id",
    ),
    (
        "HCI_AUTHORITY_ARTIFACT_ID",
        "authority_artifact_id",
        "AI_COCKPIT_PROOF_REVIEW_AUTHORITY_ARTIFACT_ID",
        "proof_review_authority_artifact_id",
    ),
    (
        "HCI_AUTHORITY_ARCHIVE_SHA256",
        "authority_archive_sha256",
        "AI_COCKPIT_PROOF_REVIEW_AUTHORITY_ARCHIVE_SHA256",
        "proof_review_authority_archive_sha256",
    ),
    (
        "HCI_TRUST_MANIFEST_SHA256",
        "trust_manifest_sha256",
        "AI_COCKPIT_PROOF_REVIEW_TRUST_MANIFEST_SHA256",
        "proof_review_trust_sha256",
    ),
];

pub(super) fn output(prefix: &str, field: &str) -> String {
    format!("${{{{ steps.{prefix}.outputs.{field} }}}}")
}

fn job_output(job: &str, field: &str) -> String {
    format!("${{{{ needs.{job}.outputs.{field} }}}}")
}

fn exact_env(step: &Fields<'_>, expected: &[(&str, String)]) -> Result<(), String> {
    let references = expected
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect::<Vec<_>>();
    exact_pairs(child_map(step, "env")?, &references)
}

pub(super) fn early_outputs(outputs: &Fields<'_>, step: &str) -> Result<(), String> {
    for (_, field, _, job_field) in PIN_FIELDS {
        required_scalar(outputs, job_field, &output(step, field))?;
    }
    required_scalar(
        outputs,
        "proof_review_transport_sha256",
        &output(step, "transport_binding_sha256"),
    )
}

pub(super) fn package_env(
    step: &Fields<'_>,
    prefix: &str,
    extra: &[(&str, &str)],
) -> Result<(), String> {
    let config = format!("{prefix}_config");
    let mut expected = extra
        .iter()
        .map(|(key, value)| (*key, (*value).to_owned()))
        .collect::<Vec<_>>();
    expected.extend(
        PIN_FIELDS
            .iter()
            .map(|(key, field, _, _)| (*key, output(&config, field))),
    );
    expected.push((
        "HCI_EXPECTED_TRANSPORT_SHA256",
        output(&config, "transport_binding_sha256"),
    ));
    expected.extend([
        ("CARGO_PROFILE_DEV_DEBUG", "0".into()),
        ("CARGO_PROFILE_TEST_DEBUG", "0".into()),
    ]);
    exact_env(step, &expected)
}

pub(super) struct Stage<'a> {
    pub(super) prefix: &'a str,
    pub(super) source_path: &'a str,
    pub(super) target_dir: Option<&'a str>,
    pub(super) condition: Option<&'a str>,
    pub(super) early_job: Option<&'a str>,
}

pub(super) fn check(steps: &[Node<'_>], stage: Stage<'_>) -> Result<(usize, usize), String> {
    let config_id = format!("{}_config", stage.prefix);
    let download_id = format!("{}_download", stage.prefix);
    let (config_index, config) = unique_step(
        steps,
        "exact external trust artifact configuration",
        |step| Ok(scalar(step, "id")? == Some(config_id.as_str())),
    )?;
    exact_keys(
        config,
        &["name", "id", "timeout-minutes", "shell", "env", "run"],
        &["if"],
    )?;
    exact_optional_scalar(config, "if", stage.condition)?;
    required_scalar(
        config,
        "timeout-minutes",
        &hci_formal_budget::proof_review_trust_preflight_budget()
            .1
            .to_string(),
    )?;
    required_scalar(config, "shell", "bash")?;
    let target = stage
        .target_dir
        .map(|dir| format!(r#" --target-dir "$RUNNER_TEMP/{dir}""#))
        .unwrap_or_default();
    let phase = if stage.early_job.is_some() {
        "final"
    } else {
        "initial"
    };
    let command = format!(
        r#"cargo run --locked --quiet --manifest-path tests/ci/gate-plan-artifact/Cargo.toml{target} --bin cockpit-hci-formal -- --proof-review-transport-config "$HCI_SOURCE" {phase}"#
    );
    required_scalar(config, "run", &command)?;
    let mut expected = vec![("HCI_SOURCE", stage.source_path.into())];
    expected.extend(PIN_FIELDS.iter().map(|(key, _, variable, job_field)| {
        (
            *key,
            match stage.early_job {
                Some(job) => job_output(job, job_field),
                None => format!("${{{{ vars.{variable} }}}}"),
            },
        )
    }));
    if let Some(job) = stage.early_job {
        expected.push((
            "HCI_EXPECTED_TRANSPORT_SHA256",
            job_output(job, "proof_review_transport_sha256"),
        ));
    }
    expected.extend([
        ("HCI_AUTHORITY_TOKEN_PRESENT", TOKEN_PRESENT.into()),
        ("CARGO_PROFILE_DEV_DEBUG", "0".into()),
        ("CARGO_PROFILE_TEST_DEBUG", "0".into()),
    ]);
    exact_env(config, &expected)?;
    let (download_index, download) = unique_step(
        steps,
        "exact immutable external trust artifact download",
        |step| Ok(scalar(step, "id")? == Some(download_id.as_str())),
    )?;
    exact_keys(
        download,
        &["name", "id", "timeout-minutes", "uses", "with"],
        &["if"],
    )?;
    exact_optional_scalar(download, "if", stage.condition)?;
    required_scalar(download, "timeout-minutes", "5")?;
    let download_action =
        crate::action_runtime_policy::approved_action_reference("actions/download-artifact")
            .ok_or("external proof review download action is not registered")?;
    required_scalar(download, "uses", &download_action)?;
    if !crate::action_runtime_policy::has_approved_action_pin(&download_action) {
        return Err("external proof review download action pin is not approved".into());
    }
    exact_inputs(
        download,
        &[
            ("github-token", READ_TOKEN),
            ("repository", &output(&config_id, "authority_repository")),
            ("run-id", &output(&config_id, "authority_run_id")),
            ("artifact-ids", &output(&config_id, "authority_artifact_id")),
            ("path", "${{ runner.temp }}/cockpit-proof-review-download"),
            ("skip-decompress", "true"),
            ("digest-mismatch", "error"),
        ],
    )?;
    if config_index + 1 != download_index {
        return Err(
            "authority artifact configuration must gate the exact next download step".into(),
        );
    }
    Ok((config_index, download_index))
}

#[cfg(test)]
pub(super) fn check_mutations(source: &str, route: Route, base: &str) {
    use super::tests::change_step;
    use crate::workflow_structure::test_fixtures::replace;
    for phase in ["transport", "final_transport"] {
        let download_step = format!(
            "      - name: Download exact immutable external proof review ZIP\n        id: {base}_proof_review_{phase}_download\n"
        );
        let config_step = format!(
            "      - name: Validate exact external proof review artifact transport\n        id: {base}_proof_review_{phase}_config\n"
        );
        for mutation in [
            change_step(source, &config_step, |_| String::new()),
            change_step(source, &download_step, |_| String::new()),
            change_step(source, &download_step, |step| {
                replace(step, "skip-decompress: true", "skip-decompress: false")
            }),
            change_step(source, &download_step, |step| {
                replace(step, "digest-mismatch: error", "digest-mismatch: warn")
            }),
            change_step(source, &download_step, |step| {
                replace(
                    step,
                    "${{ secrets.AI_COCKPIT_PROOF_REVIEW_AUTHORITY_READ_TOKEN }}",
                    "${{ github.token }}",
                )
            }),
            change_step(source, &download_step, |step| {
                replace(
                    step,
                    &output(
                        &format!("{base}_proof_review_{phase}_config"),
                        "authority_artifact_id",
                    ),
                    "123",
                )
            }),
            change_step(source, &download_step, |step| {
                replace(
                    step,
                    &output(
                        &format!("{base}_proof_review_{phase}_config"),
                        "authority_run_id",
                    ),
                    "123",
                )
            }),
            change_step(source, &download_step, |step| {
                replace(
                    step,
                    &output(
                        &format!("{base}_proof_review_{phase}_config"),
                        "authority_repository",
                    ),
                    "candidate/project",
                )
            }),
        ] {
            assert!(route.check(&mutation).is_err());
        }
    }
}
