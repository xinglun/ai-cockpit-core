use super::{Node, RepositoryGateDispatch, parse, validate_defaults};
use std::{borrow::Cow, collections::BTreeMap};

#[path = "../../../../tests/ci/hci_formal_budget.rs"]
mod hci_formal_budget;

#[path = "hci_formal_artifact_transport.rs"]
mod artifact_transport;
#[path = "independent_release_native.rs"]
pub(super) mod independent_release_native;

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

const ACTION: &str = "./.github/actions/hci-formal";
const ADMISSION_COMMAND: &str = r#"cargo run --locked --manifest-path tests/ci/gate-plan-artifact/Cargo.toml --bin cockpit-hci-formal -- --proof-review-admission "$HCI_SOURCE" "$HCI_REVISION" "$HCI_ROUTE""#;
const ADMISSION_REPORT: &str =
    "hci-proof-review-admission-${{ github.run_id }}-${{ github.run_attempt }}";

const UPLOAD: &str = "actions/upload-artifact@";
const REPORT: &str = "hci-governance-proof";
const RAW_REPORT: &str = "hci-governance-proof-raw-${{ github.run_attempt }}";
const QUALITY_IF: &str = "always() && !cancelled() && needs.route.result == 'success'";

#[derive(Clone, Copy)]
enum Route {
    Quality,
    Release,
}

impl Route {
    fn trust_output(self) -> &'static str {
        match self {
            Self::Quality => "${{ needs.route.outputs.proof_review_trust_sha256 }}",
            Self::Release => {
                "${{ needs.release_input_preflight.outputs.proof_review_trust_sha256 }}"
            }
        }
    }

    fn transport_output(self) -> &'static str {
        match self {
            Self::Quality => "${{ needs.route.outputs.proof_review_transport_sha256 }}",
            Self::Release => {
                "${{ needs.release_input_preflight.outputs.proof_review_transport_sha256 }}"
            }
        }
    }

    fn check_early(self, root: &Fields<'_>) -> Result<usize, String> {
        let (job_name, id, target_dir, condition) = match self {
            Self::Quality => (
                "route",
                "quality_proof_review_trust_preflight",
                "ci-route-tools",
                None,
            ),
            Self::Release => (
                "release_input_preflight",
                "release_proof_review_trust_preflight",
                "release-preflight-driver",
                Some(
                    "steps.resolve.outputs.plan_mode == 'normal_release' || steps.resolve.outputs.plan_mode == 'source_only_release'",
                ),
            ),
        };
        let job = child_map(child_map(root, "jobs")?, job_name)?;
        validate_defaults(job)?;
        absent(job, "continue-on-error")?;
        required_scalar(job, "timeout-minutes", "60")?;
        let outputs = child_map(job, "outputs")?;
        artifact_transport::early_outputs(outputs, id)?;
        let steps = child(job, "steps")?.seq()?;
        let prefix = match self {
            Self::Quality => "quality_proof_review_transport",
            Self::Release => "release_proof_review_transport",
        };
        let (config_index, download_index) = artifact_transport::check(
            steps,
            artifact_transport::Stage {
                prefix,
                source_path: "${{ github.workspace }}",
                target_dir: Some(target_dir),
                condition,
                early_job: None,
            },
        )?;
        let (index, step) = unique_step(steps, "early proof review trust availability", |step| {
            Ok(scalar(step, "id")? == Some(id))
        })?;
        exact_keys(
            step,
            &["name", "id", "timeout-minutes", "shell", "env", "run"],
            &["if"],
        )?;
        exact_optional_scalar(step, "if", condition)?;
        required_scalar(step, "shell", "bash")?;
        required_scalar(
            step,
            "timeout-minutes",
            &hci_formal_budget::proof_review_trust_preflight_budget()
                .1
                .to_string(),
        )?;
        required_scalar(
            step,
            "run",
            &format!(
                r#"cargo run --locked --quiet --manifest-path tests/ci/gate-plan-artifact/Cargo.toml --target-dir "$RUNNER_TEMP/{target_dir}" --bin cockpit-hci-formal -- --proof-review-trust-preflight "$GITHUB_WORKSPACE""#
            ),
        )?;
        artifact_transport::package_env(step, prefix, &[])?;
        if download_index + 1 != index {
            return Err("early proof review package validation must immediately consume the pinned authority ZIP".into());
        }
        match self {
            Self::Quality => {
                let (source_precheck, _) = unique_step(
                    steps,
                    "candidate source precheck",
                    |step| {
                        Ok(scalar(step, "run")?
                            == Some(
                                r#"cargo run --locked --offline --quiet --manifest-path tests/ci/repository-prechecks/Cargo.toml -- source-only --repo "$GITHUB_WORKSPACE""#,
                            ))
                    },
                )?;
                let (runtime, _) =
                    unique_step(steps, "native route runtime compilation", |step| {
                        Ok(scalar(step, "id")? == Some("route_runtime"))
                    })?;
                if !(source_precheck < config_index && index < runtime) {
                    return Err("early proof review trust availability must precede route runtime and native fanout".into());
                }
            }
            Self::Release => {
                let (resolve, _) = unique_step(steps, "typed release plan resolution", |step| {
                    Ok(scalar(step, "id")? == Some("resolve"))
                })?;
                if resolve + 1 != config_index {
                    return Err("early proof review trust availability must follow typed ReleasePlan before native fanout".into());
                }
            }
        }
        Ok(index)
    }

    fn check(self, source: &str) -> Result<(), String> {
        let (dispatch, job_if, source_path, revision, route, report, step_if) = match self {
            Self::Quality => (
                RepositoryGateDispatch::Ci,
                QUALITY_IF,
                "${{ github.workspace }}",
                "${{ steps.quality_route.outputs.tested_revision }}",
                "quality",
                "target/hci-governance-proof.json",
                None,
            ),
            Self::Release => (
                RepositoryGateDispatch::Release,
                independent_release_native::SOURCE_IF,
                "${{ github.workspace }}/release-source",
                "${{ needs.release_preflight.outputs.source_revision }}",
                "release",
                "release-source/target/hci-governance-proof.json",
                None,
            ),
        };
        let job_name = dispatch.job();
        let parsed = parse(source)?;
        let root = parsed.map()?;
        validate_defaults(root)?;
        self.check_early(root)?;
        let job = child_map(child_map(root, "jobs")?, job_name)?;
        validate_defaults(job)?;
        let needs = child(job, "needs")?;
        let deps_ok = match self {
            Self::Quality => needs.seq().is_ok_and(|dependencies| {
                dependencies
                    .iter()
                    .map(Node::scalar)
                    .eq([Ok("route"), Ok("platform-impact")])
            }),
            Self::Release => {
                let deps = needs
                    .seq()?
                    .iter()
                    .map(Node::scalar)
                    .collect::<Result<Vec<_>, _>>()?;
                deps == [
                    "release_input_preflight",
                    "release_preflight",
                    "native_release_quality",
                ]
            }
        };
        if !deps_ok
            || scalar(job, "runs-on")?
                != Some(
                    crate::workflow_structure::workflow_profile::PROFILE
                        .platform("x86_64-unknown-linux-gnu")
                        .runner_image
                        .as_str(),
                )
            || !scalar(job, "if")?.is_some_and(|condition| {
                condition
                    .split_ascii_whitespace()
                    .eq(job_if.split_ascii_whitespace())
            })
            || job.contains_key("strategy")
            || job.contains_key("continue-on-error")
        {
            return Err(format!(
                "{job_name}: HCI requires the existing eligible Linux x64 job"
            ));
        }
        let steps = child(job, "steps")?.seq()?;
        let (gate_index, gate) = dispatch.find_in_steps(steps)?;
        exact_optional_scalar(
            gate,
            "if",
            match self {
                Self::Quality => None,
                Self::Release => None,
            },
        )?;
        absent(gate, "continue-on-error")?;
        let admission_id = match self {
            Self::Quality => "quality_proof_review_admission",
            Self::Release => "release_proof_review_admission",
        };
        let prefix = format!("{route}_proof_review_final_transport");
        let early_job = match self {
            Self::Quality => "route",
            Self::Release => "release_input_preflight",
        };
        let (config_index, download_index) = artifact_transport::check(
            steps,
            artifact_transport::Stage {
                prefix: &prefix,
                source_path,
                target_dir: None,
                condition: None,
                early_job: Some(early_job),
            },
        )?;
        let (admission_index, admission) = unique_step(
            steps,
            "mandatory independent proof review admission",
            |step| Ok(scalar(step, "id")? == Some(admission_id)),
        )?;
        exact_keys(
            admission,
            &["name", "id", "timeout-minutes", "shell", "env", "run"],
            &[],
        )?;
        required_scalar(admission, "shell", "bash")?;
        required_scalar(
            admission,
            "timeout-minutes",
            &hci_formal_budget::proof_review_admission_budget()
                .1
                .to_string(),
        )?;
        required_scalar(admission, "run", ADMISSION_COMMAND)?;
        artifact_transport::package_env(
            admission,
            &prefix,
            &[
                ("HCI_SOURCE", source_path),
                ("HCI_REVISION", revision),
                ("HCI_ROUTE", route),
            ],
        )?;
        let (admission_upload_index, upload) =
            unique_step(steps, "mandatory proof review admission receipt", |step| {
                step.get("with")
                    .map(|with| Ok(scalar(with.map()?, "name")? == Some(ADMISSION_REPORT)))
                    .transpose()
                    .map(|matched| matched.unwrap_or(false))
            })?;
        exact_keys(upload, &["name", "uses", "with"], &[])?;
        let uses = scalar(upload, "uses")?.unwrap_or("");
        if !uses.starts_with(UPLOAD) || !crate::action_runtime_policy::has_approved_action_pin(uses)
        {
            return Err(
                "proof review admission receipt must use the approved artifact uploader".into(),
            );
        }
        exact_inputs(
            upload,
            &[
                ("name", ADMISSION_REPORT),
                (
                    "path",
                    "${{ runner.temp }}/cockpit-proof-review-admission.json",
                ),
                ("if-no-files-found", "error"),
                ("retention-days", "7"),
            ],
        )?;
        let (proof_index, proof) = unique_step(steps, "formal HCI action", |step| {
            Ok(scalar(step, "uses")? == Some(ACTION))
        })?;
        let proof_id = match self {
            Self::Quality => "quality_hci_proof",
            Self::Release => "release_hci_proof",
        };
        exact_keys(
            proof,
            &["name", "id", "timeout-minutes", "uses", "with"],
            &["if"],
        )?;
        required_scalar(proof, "id", proof_id)?;
        unique_step(steps, &format!("{proof_id} step ID"), |step| {
            Ok(scalar(step, "id")? == Some(proof_id))
        })?;
        exact_optional_scalar(proof, "if", step_if)?;
        required_scalar(
            proof,
            "timeout-minutes",
            &hci_formal_budget::formal_proof_budget().1.to_string(),
        )?;
        exact_inputs(
            proof,
            &[
                ("source-directory", source_path),
                ("tested-revision", revision),
                ("route", route),
                (
                    "review-admission-sha256",
                    &format!("${{{{ steps.{admission_id}.outputs.receipt_sha256 }}}}"),
                ),
                ("trust-manifest-sha256", self.trust_output()),
                ("transport-binding-sha256", self.transport_output()),
            ],
        )?;
        let (report_index, artifact) = unique_step(steps, "mandatory HCI proof report", |step| {
            step.get("with")
                .map(|with| Ok(scalar(with.map()?, "name")? == Some(REPORT)))
                .transpose()
                .map(|matched| matched.unwrap_or(false))
        })?;
        exact_keys(artifact, &["name", "uses", "with"], &["if"])?;
        exact_optional_scalar(artifact, "if", step_if)?;
        let uses = scalar(artifact, "uses")?.unwrap_or("");
        if !uses.starts_with(UPLOAD) || !crate::action_runtime_policy::has_approved_action_pin(uses)
        {
            return Err(
                "mandatory HCI proof report must use the approved artifact uploader".into(),
            );
        }
        exact_inputs(
            artifact,
            &[
                ("name", REPORT),
                ("path", report),
                ("if-no-files-found", "error"),
                ("retention-days", "7"),
            ],
        )?;
        let (raw_index, upload) = unique_step(steps, "raw proof artifact", |step| {
            step.get("with")
                .map(|with| Ok(scalar(with.map()?, "name")? == Some(RAW_REPORT)))
                .transpose()
                .map(|matched| matched.unwrap_or(false))
        })?;
        exact_keys(upload, &["name", "if", "uses", "with"], &[])?;
        required_scalar(
            upload,
            "if",
            &format!(
                "always() && (steps.{proof_id}.outcome == 'success' || steps.{proof_id}.outcome == 'failure' || steps.{proof_id}.outcome == 'cancelled')"
            ),
        )?;
        let uses = scalar(upload, "uses")?.unwrap_or("");
        if !uses.starts_with(UPLOAD) || !crate::action_runtime_policy::has_approved_action_pin(uses)
        {
            return Err("raw HCI proof evidence must use the approved artifact uploader".into());
        }
        exact_inputs(
            upload,
            &[
                ("name", RAW_REPORT),
                ("path", "${{ runner.temp }}/cockpit-hci-proof-evidence"),
                ("if-no-files-found", "error"),
                ("retention-days", "7"),
            ],
        )?;
        let release_join = match self {
            Self::Quality => gate_index,
            Self::Release => independent_release_native::validate(root)?,
        };
        if !(gate_index <= release_join
            && release_join < config_index
            && download_index + 1 == admission_index
            && admission_index + 1 == admission_upload_index
            && admission_upload_index + 1 == proof_index
            && proof_index + 1 == report_index
            && report_index + 1 == raw_index)
        {
            return Err(
                "HCI proof must follow native gates and hand off its report immediately".into(),
            );
        }
        Ok(())
    }
}

fn child<'tree, 'source>(
    fields: &'tree Fields<'source>,
    key: &str,
) -> Result<&'tree Node<'source>, String> {
    fields
        .get(key)
        .ok_or_else(|| format!("required HCI field {key} is missing"))
}

fn child_map<'tree, 'source>(
    fields: &'tree Fields<'source>,
    key: &str,
) -> Result<&'tree Fields<'source>, String> {
    child(fields, key)?.map()
}

fn scalar<'tree>(fields: &'tree Fields<'_>, key: &str) -> Result<Option<&'tree str>, String> {
    fields.get(key).map(Node::scalar).transpose()
}

fn exact_optional_scalar(
    fields: &Fields<'_>,
    key: &str,
    expected: Option<&str>,
) -> Result<(), String> {
    if scalar(fields, key)? != expected {
        return Err(format!(
            "HCI field {key} does not match the registered route"
        ));
    }
    Ok(())
}

fn required_scalar(fields: &Fields<'_>, key: &str, expected: &str) -> Result<(), String> {
    exact_optional_scalar(fields, key, Some(expected))
}

fn absent(fields: &Fields<'_>, key: &str) -> Result<(), String> {
    if fields.contains_key(key) {
        return Err(format!("HCI enforcement disallows {key}"));
    }
    Ok(())
}

fn exact_keys(fields: &Fields<'_>, required: &[&str], optional: &[&str]) -> Result<(), String> {
    if required.iter().any(|key| !fields.contains_key(*key))
        || fields
            .keys()
            .any(|key| !required.contains(&key.as_ref()) && !optional.contains(&key.as_ref()))
    {
        return Err("HCI step contains a missing or unregistered field".into());
    }
    Ok(())
}

fn exact_inputs(fields: &Fields<'_>, expected: &[(&str, &str)]) -> Result<(), String> {
    exact_pairs(child_map(fields, "with")?, expected)
}

fn exact_pairs(fields: &Fields<'_>, expected: &[(&str, &str)]) -> Result<(), String> {
    if fields.len() != expected.len() {
        return Err("HCI binding has an unexpected number of fields".into());
    }
    for (key, value) in expected {
        required_scalar(fields, key, value)?;
    }
    Ok(())
}

fn unique_step<'tree, 'source>(
    steps: &'tree [Node<'source>],
    purpose: &str,
    matches: impl FnMut(&Fields<'source>) -> Result<bool, String>,
) -> Result<(usize, &'tree Fields<'source>), String> {
    super::step_selection::unique_step(
        steps,
        matches,
        || format!("missing {purpose}"),
        || format!("multiple steps claim {purpose}"),
    )
}

fn check_action(source: &str) -> Result<(), String> {
    let parsed = parse(source)?;
    let root = parsed.map()?;
    exact_keys(root, &["name", "description", "inputs", "runs"], &[])?;
    let inputs = child_map(root, "inputs")?;
    exact_keys(
        inputs,
        &[
            "source-directory",
            "tested-revision",
            "route",
            "review-admission-sha256",
            "trust-manifest-sha256",
            "transport-binding-sha256",
        ],
        &[],
    )?;
    for input in inputs.values() {
        let fields = input.map()?;
        exact_keys(fields, &["description", "required"], &[])?;
        required_scalar(fields, "required", "true")?;
    }
    let runs = child_map(root, "runs")?;
    exact_keys(runs, &["using", "steps"], &[])?;
    required_scalar(runs, "using", "composite")?;
    let [step] = child(runs, "steps")?.seq()? else {
        return Err("HCI action must dispatch exactly one formal verifier".into());
    };
    let step = step.map()?;
    exact_keys(step, &["name", "shell", "env", "run"], &[])?;
    required_scalar(step, "shell", "bash")?;
    required_scalar(
        step,
        "run",
        r#"cargo run --locked --manifest-path "$GITHUB_ACTION_PATH/../../../tests/ci/gate-plan-artifact/Cargo.toml" --bin cockpit-hci-formal -- "$HCI_SOURCE" "$HCI_REVISION" "$HCI_ROUTE""#,
    )?;
    exact_pairs(
        child_map(step, "env")?,
        &[
            ("HCI_SOURCE", "${{ inputs.source-directory }}"),
            ("HCI_REVISION", "${{ inputs.tested-revision }}"),
            ("HCI_ROUTE", "${{ inputs.route }}"),
            (
                "HCI_REVIEW_ADMISSION_SHA256",
                "${{ inputs.review-admission-sha256 }}",
            ),
            (
                "HCI_TRUST_MANIFEST_SHA256",
                "${{ inputs.trust-manifest-sha256 }}",
            ),
            (
                "HCI_EXPECTED_TRANSPORT_SHA256",
                "${{ inputs.transport-binding-sha256 }}",
            ),
            ("CARGO_PROFILE_DEV_DEBUG", "0"),
            ("CARGO_PROFILE_TEST_DEBUG", "0"),
        ],
    )
}

pub(super) fn validated_release_early_end(root: &Fields<'_>) -> Result<usize, String> {
    Route::Release.check_early(root)
}

pub fn validate_required_hci_formal_wiring(
    ci: &str,
    release: &str,
    action: &str,
) -> Result<(), String> {
    Route::Quality
        .check(ci)
        .map_err(|error| format!("CI: {error}"))?;
    Route::Release
        .check(release)
        .map_err(|error| format!("release: {error}"))?;
    check_action(action).map_err(|error| format!("HCI composite: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow_structure::test_fixtures::{pattern, replace};

    const CI: &str = include_str!("../../../../.github/workflows/ci.yml");
    const RELEASE: &str = include_str!("../../../../.github/workflows/release.yml");
    const COMPOSITE: &str = include_str!("../../../../.github/actions/hci-formal/action.yml");
    const PROOF_STEP: &str = "      - name: Verify HCI governance proof and native test coverage\n";
    const REPORT_STEP: &str = "      - name: Upload required HCI governance proof\n";

    pub(super) fn change_step(
        source: &str,
        step: &str,
        change: impl FnOnce(&str) -> String,
    ) -> String {
        let step = pattern(source, step);
        let newline = pattern(source, "\n");
        let next_step = pattern(source, "\n      - ");
        let begin = source.find(step.as_ref()).expect("fixture step");
        let body = &source[begin + step.len()..];
        let end = body
            .find(next_step.as_ref())
            .map(|offset| begin + step.len() + offset + newline.len())
            .expect("following fixture step");
        format!(
            "{}{}{}",
            &source[..begin],
            change(&source[begin..end]),
            &source[end..]
        )
    }

    #[test]
    fn actual_ci_release_and_composite_keep_exact_proof_wiring() {
        assert!(
            Route::Quality
                .check(&CI.replace(
                    "id: quality_proof_review_transport_download",
                    "id: absent_transport"
                ))
                .is_err(),
            "formal CI must reject missing immutable external trust artifact transport"
        );
        assert!(
            Route::Quality
                .check(&CI.replace(
                    "id: quality_proof_review_trust_preflight",
                    "id: absent_trust_preflight"
                ))
                .is_err(),
            "formal route must refuse missing early trust availability guard"
        );
        assert_eq!(
            validate_required_hci_formal_wiring(CI, RELEASE, COMPOSITE),
            Ok(())
        );
        assert!(
            Route::Quality
                .check(&CI.replace(
                    "id: quality_proof_review_admission",
                    "id: absent_proof_review_admission"
                ))
                .is_err(),
            "formal CI must reject absent independent proof review admission"
        );
        let admission_step =
            "      - name: Require independently approved proof review admission\n";
        let upload_step = "      - name: Upload required proof review admission receipt\n";
        let early_step =
            "      - name: Require external proof review trust package before native fanout\n";
        for (source, route) in [(CI, Route::Quality), (RELEASE, Route::Release)] {
            let base = match route {
                Route::Quality => "quality",
                Route::Release => "release",
            };
            let early_config = format!("{base}_proof_review_transport_config");
            let final_config = format!("{base}_proof_review_final_transport_config");
            artifact_transport::check_mutations(source, route, base);
            for mutation in [
                change_step(source, early_step, |_| String::new()),
                change_step(source, early_step, |step| {
                    replace(
                        step,
                        &artifact_transport::output(&early_config, "trust_manifest_sha256"),
                        "forged",
                    )
                }),
                change_step(source, early_step, |step| {
                    replace(step, "timeout-minutes: 5", "timeout-minutes: 18")
                }),
                change_step(source, early_step, |step| {
                    replace(
                        step,
                        "shell: bash",
                        "shell: bash\n        continue-on-error: true",
                    )
                }),
                change_step(source, admission_step, |_| String::new()),
                change_step(source, admission_step, |step| {
                    replace(step, "timeout-minutes: 18", "timeout-minutes: 1")
                }),
                change_step(source, admission_step, |step| {
                    replace(
                        step,
                        "shell: bash",
                        "shell: bash\n        continue-on-error: true",
                    )
                }),
                change_step(source, admission_step, |step| {
                    replace(step, "shell: bash", "shell: bash\n        if: false")
                }),
                change_step(source, admission_step, |step| {
                    replace(
                        step,
                        &artifact_transport::output(&final_config, "trust_manifest_sha256"),
                        "forged",
                    )
                }),
                change_step(source, upload_step, |_| String::new()),
                change_step(source, upload_step, |step| {
                    replace(step, "if-no-files-found: error", "if-no-files-found: warn")
                }),
                change_step(source, PROOF_STEP, |step| {
                    let line = step
                        .lines()
                        .map(str::trim)
                        .find(|line| line.starts_with("review-admission-sha256:"))
                        .unwrap();
                    replace(step, line, "review-admission-sha256: forged")
                }),
            ] {
                assert!(route.check(&mutation).is_err());
            }
        }
    }

    #[test]
    fn raw_proof_upload_is_outside_verifier_step_budget_and_runs_on_failure() {
        for (source, job, proof_id) in [
            (CI, "quality", "quality_hci_proof"),
            (RELEASE, "source_quality", "release_hci_proof"),
        ] {
            let parsed = parse(source).unwrap();
            let job = child_map(child_map(parsed.map().unwrap(), "jobs").unwrap(), job).unwrap();
            let steps = child(job, "steps").unwrap().seq().unwrap();
            let (proof, _) = unique_step(steps, "proof", |step| {
                Ok(scalar(step, "uses")? == Some(ACTION))
            })
            .unwrap();
            let (raw, upload) = unique_step(steps, "raw proof artifact", |step| {
                step.get("with")
                    .map(|node| Ok(scalar(node.map()?, "name")? == Some(RAW_REPORT)))
                    .transpose()
                    .map(|value| value.unwrap_or(false))
            })
            .unwrap();
            assert!(raw > proof);
            let route = if proof_id == "quality_hci_proof" {
                Route::Quality
            } else {
                Route::Release
            };
            let upload_step = "      - name: Preserve bounded raw proof phase evidence\n";
            let missing = change_step(source, upload_step, |_| String::new());
            assert!(route.check(&missing).is_err());
            let wrong_path = change_step(source, upload_step, |step| {
                replace(step, "cockpit-hci-proof-evidence", "another-directory")
            });
            assert!(route.check(&wrong_path).is_err());
            let wrong_policy = change_step(source, upload_step, |step| {
                replace(step, "if-no-files-found: error", "if-no-files-found: warn")
            });
            assert!(route.check(&wrong_policy).is_err());
            let wrong_attempt = change_step(source, upload_step, |step| {
                replace(step, RAW_REPORT, "hci-governance-proof-raw")
            });
            assert!(route.check(&wrong_attempt).is_err());
            let wrong_condition = change_step(source, upload_step, |step| {
                replace(step, "always() &&", "success() &&")
            });
            assert!(route.check(&wrong_condition).is_err());
            assert_eq!(scalar(upload, "if").unwrap(), Some(format!("always() && (steps.{proof_id}.outcome == 'success' || steps.{proof_id}.outcome == 'failure' || steps.{proof_id}.outcome == 'cancelled')").as_str()));
            assert_eq!(
                scalar(child_map(upload, "with").unwrap(), "if-no-files-found").unwrap(),
                Some("error")
            );
        }
    }

    #[test]
    fn quality_rejects_missing_skipped_misbound_native_proof_or_report() {
        for (bad, why) in [
            (
                replace(
                    CI,
                    "name: quality\n    needs: [route, platform-impact]",
                    "name: quality\n    needs: route",
                ),
                "HCI requires the existing eligible Linux x64 job",
            ),
            (
                change_step(CI, PROOF_STEP, |_| String::new()),
                "missing formal HCI action",
            ),
            (
                change_step(CI, PROOF_STEP, |step| {
                    replace(
                        step,
                        PROOF_STEP,
                        &format!("{PROOF_STEP}        if: false\n"),
                    )
                }),
                "field if",
            ),
            (
                change_step(CI, PROOF_STEP, |step| {
                    replace(step, "outputs.tested_revision", "outputs.head_revision")
                }),
                "field tested-revision",
            ),
            (
                change_step(CI, REPORT_STEP, |_| String::new()),
                "missing mandatory HCI proof report",
            ),
            (
                change_step(CI, REPORT_STEP, |step| {
                    replace(step, "if-no-files-found: error", "if-no-files-found: warn")
                }),
                "if-no-files-found",
            ),
            (
                change_step(CI, REPORT_STEP, |step| {
                    replace(
                        step,
                        "path: target/hci-governance-proof.json",
                        "path: target/*.json",
                    )
                }),
                "field path",
            ),
            (
                change_step(CI, REPORT_STEP, |step| {
                    replace(
                        step,
                        REPORT_STEP,
                        &format!("{REPORT_STEP}        continue-on-error: true\n"),
                    )
                }),
                "unregistered field",
            ),
            (
                change_step(
                    CI,
                    "      - name: run repository gates exactly once\n",
                    |step| {
                        replace(
                            step,
                            "id: quality_repository_gates",
                            "if: false\n        id: quality_repository_gates",
                        )
                    },
                ),
                "field if",
            ),
        ] {
            let error = validate_required_hci_formal_wiring(&bad, RELEASE, COMPOSITE).unwrap_err();
            assert!(error.contains(why), "{why}: {error}");
        }
    }

    #[test]
    fn quality_requires_its_summary_step_id_and_rejects_duplicate_binding() {
        let id = "        id: quality_hci_proof\n";
        for (changed, diagnostic) in [
            (
                change_step(CI, PROOF_STEP, |step| replace(step, id, "")),
                "unregistered field",
            ),
            (
                change_step(CI, PROOF_STEP, |step| {
                    replace(step, id, "        id: another_proof\n")
                }),
                "HCI field id",
            ),
            (
                change_step(CI, REPORT_STEP, |step| {
                    replace(step, REPORT_STEP, &format!("{REPORT_STEP}{id}"))
                }),
                "multiple steps claim quality_hci_proof step ID",
            ),
        ] {
            let error =
                validate_required_hci_formal_wiring(&changed, RELEASE, COMPOSITE).unwrap_err();
            assert!(error.contains(diagnostic), "{error}");
        }
        let release_id = "        id: release_hci_proof\n";
        for (release, diagnostic) in [
            (
                change_step(RELEASE, PROOF_STEP, |step| replace(step, release_id, id)),
                "HCI field id",
            ),
            (
                change_step(RELEASE, PROOF_STEP, |step| replace(step, release_id, "")),
                "unregistered field",
            ),
            (
                change_step(RELEASE, REPORT_STEP, |step| {
                    replace(step, REPORT_STEP, &format!("{REPORT_STEP}{release_id}"))
                }),
                "multiple steps claim release_hci_proof step ID",
            ),
        ] {
            let error = validate_required_hci_formal_wiring(CI, &release, COMPOSITE).unwrap_err();
            assert!(
                error.starts_with("release:") && error.contains(diagnostic),
                "{error}"
            );
        }
    }

    #[test]
    fn release_requires_selected_source_and_preserves_only_existing_exclusions() {
        for (bad, why) in [
            (
                replace(
                    RELEASE,
                    "needs.native_release_quality.result == 'success'",
                    "needs.native_release_quality.result == 'skipped'",
                ),
                "eligible Linux x64 job",
            ),
            (
                change_step(RELEASE, PROOF_STEP, |step| {
                    replace(
                        step,
                        PROOF_STEP,
                        &format!("{PROOF_STEP}        if: false\n"),
                    )
                }),
                "field if",
            ),
            (
                change_step(RELEASE, PROOF_STEP, |step| {
                    replace(
                        step,
                        "needs.release_preflight.outputs.source_revision",
                        "github.sha",
                    )
                }),
                "field tested-revision",
            ),
            (
                change_step(RELEASE, REPORT_STEP, |step| {
                    replace(
                        step,
                        REPORT_STEP,
                        &format!("{REPORT_STEP}        if: always()\n"),
                    )
                }),
                "field if",
            ),
            (
                change_step(RELEASE, REPORT_STEP, |step| {
                    replace(
                        step,
                        "path: release-source/target/hci-governance-proof.json",
                        "path: target/hci-governance-proof.json",
                    )
                }),
                "field path",
            ),
        ] {
            let error = validate_required_hci_formal_wiring(CI, &bad, COMPOSITE).unwrap_err();
            assert!(error.contains(why), "{why}: {error}");
        }
        let wrong_runner = replace(
            RELEASE,
            "needs: [release_input_preflight, release_preflight, native_release_quality]\n    runs-on: ubuntu-24.04\n",
            "needs: [release_input_preflight, release_preflight, native_release_quality]\n    runs-on: ubuntu-24.04-arm\n",
        );
        let error = validate_required_hci_formal_wiring(CI, &wrong_runner, COMPOSITE).unwrap_err();
        assert!(error.contains("eligible Linux x64 job"), "{error}");
    }

    #[test]
    fn composite_cannot_replace_or_skip_verifier() {
        for bad in [
            replace(
                COMPOSITE,
                "--bin cockpit-hci-formal",
                "--bin cockpit-ci-stage-release-source",
            ),
            replace(
                COMPOSITE,
                "      shell: bash",
                "      if: false\n      shell: bash",
            ),
            replace(COMPOSITE, "required: true", "required: false"),
        ] {
            let error = validate_required_hci_formal_wiring(CI, RELEASE, &bad).unwrap_err();
            assert!(error.contains("HCI composite"), "{error}");
        }
    }
}
