use super::{Fields, RELEASE_IF, assert_value, deny, field};

const PREFLIGHTS: &[&str] = &["release_input_preflight", "release_preflight"];
const RELEASE_BUILD_IF: &str = "needs.release_input_preflight.outputs.plan_mode != 'post_release_acceptance' && needs.release_input_preflight.outputs.publish_target == ''";
const AGGREGATE_IF: &str = "needs.release_input_preflight.outputs.plan_mode != 'post_release_acceptance' && needs.release_input_preflight.outputs.plan_mode != 'source_only_preview'";
const PUBLISH_IF: &str = "needs.release_input_preflight.outputs.publish_target == '' &&
    needs.release_input_preflight.outputs.allows_publish == 'true' &&
    ((needs.release_input_preflight.outputs.plan_mode == 'normal_release' || needs.release_input_preflight.outputs.plan_mode == 'source_only_release') ||
     needs.release_input_preflight.outputs.plan_mode == 'historical_tag_recovery')";
const FINAL_GATES: &[&str] = &[
    "aggregate",
    "build",
    "release_input_preflight",
    "release_policy",
    "smoke_homebrew",
    "smoke_linux",
    "smoke_windows",
    "source_quality",
    "staged_adopter_acceptance",
    "staged_adopter_upgrade_acceptance",
    "verify",
];

pub(super) fn validate(jobs: &Fields<'_>) -> Result<(), String> {
    let build = stage(jobs, "build", PREFLIGHTS.iter().copied(), RELEASE_BUILD_IF)?;
    assert_value(field(build, "strategy")?.map()?, "fail-fast", "false")
        .map_err(|error| format!("build: {error}"))?;
    stage(
        jobs,
        "aggregate",
        ["build", "source_quality"]
            .into_iter()
            .chain(PREFLIGHTS.iter().copied()),
        AGGREGATE_IF,
    )?;
    stage(jobs, "attest", FINAL_GATES.iter().copied(), RELEASE_IF)?;
    stage(
        jobs,
        "publish",
        FINAL_GATES.iter().copied().chain(["attest"]),
        PUBLISH_IF,
    )?;
    Ok(())
}

fn stage<'t, 's>(
    jobs: &'t Fields<'s>,
    name: &str,
    required: impl Iterator<Item = &'static str>,
    condition: &str,
) -> Result<&'t Fields<'s>, String> {
    stage_fields(jobs, name, required, condition).map_err(|error| format!("{name}: {error}"))
}

fn stage_fields<'t, 's>(
    jobs: &'t Fields<'s>,
    name: &str,
    required: impl Iterator<Item = &'static str>,
    condition: &str,
) -> Result<&'t Fields<'s>, String> {
    let job = field(jobs, name)?.map()?;
    deny(job, &["uses", "continue-on-error"])?;
    let needs = field(job, "needs")?.seq()?;
    let mut actual = needs
        .iter()
        .map(|dep| dep.scalar())
        .collect::<Result<Vec<_>, _>>()?;
    let mut required = required.collect::<Vec<_>>();
    actual.sort_unstable();
    required.sort_unstable();
    if actual != required {
        return Err(format!("wrong release dependencies: expected {required:?}"));
    }
    let actual = field(job, "if")?.scalar()?;
    if !actual
        .split_ascii_whitespace()
        .eq(condition.split_ascii_whitespace())
    {
        return Err("release stage condition must require successful dependencies".into());
    }
    Ok(job)
}
