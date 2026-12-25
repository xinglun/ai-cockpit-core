use super::{Fields, Node, TIMEOUT, scalar, timeout};
use saphyr_parser::ScalarStyle;

use crate::workflow_structure::workflow_profile::PROFILE;
use std::sync::LazyLock;

static BUILD_TIMEOUT: LazyLock<String> = LazyLock::new(|| PROFILE.build_timeout_expression());
pub(in crate::workflow_structure) static NATIVE_JOB_TIMEOUT: LazyLock<String> =
    LazyLock::new(|| PROFILE.native_timeout_expression(false));
pub(in crate::workflow_structure) static NATIVE_STEP_TIMEOUT: LazyLock<String> =
    LazyLock::new(|| PROFILE.native_timeout_expression(true));
const MATRIX_RUNNER: &str = "${{ matrix.os }}";

fn targets(mac_only: bool) -> Vec<(&'static str, &'static str)> {
    PROFILE
        .ordered()
        .filter(|platform| !mac_only || platform.os == "macos")
        .map(|platform| (platform.target.as_str(), platform.runner_image.as_str()))
        .collect()
}

fn exact_matrix(job: &Fields<'_>, expected: &[(&str, &str)]) -> Result<bool, String> {
    let Some(strategy) = job.get("strategy") else {
        return Ok(false);
    };
    let Some(matrix) = strategy.map()?.get("matrix") else {
        return Ok(false);
    };
    let matrix = matrix.map()?;
    let Some(include) = matrix.get("include") else {
        return Ok(false);
    };
    if matrix.len() != 1 {
        return Ok(false);
    }
    let include = include.seq()?;
    let mut observed = std::collections::BTreeSet::new();
    for row in include {
        let row = row.map()?;
        let (Some(target), Some(os)) = (scalar(row, "target")?, scalar(row, "os")?) else {
            return Ok(false);
        };
        if !expected.contains(&(target, os)) || !observed.insert((target, os)) {
            return Ok(false);
        }
    }
    Ok(observed.len() == expected.len())
}

pub(super) fn require_jobs(jobs: &Fields<'_>) -> Result<(), String> {
    for name in ["build", "native_release_quality", "smoke_homebrew"] {
        let job = jobs
            .get(name)
            .ok_or_else(|| format!("missing approved Release job {name}"))?
            .map()?;
        job_budget(name, job)?;
    }
    Ok(())
}

pub(super) fn native_step_budget(step: &Fields<'_>) -> Option<u16> {
    matches!(step.get(TIMEOUT), Some(Node::Scalar(value, ScalarStyle::Plain)) if value.as_ref() == NATIVE_STEP_TIMEOUT.as_str())
        .then_some(PROFILE.budgets.native_default_step_minutes.min(PROFILE.budgets.native_intel_step_minutes))
}

pub(super) fn job_budget(name: &str, job: &Fields<'_>) -> Result<Option<u16>, String> {
    if !matches!(name, "build" | "native_release_quality" | "smoke_homebrew") {
        return Ok(None);
    }
    let runner = scalar(job, "runs-on")?;
    let budget = match name {
        "build" => {
            let exact_timeout = matches!(job.get(TIMEOUT), Some(Node::Scalar(value, ScalarStyle::Plain)) if value.as_ref() == BUILD_TIMEOUT.as_str());
            if exact_timeout && runner == Some(MATRIX_RUNNER) && exact_matrix(job, &targets(false))? {
                Some([PROFILE.budgets.build_mac_minutes, PROFILE.budgets.build_linux_minutes, PROFILE.budgets.build_windows_minutes].into_iter().min().expect("build budgets"))
            } else {
                None
            }
        }
        "native_release_quality"
            if runner == Some(MATRIX_RUNNER)
                && exact_matrix(job, &targets(false))?
                && scalar(job, "if")?
                    == Some(
                        "needs.release_input_preflight.outputs.plan_mode == 'normal_release' || needs.release_input_preflight.outputs.plan_mode == 'source_only_release'",
                    ) =>
        {
            matches!(job.get(TIMEOUT), Some(Node::Scalar(value, ScalarStyle::Plain)) if value.as_ref() == NATIVE_JOB_TIMEOUT.as_str()).then_some(PROFILE.budgets.native_default_job_minutes.min(PROFILE.budgets.native_intel_job_minutes))
        }
        "native_release_quality" => None,
        "smoke_homebrew" if runner == Some(MATRIX_RUNNER) && exact_matrix(job, &targets(true))? => {
            timeout(job).filter(|minutes| *minutes == PROFILE.budgets.homebrew_smoke_minutes)
        }
        "smoke_homebrew" => None,
        _ => return Ok(None),
    };
    budget.map(Some).ok_or_else(|| {
        format!("{name} must use the exact approved Release job timeout and runner scope")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow_structure::test_fixtures::{for_each_line_ending, replace as changed};
    use crate::workflow_structure::{check_release_timeouts, parse};

    const RELEASE: &str = include_str!("../../../../../.github/workflows/release.yml");

    fn with_job_budget<R>(source: &str, name: &str, action: impl FnOnce(&Fields<'_>) -> R) -> R {
        let parsed = parse(source).unwrap();
        let jobs = super::super::jobs(&parsed).unwrap();
        action(jobs[name].map().unwrap())
    }

    fn change_job_fixture(source: &str, job: &str, from: &str, to: &str) -> String {
        let header = format!("  {job}:");
        let mut start = None;
        let mut end = source.len();
        let mut offset = 0;
        for line in source.split_inclusive('\n') {
            let content = line.trim_end_matches(['\n', '\r']);
            if content == header {
                start = Some(offset);
            } else if start.is_some()
                && content
                    .strip_prefix("  ")
                    .is_some_and(|rest| !rest.starts_with(' ') && rest.ends_with(':'))
            {
                end = offset;
                break;
            }
            offset += line.len();
        }
        let start = start.unwrap_or_else(|| panic!("missing workflow fixture job: {job}"));
        let changed = changed(&source[start..end], from, to);
        format!("{}{}{}", &source[..start], changed, &source[end..])
    }

    #[test]
    fn intel_native_release_has_scoped_measured_deadline_headroom() {
        let job = "${{ matrix.target == 'x86_64-apple-darwin' && 310 || 240 }}";
        let step = "${{ matrix.target == 'x86_64-apple-darwin' && 270 || 210 }}";
        assert_eq!(job, NATIVE_JOB_TIMEOUT.as_str());
        assert_eq!(step, NATIVE_STEP_TIMEOUT.as_str());
        for_each_line_ending(RELEASE, |fixture| {
            assert_eq!(check_release_timeouts(fixture), Ok(()));
            for (from, to) in [
                (
                    job,
                    "${{ matrix.target == 'aarch64-apple-darwin' && 310 || 240 }}",
                ),
                (
                    job,
                    "${{ matrix.target == 'x86_64-apple-darwin' && 310 || 250 }}",
                ),
                (
                    step,
                    "${{ matrix.target == 'x86_64-apple-darwin' && 271 || 210 }}",
                ),
                (
                    step,
                    "${{ matrix.target == 'x86_64-apple-darwin' && 270 || 220 }}",
                ),
            ] {
                assert!(
                    check_release_timeouts(&change_job_fixture(
                        fixture,
                        "native_release_quality",
                        from,
                        to
                    ))
                    .is_err()
                );
            }
        });
    }

    #[test]
    fn mac_release_uses_only_the_approved_aggregate_job_envelopes() {
        for_each_line_ending(RELEASE, |fixture| {
            for (job, minimum) in [
                ("build", 85),
                ("native_release_quality", 240),
                ("smoke_homebrew", 75),
            ] {
                with_job_budget(fixture, job, |fields| {
                    assert_eq!(job_budget(job, fields), Ok(Some(minimum)));
                });
            }
            assert_eq!(check_release_timeouts(fixture), Ok(()));
        });
    }

    #[test]
    fn mac_release_rejects_arbitrary_budget_scope_and_cap_changes() {
        let intel_runner = format!(
            "os: {}",
            PROFILE.platform("x86_64-apple-darwin").runner_image
        );
        for_each_line_ending(RELEASE, |fixture| {
            for (job, from, to) in [
                (
                    "native_release_quality",
                    NATIVE_JOB_TIMEOUT.as_str(),
                    "${ matrix.target == 'x86_64-apple-darwin' && 311 || 240 }",
                ),
                (
                    "native_release_quality",
                    intel_runner.as_str(),
                    "os: macos-15",
                ),
                ("build", "&& 100 || 85", "&& 100 || 95"),
                (
                    "build",
                    "&& 145 || (matrix.target",
                    "&& 146 || (matrix.target",
                ),
                ("build", "&& 100 || 85", "&& 101 || 85"),
                (
                    "build",
                    "matrix.target == 'aarch64-apple-darwin'",
                    "matrix.target != 'aarch64-apple-darwin'",
                ),
                ("build", "os: ubuntu-24.04-arm", "os: macos-15"),
                (
                    "smoke_homebrew",
                    "timeout-minutes: 75",
                    "timeout-minutes: 76",
                ),
            ] {
                let invalid = change_job_fixture(fixture, job, from, to);
                assert!(
                    check_release_timeouts(&invalid).is_err(),
                    "{job}: {from} -> {to}"
                );
                with_job_budget(&invalid, job, |fields| {
                    assert!(job_budget(job, fields).is_err(), "{job}: {from} -> {to}");
                });
            }
            for (from, to) in [
                ("  smoke_homebrew:", "  unrelated_homebrew:"),
                (
                    "timeout-minutes: 75\n    env:\n      CI_FAILURE_DIAGNOSTIC_DIR: target/ci-failure-diagnostics\n      CI_FAILURE_DIAGNOSTIC_SCOPE: release-macos-",
                    "timeout-minutes: 91\n    env:\n      CI_FAILURE_DIAGNOSTIC_DIR: target/ci-failure-diagnostics\n      CI_FAILURE_DIAGNOSTIC_SCOPE: release-macos-",
                ),
                (
                    "      actions: read\n    timeout-minutes: 60\n    outputs:",
                    "      actions: read\n    timeout-minutes: 91\n    outputs:",
                ),
            ] {
                assert!(
                    check_release_timeouts(&changed(fixture, from, to)).is_err(),
                    "{from} -> {to}"
                );
            }
        });
    }
}
