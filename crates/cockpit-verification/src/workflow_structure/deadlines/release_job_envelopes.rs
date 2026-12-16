use super::{Fields, Node, TIMEOUT, scalar, timeout};
use saphyr_parser::ScalarStyle;

const BUILD_TIMEOUT: &str =
    "${{ (matrix.os == 'macos-15' || matrix.os == 'macos-15-intel') && 145 || 85 }}";
const STAGED_RUNNER: &str = "${{ needs.release_input_preflight.outputs.publish_target == 'x86_64-apple-darwin' && 'macos-15-intel' || 'macos-15' }}";
const MATRIX_RUNNER: &str = "${{ matrix.os }}";
const MAC_TARGETS: &[(&str, &str)] = &[
    ("aarch64-apple-darwin", "macos-15"),
    ("x86_64-apple-darwin", "macos-15-intel"),
];
const BUILD_TARGETS: &[(&str, &str)] = &[
    ("aarch64-apple-darwin", "macos-15"),
    ("x86_64-apple-darwin", "macos-15-intel"),
    ("aarch64-unknown-linux-gnu", "ubuntu-24.04-arm"),
    ("x86_64-unknown-linux-gnu", "ubuntu-24.04"),
    ("x86_64-pc-windows-msvc", "windows-2025"),
];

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
    for name in [
        "build",
        "smoke_homebrew",
        "staged_intel_candidate",
        "public_intel_acceptance",
    ] {
        let job = jobs
            .get(name)
            .ok_or_else(|| format!("missing approved Release job {name}"))?
            .map()?;
        job_budget(name, job)?;
    }
    Ok(())
}

pub(super) fn job_budget(name: &str, job: &Fields<'_>) -> Result<Option<u16>, String> {
    if !matches!(
        name,
        "build" | "smoke_homebrew" | "staged_intel_candidate" | "public_intel_acceptance"
    ) {
        return Ok(None);
    }
    let runner = scalar(job, "runs-on")?;
    let budget = match name {
        "build" => {
            let exact_timeout = matches!(job.get(TIMEOUT), Some(Node::Scalar(value, ScalarStyle::Plain)) if value.as_ref() == BUILD_TIMEOUT);
            if exact_timeout && runner == Some(MATRIX_RUNNER) && exact_matrix(job, BUILD_TARGETS)? {
                Some(85)
            } else {
                None
            }
        }
        "smoke_homebrew" if runner == Some(MATRIX_RUNNER) && exact_matrix(job, MAC_TARGETS)? => {
            timeout(job).filter(|minutes| *minutes == 75)
        }
        "staged_intel_candidate" if runner == Some(STAGED_RUNNER) => {
            timeout(job).filter(|minutes| *minutes == 135)
        }
        "public_intel_acceptance" if runner == Some("macos-15-intel") => {
            timeout(job).filter(|minutes| *minutes == 95)
        }
        "smoke_homebrew" | "staged_intel_candidate" | "public_intel_acceptance" => None,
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
    fn mac_release_uses_only_the_approved_aggregate_job_envelopes() {
        for_each_line_ending(RELEASE, |fixture| {
            for (job, minimum) in [
                ("build", 85),
                ("smoke_homebrew", 75),
                ("staged_intel_candidate", 135),
                ("public_intel_acceptance", 95),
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
        for_each_line_ending(RELEASE, |fixture| {
            for (job, from, to) in [
                ("build", "&& 145 || 85", "&& 145 || 95"),
                ("build", "&& 145 || 85", "&& 146 || 85"),
                (
                    "build",
                    "matrix.os == 'macos-15'",
                    "matrix.os != 'macos-15'",
                ),
                ("build", "os: ubuntu-24.04-arm", "os: macos-15"),
                (
                    "smoke_homebrew",
                    "timeout-minutes: 75",
                    "timeout-minutes: 76",
                ),
                (
                    "staged_intel_candidate",
                    "timeout-minutes: 135",
                    "timeout-minutes: 136",
                ),
                (
                    "public_intel_acceptance",
                    "timeout-minutes: 95",
                    "timeout-minutes: 96",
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
                ("  staged_intel_candidate:", "  unrelated_staged:"),
                ("  public_intel_acceptance:", "  unrelated_public:"),
                (
                    "timeout-minutes: 75\n    env:\n      CI_FAILURE_DIAGNOSTIC_DIR: target/ci-failure-diagnostics\n      CI_FAILURE_DIAGNOSTIC_SCOPE: release-macos-",
                    "timeout-minutes: 91\n    env:\n      CI_FAILURE_DIAGNOSTIC_DIR: target/ci-failure-diagnostics\n      CI_FAILURE_DIAGNOSTIC_SCOPE: release-macos-",
                ),
                (
                    "    runs-on: macos-15-intel\n    permissions:\n      contents: read\n    timeout-minutes: 95",
                    "    runs-on: ubuntu-24.04\n    permissions:\n      contents: read\n    timeout-minutes: 95",
                ),
                (
                    "      actions: read\n    timeout-minutes: 45\n    outputs:",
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
