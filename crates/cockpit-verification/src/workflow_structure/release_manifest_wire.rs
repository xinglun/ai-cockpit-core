use super::hci_formal_wiring::independent_release_native;
use super::{Node, RepositoryGateDispatch, parse, validate_defaults};
use std::{borrow::Cow, collections::BTreeMap};

#[path = "release_manifest_wire/public_driver.rs"]
mod public_driver;
#[path = "release_manifest_wire/staged_driver.rs"]
mod staged_driver;

pub(super) fn validate_staged_driver_native_launch(
    job: &str,
    id: &str,
    shell: Option<&str>,
    source: &str,
) -> Option<Result<(), String>> {
    staged_driver::validate_staged_driver_native_launch(job, id, shell, source)
        .or_else(|| public_driver::native_launch(job, id, shell, source))
}

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

const PLAN_ENV: &str = "${{ needs.release_input_preflight.outputs.plan_digest }}";
pub(super) const SOURCE_ENV: &str = "${{ needs.release_preflight.outputs.source_revision }}";
const SOURCE_OUTPUT: &str = "${{ steps.bind_source_identity.outputs.source_revision }}";
const WORKFLOW_SHA: &str = "${{ github.workflow_sha }}";
pub(super) const RELEASE_IF: &str = "needs.release_input_preflight.outputs.plan_mode == 'normal_release' || needs.release_input_preflight.outputs.plan_mode == 'source_only_release'";
const PLAN: &str = "target/release/ai-cockpit __release-source-quality-preflight plan-route";
const BIND: &str = "cargo run --locked --quiet --manifest-path target/release-preflight-driver-source/tests/ci/gate-plan-artifact/Cargo.toml --target-dir \"$RUNNER_TEMP/release-preflight-driver\" --bin cockpit-ci-verify-release-helper -- bind-release-source";
const PREPARE: &str = "cargo run --quiet --locked --manifest-path \"$GITHUB_WORKSPACE/target/release-source-stager/tests/ci/gate-plan-artifact/Cargo.toml\" --target-dir \"$RUNNER_TEMP/release-source-stager\" --bin cockpit-ci-stage-release-source -- prepare";
const RECEIPTS: &str = "release-preflight-receipts";
const REQUIRED_RECEIPTS: &[&str] = &[
    "target/release-input-preflight.json",
    "target/release-quality-route.json",
    "target/release/ai-cockpit",
    "target/release/ai-cockpit.sha256",
    "target/release/cockpit-runtime-shadow-policy",
    "target/release/cockpit-runtime-shadow-policy.sha256",
    "target/release/cockpit-process-observer-test-runner",
    "target/release/cockpit-process-observer-test-runner.sha256",
];

pub fn validate_release_manifest_wiring(source: &str) -> Result<(), String> {
    let parsed = parse(source)?;
    let root = parsed.map()?;
    manifest_defaults(root)?;
    let jobs = map(root, "jobs")?;
    let (preflight, producer) = job(jobs, "release_preflight", &["release_input_preflight"])?;
    let (consumer_job, consumer) = job_dependencies(
        jobs,
        RepositoryGateDispatch::Release.job(),
        independent_release_native::SOURCE_NEEDS,
    )?;
    independent_release_native::source_condition(consumer_job)?;

    expect(map(preflight, "outputs")?, "source_revision", SOURCE_OUTPUT)?;
    let bind = step(producer, "immutable release source binder", |fields| {
        value(fields, "id", "bind_source_identity")
    })?;
    expect(bind.1, "run", BIND)?;
    transport(bind.1)?;
    ordinary(bind.1)?;
    expect(map(bind.1, "env")?, "RELEASE_PLAN_DIGEST", PLAN_ENV)?;
    let producer_checkout = checkout(producer, "release-source", SOURCE_OUTPUT, true)?;
    let plan = run(producer, PLAN)?;
    ordinary(plan.1)?;
    expect(map(plan.1, "env")?, "RELEASE_PLAN_DIGEST", PLAN_ENV)?;
    let upload = artifact(producer, RECEIPTS, "actions/upload-artifact")?;
    expect(upload.1, "if", "always()")?;
    expect(
        upload.1,
        "continue-on-error",
        "${{ github.run_attempt > 1 }}",
    )?;
    paths(upload.1, REQUIRED_RECEIPTS)?;
    ordered(&[bind.0, producer_checkout.0, plan.0, upload.0])?;
    staged_driver::validate(jobs, preflight, producer, bind.0)?;
    public_driver::validate(jobs)?;

    let source_checkout = checkout(consumer, "release-source", SOURCE_ENV, true)?;
    let stager = checkout(
        consumer,
        "target/release-source-stager",
        WORKFLOW_SHA,
        false,
    )?;
    expect(stager.1, "id", "release_source_stager")?;
    expect(stager.1, "if", "${{ !cancelled() }}")?;
    let download = artifact(consumer, RECEIPTS, "actions/download-artifact")?;
    ordinary(download.1)?;
    exact(
        map(download.1, "with")?,
        &[("name", RECEIPTS), ("path", "target")],
    )?;
    let prepare = run(consumer, PREPARE)?;
    expect(
        prepare.1,
        "if",
        "steps.release_source_stager.outputs.commit == github.workflow_sha",
    )?;
    expect(prepare.1, "working-directory", "${{ runner.temp }}")?;
    disallow(prepare.1, &["continue-on-error", "uses"])?;
    expect(map(prepare.1, "env")?, "EXPECTED_SOURCE", SOURCE_ENV)?;
    let dispatch = RepositoryGateDispatch::Release
        .find_in_steps(consumer)
        .map_err(|error| format!("release manifest wire native join: {error}"))?;
    validate_defaults(dispatch.1)?;
    transport(dispatch.1)?;
    disallow(
        dispatch.1,
        &["continue-on-error", "working-directory", "if"],
    )?;
    let env = map(dispatch.1, "env")?;
    expect(
        env,
        "AI_COCKPIT_RELEASE_SOURCE_TREE",
        "${{ needs.release_preflight.outputs.source_tree }}",
    )?;
    expect(env, "AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST", PLAN_ENV)?;
    let report = artifact(consumer, "source-gate-receipts", "actions/upload-artifact")?;
    expect(report.1, "if", "always()")?;
    expect(
        report.1,
        "continue-on-error",
        "${{ github.run_attempt > 1 }}",
    )?;
    paths(
        report.1,
        &[
            "release-source/target/release-quality-route.json",
            "release-source/target/repository-gates.json",
            "release-source/target/release-native-join.json",
        ],
    )?;
    let join = independent_release_native::validate(root)?;
    if dispatch.0 != join {
        return Err("release join dispatch mismatch".into());
    }
    ordered(&[
        stager.0,
        source_checkout.0,
        download.0,
        prepare.0,
        join,
        report.0,
    ])
}

fn node<'tree, 'source>(
    fields: &'tree Fields<'source>,
    key: &str,
) -> Result<&'tree Node<'source>, String> {
    fields
        .get(key)
        .ok_or_else(|| format!("release manifest wire lacks {key}"))
}

fn map<'tree, 'source>(
    fields: &'tree Fields<'source>,
    key: &str,
) -> Result<&'tree Fields<'source>, String> {
    node(fields, key)?.map()
}

fn value(fields: &Fields<'_>, key: &str, expected: &str) -> Result<bool, String> {
    Ok(fields.get(key).map(Node::scalar).transpose()? == Some(expected))
}

fn expect(fields: &Fields<'_>, key: &str, expected: &str) -> Result<(), String> {
    value(fields, key, expected)?
        .then_some(())
        .ok_or_else(|| format!("release manifest wire requires {key} = {expected}"))
}

fn exact(fields: &Fields<'_>, expected: &[(&str, &str)]) -> Result<(), String> {
    if fields.len() != expected.len() {
        return Err("release manifest wire has alternate action inputs".into());
    }
    for (key, value) in expected {
        expect(fields, key, value)?;
    }
    Ok(())
}

fn disallow(fields: &Fields<'_>, keys: &[&str]) -> Result<(), String> {
    if let Some(key) = keys.iter().find(|key| fields.contains_key(**key)) {
        return Err(format!("release manifest wire disallows {key}"));
    }
    Ok(())
}

fn manifest_defaults(fields: &Fields<'_>) -> Result<(), String> {
    validate_defaults(fields)?;
    if let Some(run) = fields
        .get("defaults")
        .map(Node::map)
        .transpose()?
        .and_then(|defaults| defaults.get("run"))
    {
        let run = run.map()?;
        disallow(run, &["working-directory"])?;
        transport(run)?;
    }
    Ok(())
}

fn transport(fields: &Fields<'_>) -> Result<(), String> {
    if fields.contains_key("shell") {
        expect(fields, "shell", "bash")?;
    }
    disallow(fields, &["uses"])
}

fn ordinary(fields: &Fields<'_>) -> Result<(), String> {
    disallow(fields, &["if", "continue-on-error", "working-directory"])
}

fn job<'tree, 'source>(
    jobs: &'tree Fields<'source>,
    name: &str,
    expected_needs: &[&str],
) -> Result<(&'tree Fields<'source>, &'tree [Node<'source>]), String> {
    let (job, steps) = job_dependencies(jobs, name, expected_needs)?;
    expect(job, "if", RELEASE_IF)?;
    Ok((job, steps))
}

fn job_dependencies<'tree, 'source>(
    jobs: &'tree Fields<'source>,
    name: &str,
    expected_needs: &[&str],
) -> Result<(&'tree Fields<'source>, &'tree [Node<'source>]), String> {
    let job = map(jobs, name)?;
    manifest_defaults(job)?;
    disallow(job, &["strategy", "continue-on-error", "uses"])?;
    let needs = node(job, "needs")?;
    let mut actual = match needs.scalar() {
        Ok(need) => vec![need],
        Err(_) => needs
            .seq()?
            .iter()
            .map(Node::scalar)
            .collect::<Result<Vec<_>, _>>()?,
    };
    actual.sort_unstable();
    if actual != expected_needs {
        return Err(format!(
            "{name} needs the exact release manifest producer dependencies"
        ));
    }
    Ok((job, node(job, "steps")?.seq()?))
}

fn step<'tree, 'source>(
    steps: &'tree [Node<'source>],
    role: &str,
    predicate: impl Fn(&Fields<'_>) -> Result<bool, String>,
) -> Result<(usize, &'tree Fields<'source>), String> {
    let mut found = None;
    for (index, step) in steps.iter().enumerate() {
        let step = step.map()?;
        if predicate(step)? && found.replace((index, step)).is_some() {
            return Err(format!("release manifest wire has duplicate {role}"));
        }
    }
    let found = found.ok_or_else(|| format!("release manifest wire lacks {role}"))?;
    validate_defaults(found.1)?;
    Ok(found)
}

fn run<'tree, 'source>(
    steps: &'tree [Node<'source>],
    command: &str,
) -> Result<(usize, &'tree Fields<'source>), String> {
    let found = step(steps, command, |fields| value(fields, "run", command))?;
    transport(found.1)?;
    Ok(found)
}

fn action(fields: &Fields<'_>, name: &str) -> Result<(), String> {
    let uses = node(fields, "uses")?.scalar()?;
    if uses
        .split_once('@')
        .is_none_or(|(actual, _)| actual != name)
        || !crate::action_runtime_policy::has_approved_action_pin(uses)
    {
        return Err(format!("release manifest wire requires approved {name}"));
    }
    disallow(fields, &["run", "working-directory"])
}

fn checkout<'tree, 'source>(
    steps: &'tree [Node<'source>],
    destination: &str,
    revision: &str,
    selected: bool,
) -> Result<(usize, &'tree Fields<'source>), String> {
    let found = step(steps, destination, |fields| {
        with_value(fields, "path", destination)
    })?;
    action(found.1, "actions/checkout")?;
    let mut inputs = vec![
        ("path", destination),
        ("ref", revision),
        ("persist-credentials", "false"),
    ];
    if selected {
        ordinary(found.1)?;
        inputs.push(("fetch-depth", "0"));
    } else {
        disallow(found.1, &["continue-on-error"])?;
    }
    exact(map(found.1, "with")?, &inputs)?;
    Ok(found)
}

fn with_value(fields: &Fields<'_>, key: &str, expected: &str) -> Result<bool, String> {
    match fields.get("with") {
        Some(with) => value(with.map()?, key, expected),
        None => Ok(false),
    }
}

fn artifact<'tree, 'source>(
    steps: &'tree [Node<'source>],
    artifact_name: &str,
    action_name: &str,
) -> Result<(usize, &'tree Fields<'source>), String> {
    let found = step(steps, artifact_name, |fields| {
        with_value(fields, "name", artifact_name)
    })?;
    action(found.1, action_name)?;
    Ok(found)
}

fn paths(fields: &Fields<'_>, required: &[&str]) -> Result<(), String> {
    let inputs = map(fields, "with")?;
    if inputs.keys().any(|key| {
        !matches!(
            key.as_ref(),
            "name" | "path" | "if-no-files-found" | "retention-days"
        )
    }) {
        return Err("release manifest artifact may not override its same-run upload".into());
    }
    let paths = node(inputs, "path")?.scalar()?;
    let prefix = required[0]
        .split_once('/')
        .expect("canonical artifact path")
        .0;
    for path in paths.lines().map(str::trim).filter(|path| !path.is_empty()) {
        if !path
            .strip_prefix(prefix)
            .is_some_and(|suffix| suffix.starts_with('/'))
            || path
                .split('/')
                .any(|component| component.is_empty() || matches!(component, "." | ".."))
            || path.contains(['!', '*', '?', '[', ']', '\\'])
        {
            return Err("release manifest artifact paths must stay explicit and under the registered upload root".into());
        }
    }
    for path in required {
        if paths
            .lines()
            .map(str::trim)
            .filter(|line| line == path)
            .count()
            != 1
        {
            return Err(format!(
                "release manifest artifact must carry {path} exactly once"
            ));
        }
    }
    Ok(())
}

fn ordered(indices: &[usize]) -> Result<(), String> {
    indices
        .windows(2)
        .all(|pair| pair[0] < pair[1])
        .then_some(())
        .ok_or_else(|| "release manifest producer, transport and consumer must stay ordered".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow_structure::test_fixtures::replace;

    const RELEASE: &str = include_str!("../../../../.github/workflows/release.yml");

    #[test]
    fn canonical_release_manifest_wire_accepts_without_yaml_filename_or_display_names() {
        assert!(!RELEASE.contains("tests/ci/repository_gate_manifest.json"));
        assert_eq!(validate_release_manifest_wiring(RELEASE), Ok(()));
        let renamed = RELEASE
            .replace(
                "Plan the full release quality route",
                "Resolve native gate plan",
            )
            .replace("Run source quality gates", "Execute the selected gates");
        assert_eq!(validate_release_manifest_wiring(&renamed), Ok(()));
    }

    #[test]
    fn release_manifest_wire_refuses_changed_producer_consumer_dependency_or_artifact() {
        for (before, after, diagnostic) in [
            (
                PLAN,
                "target/release/ai-cockpit __release-source-quality-preflight workspace-versions",
                "plan-route",
            ),
            (
                "target/release/ai-cockpit __repository-gate-execute --release-join --repo release-source",
                "target/release/ai-cockpit __release-source-quality-preflight workspace-versions",
                "native join",
            ),
            (
                "needs: [release_input_preflight, release_preflight, native_release_quality]\n    runs-on: ubuntu-24.04",
                "needs: [release_input_preflight]\n    runs-on: ubuntu-24.04",
                "producer dependencies",
            ),
            (
                "            target/release-quality-route.json\n",
                "",
                "must carry target/release-quality-route.json",
            ),
            (
                "name: release-preflight-receipts\n          path: target\n",
                "name: release-preflight-receipts\n          path: target\n          run-id: 123\n",
                "alternate action inputs",
            ),
            (
                "AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST: ${{ needs.release_input_preflight.outputs.plan_digest }}",
                "AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST: wrong",
                "AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST",
            ),
        ] {
            let changed = replace(RELEASE, before, after);
            let error = validate_release_manifest_wiring(&changed).unwrap_err();
            assert!(error.contains(diagnostic), "{before}: {error}");
        }
    }
}
