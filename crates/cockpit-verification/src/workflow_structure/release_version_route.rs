use super::{Node, RepositoryGateDispatch, parse, validate_defaults};
use crate::action_runtime_policy::has_approved_action_pin;
use std::{borrow::Cow, collections::BTreeMap};

mod order;
mod parallel_jobs;

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

use super::release_manifest_wire::{RELEASE_IF, SOURCE_ENV};
const STAGE: &str = "cargo run --quiet --locked --manifest-path \"$GITHUB_WORKSPACE/target/release-source-stager/tests/ci/gate-plan-artifact/Cargo.toml\" --target-dir \"$RUNNER_TEMP/release-source-stager\" --bin cockpit-ci-stage-release-source -- stage-tools";
pub(super) const VERSIONS: &str =
    "target/release/ai-cockpit __release-source-quality-preflight workspace-versions";
const WRITER_BUILD: &str = "cargo build --locked --release --manifest-path target/release-version-evidence-source/tests/ci/gate-plan-artifact/Cargo.toml --bin cockpit-ci-release-close";
const VERIFY: &str = "\"$RUNNER_TEMP/release-version-evidence-writer/release/cockpit-ci-release-close\" verify-version";
const RESTORE: &str = "\"$RUNNER_TEMP/release-version-evidence-writer/release/cockpit-ci-release-close\" restore-version-rerun";
const RESTORE_IF: &str = "github.run_attempt > 1 && !(needs.release_input_preflight.outputs.plan_mode == 'source_only_release' && github.event.inputs.from_tag == '')";
const RECEIPT: &str =
    "post-release-version-consistency-${{ github.run_id }}-${{ github.run_attempt }}";
const RELEASE_INPUT: &str =
    "${{ (github.event_name == 'workflow_dispatch' && github.event.inputs.to_tag) || github.ref }}";
const POST_IF: &str = "always() && (((needs.release_input_preflight.outputs.plan_mode == 'normal_release' || needs.release_input_preflight.outputs.plan_mode == 'source_only_release') && needs.publish.result == 'success') ||\n (needs.release_input_preflight.outputs.plan_mode == 'historical_tag_recovery' && needs.publish.result == 'success') ||\n (needs.release_input_preflight.outputs.plan_mode == 'post_release_acceptance' && needs.release_input_preflight.result == 'success'))";

pub fn validate_release_version_route_in_repository(root: &std::path::Path) -> Result<(), String> {
    use std::io::Read as _;
    const RELATIVE: &str = ".github/workflows/release.yml";
    let path = root.join(RELATIVE);
    let mut workflow = String::new();
    std::fs::File::open(&path)
        .and_then(|file| {
            file.take((super::BYTE_LIMIT + 1) as u64)
                .read_to_string(&mut workflow)
        })
        .map_err(|error| format!("read {RELATIVE}: {error}"))?;
    validate_release_version_route(&workflow).map_err(|error| format!("{RELATIVE}: {error}"))
}

pub fn validate_release_version_route(workflow: &str) -> Result<(), String> {
    let root = parse(workflow)?;
    let root = root.map()?;
    shell_context(root)?;
    let jobs = field(root, "jobs")?.map()?;
    let source = scan_source(jobs).map_err(|e| format!("source_quality: {e}"))?;
    let post = scan_post(jobs).map_err(|e| format!("post_release_version_consistency: {e}"))?;
    if !order::release_version_route_ordered!(source, post) {
        return Err("release version route stages are out of order".into());
    }
    parallel_jobs::validate(jobs)
}

fn field<'t, 's>(fields: &'t Fields<'s>, key: &str) -> Result<&'t Node<'s>, String> {
    fields.get(key).ok_or_else(|| format!("missing {key}"))
}

fn scalar<'t>(fields: &'t Fields<'_>, key: &str) -> Result<Option<&'t str>, String> {
    fields.get(key).map(Node::scalar).transpose()
}

fn assert_value(fields: &Fields<'_>, key: &str, expected: &str) -> Result<(), String> {
    if scalar(fields, key)? != Some(expected) {
        return Err(format!("incorrect {key}, expected {expected}"));
    }
    Ok(())
}

fn deny(fields: &Fields<'_>, keys: &[&str]) -> Result<(), String> {
    if let Some(key) = keys.iter().find(|key| fields.contains_key(**key)) {
        return Err(format!("unexpected {key}"));
    }
    Ok(())
}

fn shell_context(fields: &Fields<'_>) -> Result<(), String> {
    validate_defaults(fields)?;
    if let Some(defaults) = fields.get("defaults") {
        let defaults = defaults.map()?;
        if let Some(run) = defaults.get("run") {
            let run = run.map()?;
            deny(run, &["working-directory"])?;
            if run.contains_key("shell") {
                assert_value(run, "shell", "bash")?;
            }
        }
    }
    Ok(())
}

fn exact_mapping(fields: &Fields<'_>, key: &str, expected: &[(&str, &str)]) -> Result<(), String> {
    let items = field(fields, key)?.map()?;
    if items.len() != expected.len() {
        return Err(format!("unexpected extra or missing {key} fields"));
    }
    for (key, value) in expected {
        assert_value(items, key, value)?;
    }
    Ok(())
}

fn select<'t, 's>(
    steps: &'t [Node<'s>],
    role: &str,
    matches: impl Fn(&Fields<'_>) -> Result<bool, String>,
) -> Result<(usize, &'t Fields<'s>), String> {
    let mut found = None;
    for (position, step) in steps.iter().enumerate() {
        let fields = step.map()?;
        if matches(fields)? && found.replace((position, fields)).is_some() {
            return Err(format!("duplicate {role}"));
        }
    }
    found.ok_or_else(|| format!("missing {role}"))
}

fn run<'t, 's>(steps: &'t [Node<'s>], command: &str) -> Result<(usize, &'t Fields<'s>), String> {
    let step = select(steps, command, |fields| {
        Ok(scalar(fields, "run")?.is_some_and(|run| {
            run.split_ascii_whitespace()
                .eq(command.split_ascii_whitespace())
        }))
    })?;
    assert_value(step.1, "run", command)?;
    deny(step.1, &["uses", "continue-on-error"])?;
    if step.1.contains_key("shell") {
        assert_value(step.1, "shell", "bash")?;
    }
    Ok(step)
}

fn job<'t, 's>(
    jobs: &'t Fields<'s>,
    name: &str,
    expected_needs: &[&str],
) -> Result<(&'t Fields<'s>, &'t [Node<'s>]), String> {
    let job = field(jobs, name)?.map()?;
    shell_context(job)?;
    deny(job, &["uses", "continue-on-error", "strategy", "env"])?;
    let mut needs = field(job, "needs")?
        .seq()?
        .iter()
        .map(Node::scalar)
        .collect::<Result<Vec<_>, _>>()?;
    needs.sort_unstable();
    if needs != expected_needs {
        return Err("wrong release version dependencies".into());
    }
    Ok((job, field(job, "steps")?.seq()?))
}

fn scan_source(jobs: &Fields<'_>) -> Result<[usize; 3], String> {
    let (job, steps) = job(
        jobs,
        "source_quality",
        &["release_input_preflight", "release_preflight"],
    )?;
    assert_value(job, "if", RELEASE_IF)?;
    let stager = action_step(
        steps,
        "actions/checkout",
        "path",
        "target/release-source-stager",
    )?;
    assert_value(stager.1, "id", "release_source_stager")?;
    assert_value(stager.1, "if", "${{ !cancelled() }}")?;
    exact_mapping(
        stager.1,
        "with",
        &[
            ("ref", "${{ github.workflow_sha }}"),
            ("path", "target/release-source-stager"),
            ("persist-credentials", "false"),
        ],
    )?;
    let stage = run(steps, STAGE)?;
    if stager.0 >= stage.0 {
        return Err("trusted workflow checkout must precede stage-tools".into());
    }
    assert_value(
        stage.1,
        "if",
        "steps.release_source_stager.outputs.commit == github.workflow_sha",
    )?;
    assert_value(stage.1, "working-directory", "${{ runner.temp }}")?;
    exact_mapping(stage.1, "env", &[("EXPECTED_SOURCE", SOURCE_ENV)])?;
    let verify = run(steps, VERSIONS)?;
    deny(verify.1, &["if", "working-directory"])?;
    exact_mapping(verify.1, "env", &[("EXPECTED_RELEASE_SOURCE", SOURCE_ENV)])?;
    let dispatch = RepositoryGateDispatch::Release.find_in_steps(steps)?;
    shell_context(dispatch.1)?;
    if dispatch.1.contains_key("shell") {
        assert_value(dispatch.1, "shell", "bash")?;
    }
    deny(
        dispatch.1,
        &["if", "working-directory", "continue-on-error"],
    )?;
    assert_value(
        field(dispatch.1, "env")?.map()?,
        "EXPECTED_RELEASE_SOURCE",
        SOURCE_ENV,
    )?;
    Ok([stage.0, verify.0, dispatch.0])
}

fn action(fields: &Fields<'_>, action: &str) -> Result<(), String> {
    let uses = field(fields, "uses")?.scalar()?;
    if uses.split_once('@').map(|parts| parts.0) != Some(action) || !has_approved_action_pin(uses) {
        return Err(format!("requires pinned {action}"));
    }
    deny(
        fields,
        &[
            "run",
            "working-directory",
            "continue-on-error",
            "shell",
            "env",
        ],
    )
}

fn action_step<'t, 's>(
    steps: &'t [Node<'s>],
    action_name: &str,
    key: &str,
    expected: &str,
) -> Result<(usize, &'t Fields<'s>), String> {
    let step = select(steps, key, |fields| {
        Ok(fields
            .get("with")
            .map(Node::map)
            .transpose()?
            .map(|with| scalar(with, key))
            .transpose()?
            .flatten()
            == Some(expected))
    })?;
    action(step.1, action_name)?;
    Ok(step)
}

fn scan_post(jobs: &Fields<'_>) -> Result<[usize; 5], String> {
    let (job, steps) = job(
        jobs,
        "post_release_version_consistency",
        &["publish", "release_input_preflight"],
    )?;
    let condition = field(job, "if")?.scalar()?;
    if !condition
        .split_ascii_whitespace()
        .eq(POST_IF.split_ascii_whitespace())
    {
        return Err("incorrect post-release version job condition".into());
    }
    let released = action_step(steps, "actions/checkout", "ref", RELEASE_INPUT)?;
    deny(released.1, &["if"])?;
    exact_mapping(
        released.1,
        "with",
        &[
            ("ref", RELEASE_INPUT),
            ("fetch-depth", "0"),
            ("persist-credentials", "false"),
        ],
    )?;
    let immutable = action_step(
        steps,
        "actions/checkout",
        "path",
        "target/release-version-evidence-source",
    )?;
    deny(immutable.1, &["if"])?;
    exact_mapping(
        immutable.1,
        "with",
        &[
            ("ref", "${{ github.workflow_sha }}"),
            ("path", "target/release-version-evidence-source"),
            ("persist-credentials", "false"),
        ],
    )?;
    let build = run(steps, WRITER_BUILD)?;
    deny(build.1, &["if", "working-directory"])?;
    exact_mapping(
        build.1,
        "env",
        &[(
            "CARGO_TARGET_DIR",
            "${{ runner.temp }}/release-version-evidence-writer",
        )],
    )?;
    let restore = run(steps, RESTORE)?;
    deny(restore.1, &["working-directory"])?;
    assert_value(restore.1, "if", RESTORE_IF)?;
    exact_mapping(restore.1, "env", &[("GH_TOKEN", "${{ github.token }}")])?;
    let verify = run(steps, VERIFY)?;
    deny(verify.1, &["if", "working-directory"])?;
    exact_mapping(
        verify.1,
        "env",
        &[
            ("GH_TOKEN", "${{ github.token }}"),
            (
                "RELEASE_TAG",
                "${{ github.event.inputs.to_tag || github.ref_name }}",
            ),
        ],
    )?;
    let receipt = action_step(steps, "actions/upload-artifact", "name", RECEIPT)?;
    assert_value(receipt.1, "if", "always()")?;
    let receipt_inputs = field(receipt.1, "with")?.map()?;
    if receipt_inputs.keys().any(|key| {
        !matches!(
            key.as_ref(),
            "name" | "path" | "if-no-files-found" | "retention-days"
        )
    }) {
        return Err("unexpected public version receipt upload option".into());
    }
    assert_value(receipt_inputs, "name", RECEIPT)?;
    assert_value(
        receipt_inputs,
        "path",
        "${{ runner.temp }}/post-release-version-consistency/",
    )?;
    assert_value(receipt_inputs, "if-no-files-found", "error")?;
    if let Some(retention) = scalar(receipt_inputs, "retention-days")?
        && !retention.parse::<u16>().is_ok_and(|days| days > 0)
    {
        return Err("version receipt retention must be a positive day count".into());
    }
    if build.0 >= restore.0 || restore.0 >= verify.0 {
        return Err("receipt restoration must follow build and cannot replace verification".into());
    }
    Ok([released.0, immutable.0, build.0, verify.0, receipt.0])
}

#[cfg(test)]
mod tests;
