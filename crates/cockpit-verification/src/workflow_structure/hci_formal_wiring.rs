use super::{Node, RepositoryGateDispatch, parse, validate_defaults};
use std::{borrow::Cow, collections::BTreeMap};

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

const ACTION: &str = "./.github/actions/hci-formal";
const UPLOAD: &str = "actions/upload-artifact@";
const REPORT: &str = "hci-governance-proof";
const QUALITY_IF: &str = "always() && !cancelled() && needs.route.result == 'success'";
const SERIAL_PROOF_IF: &str =
    "steps.quality_repository_gates.outputs.linux_quality_split != 'true'";
const JOINED_PROOF_IF: &str = "needs.quality.outputs.split == 'true'";
const QUALITY_JOIN: &str = "linux-quality-complete";
const JOIN_COMMAND: &str = "target/release/ai-cockpit __ci-quality-route run-hosted-gates";
const RELEASE_IF: &str =
    "needs.release_input_preflight.outputs.plan_mode != 'post_release_acceptance'";
const HISTORICAL_IF: &str =
    "needs.release_input_preflight.outputs.plan_mode != 'historical_tag_recovery'";

#[derive(Clone, Copy)]
enum Route {
    Quality,
    QualitySplit,
    Release,
}

impl Route {
    fn check(self, source: &str) -> Result<(), String> {
        let (dispatch, job_if, source_path, revision, route, report, step_if) = match self {
            Self::Quality | Self::QualitySplit => (
                RepositoryGateDispatch::Ci,
                QUALITY_IF,
                "${{ github.workspace }}",
                "${{ steps.quality_route.outputs.tested_revision }}",
                "quality",
                "target/hci-governance-proof.json",
                Some(if matches!(self, Self::QualitySplit) {
                    JOINED_PROOF_IF
                } else {
                    SERIAL_PROOF_IF
                }),
            ),
            Self::Release => (
                RepositoryGateDispatch::Release,
                RELEASE_IF,
                "${{ github.workspace }}/release-source",
                "${{ needs.release_preflight.outputs.source_revision }}",
                "release",
                "release-source/target/hci-governance-proof.json",
                Some(HISTORICAL_IF),
            ),
        };
        let job_name = if matches!(self, Self::QualitySplit) {
            QUALITY_JOIN
        } else {
            dispatch.job()
        };
        let parsed = parse(source)?;
        let root = parsed.map()?;
        validate_defaults(root)?;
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
            Self::QualitySplit => {
                needs
                    .seq()?
                    .iter()
                    .map(Node::scalar)
                    .collect::<Result<Vec<_>, _>>()?
                    == ["route", "quality", "linux-quality-workspace"]
            }
            Self::Release => {
                let deps = needs
                    .seq()?
                    .iter()
                    .map(Node::scalar)
                    .collect::<Result<Vec<_>, _>>()?;
                deps == ["release_input_preflight", "release_preflight"]
            }
        };
        if !deps_ok
            || scalar(job, "runs-on")? != Some("ubuntu-24.04")
            || scalar(job, "if")? != Some(job_if)
            || job.contains_key("strategy")
            || job.contains_key("continue-on-error")
        {
            return Err(format!(
                "{job_name}: HCI requires the existing eligible Linux x64 job"
            ));
        }
        let steps = child(job, "steps")?.seq()?;
        let (gate_index, gate) = if matches!(self, Self::QualitySplit) {
            let join = unique_step(steps, "canonical Linux gate receipt producer", |step| {
                Ok(scalar(step, "run")? == Some(JOIN_COMMAND))
            })?;
            required_scalar(
                child_map(join.1, "env")?,
                "AI_COCKPIT_LINUX_QUALITY_LANE",
                "join",
            )?;
            exact_optional_scalar(join.1, "if", Some(JOINED_PROOF_IF))?;
            join
        } else {
            let gate = dispatch.find_in_steps(steps)?;
            exact_optional_scalar(gate.1, "if", None)?;
            gate
        };
        absent(gate, "continue-on-error")?;
        let (proof_index, proof) = unique_step(steps, "formal HCI action", |step| {
            Ok(scalar(step, "uses")? == Some(ACTION))
        })?;
        match self {
            Self::Quality | Self::QualitySplit => {
                let proof_id = if matches!(self, Self::QualitySplit) {
                    "joined_quality_hci_proof"
                } else {
                    "quality_hci_proof"
                };
                exact_keys(
                    proof,
                    &["name", "id", "timeout-minutes", "uses", "with"],
                    &["if"],
                )?;
                required_scalar(proof, "id", proof_id)?;
                unique_step(steps, "quality_hci_proof step ID", |step| {
                    Ok(scalar(step, "id")? == Some(proof_id))
                })?;
            }
            Self::Release => {
                exact_keys(proof, &["name", "timeout-minutes", "uses", "with"], &["if"])?
            }
        }
        exact_optional_scalar(proof, "if", step_if)?;
        required_scalar(proof, "timeout-minutes", "10")?;
        exact_inputs(
            proof,
            &[
                ("source-directory", source_path),
                ("tested-revision", revision),
                ("route", route),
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
        if !(gate_index < proof_index && proof_index + 1 == report_index) {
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
    mut matches: impl FnMut(&Fields<'source>) -> Result<bool, String>,
) -> Result<(usize, &'tree Fields<'source>), String> {
    let mut found = None;
    for (index, step) in steps.iter().enumerate() {
        let fields = step.map()?;
        if matches(fields)? && found.replace((index, fields)).is_some() {
            return Err(format!("multiple steps claim {purpose}"));
        }
    }
    found.ok_or_else(|| format!("missing {purpose}"))
}

fn check_action(source: &str) -> Result<(), String> {
    let parsed = parse(source)?;
    let root = parsed.map()?;
    exact_keys(root, &["name", "description", "inputs", "runs"], &[])?;
    let inputs = child_map(root, "inputs")?;
    exact_keys(
        inputs,
        &["source-directory", "tested-revision", "route"],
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
            ("CARGO_PROFILE_DEV_DEBUG", "0"),
            ("CARGO_PROFILE_TEST_DEBUG", "0"),
        ],
    )
}

pub fn validate_required_hci_formal_wiring(
    ci: &str,
    release: &str,
    action: &str,
) -> Result<(), String> {
    Route::Quality
        .check(ci)
        .map_err(|error| format!("CI: {error}"))?;
    Route::QualitySplit
        .check(ci)
        .map_err(|error| format!("CI joined Linux: {error}"))?;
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

    fn change_step(source: &str, step: &str, change: impl FnOnce(&str) -> String) -> String {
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
        assert_eq!(
            validate_required_hci_formal_wiring(CI, RELEASE, COMPOSITE),
            Ok(())
        );
    }

    #[test]
    fn quality_rejects_missing_skipped_misbound_native_proof_or_report() {
        for (bad, why) in [
            (
                replace(
                    CI,
                    "name: Linux repository gates\n    needs: [route, platform-impact]",
                    "name: Linux repository gates\n    needs: route",
                ),
                "HCI requires the existing eligible Linux x64 job",
            ),
            (
                change_step(CI, PROOF_STEP, |_| String::new()),
                "missing formal HCI action",
            ),
            (
                change_step(CI, PROOF_STEP, |step| {
                    replace(step, SERIAL_PROOF_IF, "false")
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
                            "timeout-minutes: 45",
                            "if: false\n        timeout-minutes: 45",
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
    fn joined_quality_requires_complete_receipt_before_proof() {
        const JOIN: &str =
            "      - name: Join only complete exact-candidate Linux quality partitions\n";
        const PROOF: &str =
            "      - name: Verify joined Linux HCI governance proof and native test coverage\n";
        let imprecise = change_step(CI, PROOF, |step| replace(step, JOINED_PROOF_IF, "false"));
        let receipt_missing = change_step(CI, JOIN, |_| String::new());
        let mut proof = String::new();
        let without_proof = change_step(CI, PROOF, |step| {
            proof = step.to_owned();
            String::new()
        });
        let before_join = replace(&without_proof, JOIN, &format!("{proof}{JOIN}"));
        for (mutant, why) in [
            (imprecise, "field if"),
            (receipt_missing, "canonical Linux gate receipt producer"),
            (before_join, "proof must follow native gates"),
        ] {
            let error =
                validate_required_hci_formal_wiring(&mutant, RELEASE, COMPOSITE).unwrap_err();
            assert!(
                error.contains("CI joined Linux") && error.contains(why),
                "{why}: {error}"
            );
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
        let release = change_step(RELEASE, PROOF_STEP, |step| {
            replace(step, PROOF_STEP, &format!("{PROOF_STEP}{id}"))
        });
        let error = validate_required_hci_formal_wiring(CI, &release, COMPOSITE).unwrap_err();
        assert!(
            error.starts_with("release:") && error.contains("unregistered field"),
            "{error}"
        );
    }

    #[test]
    fn release_requires_selected_source_and_preserves_only_existing_exclusions() {
        for (bad, why) in [
            (
                replace(
                    RELEASE,
                    &format!("  source_quality:\n    if: {RELEASE_IF}"),
                    &format!("  source_quality:\n    if: {HISTORICAL_IF}"),
                ),
                "eligible Linux x64 job",
            ),
            (
                change_step(RELEASE, PROOF_STEP, |step| {
                    replace(step, HISTORICAL_IF, "false")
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
                    replace(step, HISTORICAL_IF, "always()")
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
            "needs: [release_input_preflight, release_preflight]\n    runs-on: ubuntu-24.04\n",
            "needs: [release_input_preflight, release_preflight]\n    runs-on: ubuntu-24.04-arm\n",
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
