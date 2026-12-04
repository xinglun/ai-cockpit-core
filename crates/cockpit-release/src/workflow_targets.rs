use crate::manifest::RELEASE_PLATFORMS;

pub fn official_release_targets() -> impl Iterator<Item = &'static str> {
    RELEASE_PLATFORMS.iter().map(|platform| platform.target)
}

pub(crate) fn job_body<'a>(workflow: &'a str, job: &str) -> Vec<&'a str> {
    let header = format!("  {job}:");
    workflow
        .lines()
        .skip_while(|line| *line != header)
        .skip(1)
        .take_while(|line| line.is_empty() || line.starts_with("    "))
        .collect()
}

fn rows<'a>(body: &[&'a str], job: &str) -> Result<Vec<Vec<(&'a str, &'a str)>>, String> {
    if !body.contains(&"    runs-on: ${{ matrix.os }}") {
        return Err(format!("{job} must use its matrix runner"));
    }

    let mut rows = Vec::new();
    for line in body
        .iter()
        .copied()
        .skip_while(|line| *line != "        include:")
        .skip(1)
        .take_while(|line| line.starts_with("          "))
    {
        if let Some(os) = line.strip_prefix("          - os: ") {
            rows.push(vec![("os", os)]);
        } else if let Some(row) = rows.last_mut()
            && let Some((key, value)) = line.trim().split_once(": ")
        {
            row.push((key, value));
        }
    }
    Ok(rows)
}

fn value<'a>(row: &[(&str, &'a str)], key: &str) -> Option<&'a str> {
    let mut values = row
        .iter()
        .filter_map(|(name, value)| (*name == key).then_some(*value));
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

fn named_step<'a>(body: &[&'a str], name: &str) -> Option<(usize, Vec<&'a str>)> {
    let header = format!("      - name: {name}");
    let mut matches = body
        .iter()
        .enumerate()
        .filter_map(|(index, line)| (*line == header).then_some(index));
    let start = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let lines = body[start + 1..]
        .iter()
        .copied()
        .take_while(|line| !line.starts_with("      - "))
        .collect();
    Some((start, lines))
}

fn native_helper_verification(body: &[&str], job: &str, target: &str) -> Result<(), String> {
    let failure =
        || format!("{job} must verify the native helper from the immutable workflow source");
    let (checkout_index, checkout) = named_step(
        body,
        "Checkout immutable workflow source for the helper verifier",
    )
    .ok_or_else(failure)?;
    let (verify_index, verify) =
        named_step(body, "Verify the prebuilt platform helper").ok_or_else(failure)?;
    let required_checkout = [
        "          ref: ${{ github.workflow_sha }}",
        "          path: target/release-helper-verifier-source",
        "          persist-credentials: false",
    ];
    let run = r#"        run: cargo run --quiet --locked --manifest-path "$GITHUB_WORKSPACE/target/release-helper-verifier-source/tests/ci/gate-plan-artifact/platform-verifier/Cargo.toml" --target-dir "$RUNNER_TEMP/release-helper-verifier""#;
    let target_binding = format!("          TARGET: {target}");
    if checkout_index >= verify_index
        || !checkout
            .iter()
            .any(|line| line.starts_with("        uses: actions/checkout@"))
        || !required_checkout.iter().all(|line| checkout.contains(line))
        || !verify.contains(&"        working-directory: ${{ runner.temp }}")
        || !verify.contains(&"        shell: bash")
        || !verify.contains(&"        env:")
        || verify
            .iter()
            .filter(|line| line.starts_with("          TARGET:"))
            .copied()
            .collect::<Vec<_>>()
            != [target_binding.as_str()]
        || !verify.contains(&run)
        || checkout.iter().chain(verify.iter()).any(|line| {
            line.starts_with("        if:") || line.starts_with("        continue-on-error:")
        })
    {
        return Err(failure());
    }
    Ok(())
}

fn formula_smoke_steps(body: &[&str]) -> Result<(), String> {
    let verify = "Verify the prebuilt platform helper";
    let install = "Install and uninstall the staged Formula";
    for step in [verify, install] {
        let header = format!("      - name: {step}");
        let step_body = body
            .iter()
            .copied()
            .skip_while(|line| *line != header)
            .skip(1)
            .take_while(|line| !line.starts_with("      - "));
        let mut bindings = step_body
            .clone()
            .skip_while(|line| *line != "        env:")
            .skip(1)
            .take_while(|line| line.starts_with("          "))
            .filter_map(|line| {
                let (key, target) = line.trim().split_once(':')?;
                (key.trim_end() == "TARGET").then_some(target.trim())
            });
        if bindings.next() != Some("${{ matrix.target }}") || bindings.next().is_some() {
            return Err(format!(
                "smoke_homebrew step {step} must use exactly one matrix target binding"
            ));
        }
        if step == install
            && !step_body.map(str::trim).any(|line| {
                line == r#"tools/cockpit-release run-homebrew-smoke --dist dist --target "$TARGET""#
            })
        {
            return Err(
                "smoke_homebrew must run the native architecture-bound Formula smoke".to_owned(),
            );
        }
    }
    Ok(())
}

fn check_macos(workflow: &str, job: &str) -> Result<(), String> {
    let body = job_body(workflow, job);
    let rows = rows(&body, job)?;
    let artifact_key = if job == "release_tools" {
        "artifact"
    } else {
        "helper_artifact"
    };
    for platform in RELEASE_PLATFORMS
        .iter()
        .filter(|platform| platform.os == "macos")
    {
        let os = platform.runner_image;
        let target = platform.target;
        let artifact = format!("{}-{}", platform.os, platform.architecture);
        let mut candidates = rows.iter().filter(|row| {
            row.iter().any(|&(key, candidate)| {
                (key == "os" && candidate == os)
                    || (key == "target" && candidate == target)
                    || (key == artifact_key && candidate == artifact)
            })
        });
        let valid = candidates.next().is_some_and(|row| {
            value(row, "os") == Some(os)
                && value(row, artifact_key) == Some(artifact.as_str())
                && match job {
                    "release_tools" => value(row, "binary") == Some("cockpit-release"),
                    "build" => {
                        value(row, "target") == Some(target)
                            && value(row, "archive") == Some(platform.extension)
                            && value(row, "helper_binary") == Some("cockpit-release")
                    }
                    _ => value(row, "target") == Some(target),
                }
        }) && candidates.next().is_none();
        if !valid {
            return Err(format!(
                "{job} must bind one {target} lane to {os} and {artifact}"
            ));
        }
    }
    if job == "smoke_homebrew" {
        formula_smoke_steps(&body)?;
        return native_helper_verification(&body, job, "${{ matrix.target }}");
    }
    if job == "release_tools" {
        let build = body.iter().position(|line| {
            line.trim()
                == "run: cargo build --locked --profile release-helper --package cockpit-cli --bin cockpit-release"
        });
        let seal = body.iter().position(|line| line.trim() == r#"run: '"target/release-helper/$HELPER_BINARY" seal-platform-helper --lane "$HELPER_ARTIFACT"'"#);
        let upload = body
            .iter()
            .position(|line| line.trim() == "name: cockpit-release-tool-${{ matrix.artifact }}");
        if !matches!((build, seal, upload), (Some(build), Some(seal), Some(upload)) if build < seal && seal < upload)
        {
            return Err(
                "release_tools must seal the native platform helper before upload".to_owned(),
            );
        }
        if ![
            "target/release-helper/${{ matrix.binary }}",
            "target/release-helper/cockpit-release.sha256",
        ]
        .iter()
        .all(|expected| {
            body[upload.expect("validated helper upload")..]
                .iter()
                .any(|line| line.trim() == *expected)
        }) {
            return Err(
                "release_tools must upload the fast-profile helper and its own checksum".into(),
            );
        }
        return Ok(());
    }
    native_helper_verification(&body, job, "${{ matrix.target }}")?;
    if !body.iter().any(|line| {
        line.trim()
            == r#"run: tools/${{ matrix.helper_binary }} verify-macos-runtime --target "$TARGET""#
    }) {
        return Err(format!(
            "{job} must enforce the native Mac and Mach-O architecture"
        ));
    }
    Ok(())
}

pub fn check_homebrew_smoke(workflow: &str) -> Result<(), String> {
    check_macos(workflow, "smoke_homebrew")
}

pub fn check_official_targets(workflow: &str) -> Result<(), String> {
    let build_job = job_body(workflow, "build");
    let build = rows(&build_job, "build")?;
    for platform in &RELEASE_PLATFORMS {
        let target = platform.target;
        let mut matching = build
            .iter()
            .filter(|row| value(row, "target") == Some(target));
        let (Some(row), None) = (matching.next(), matching.next()) else {
            return Err(format!(
                "official release matrix must include exactly one target: {target}"
            ));
        };
        if value(row, "os") != Some(platform.runner_image)
            || value(row, "archive") != Some(platform.extension)
        {
            return Err(format!(
                "official release matrix must bind {target} to {} and {}",
                platform.runner_image, platform.extension
            ));
        }
    }
    if build.len() != official_release_targets().count() {
        return Err("official release matrix contains an unexpected build lane".to_owned());
    }
    if !build_job.iter().any(|line| {
        line.trim() == "run: cargo build --locked --release --package cockpit-cli --bin ai-cockpit --target ${{ matrix.target }}"
    }) {
        return Err("shipping binaries must keep the release profile for every target".into());
    }
    check_macos(workflow, "release_tools")?;
    check_macos(workflow, "build")?;
    native_helper_verification(
        &job_body(workflow, "smoke_linux"),
        "smoke_linux",
        "${{ matrix.target }}",
    )?;
    native_helper_verification(
        &job_body(workflow, "smoke_windows"),
        "smoke_windows",
        "x86_64-pc-windows-msvc",
    )
}

const MAX_WORKFLOW_JOB_MINUTES: u16 = 90;
const MIN_CLEANUP_MINUTES: u16 = 10;

fn literal_timeout<'a>(lines: impl Iterator<Item = &'a str>, prefix: &str) -> Option<u16> {
    let mut times = lines.filter_map(|line| line.strip_prefix(prefix));
    let minutes = times.next()?.parse::<u16>().ok()?;
    (minutes > 0 && times.next().is_none()).then_some(minutes)
}

fn check_workflow_timeouts(workflow: &str, critical: &[(&str, &str, u16)]) -> Result<(), String> {
    let mut jobs = std::collections::BTreeMap::new();
    let mut current = None;
    for line in workflow
        .lines()
        .skip_while(|line| *line != "jobs:")
        .skip(1)
        .take_while(|line| line.is_empty() || line.starts_with(' ') || line.starts_with('#'))
    {
        if let Some(job) = line
            .strip_prefix("  ")
            .and_then(|line| line.strip_suffix(':'))
            .filter(|job| {
                !job.is_empty()
                    && job
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            })
        {
            if jobs.insert(job, Vec::new()).is_some() {
                return Err(format!("duplicate workflow job: {job}"));
            }
            current = Some(job);
        } else if let Some(lines) = current.and_then(|job| jobs.get_mut(job)) {
            lines.push(line);
        }
    }
    if jobs.is_empty() {
        return Err("workflow must declare jobs with explicit timeout budgets".to_owned());
    }
    for (job, lines) in &jobs {
        let timeout = literal_timeout(lines.iter().copied(), "    timeout-minutes: ");
        if !timeout.is_some_and(|minutes| minutes <= MAX_WORKFLOW_JOB_MINUTES) {
            return Err(format!(
                "{job} must declare one integer timeout from 1 to {MAX_WORKFLOW_JOB_MINUTES} minutes"
            ));
        }
    }
    for &(job, name, max_step_minutes) in critical {
        let invalid = || {
            format!(
                "{job}/{name} needs a bounded timeout and at least {MIN_CLEANUP_MINUTES} minutes of job budget for cleanup and diagnostics"
            )
        };
        let lines = jobs.get(job).ok_or_else(invalid)?;
        let (_, step) = named_step(lines, name).ok_or_else(invalid)?;
        let max_job_minutes =
            literal_timeout(lines.iter().copied(), "    timeout-minutes: ").ok_or_else(invalid)?;
        let step_minutes = literal_timeout(step.iter().copied(), "        timeout-minutes: ")
            .ok_or_else(invalid)?;
        if step_minutes > max_step_minutes
            || max_job_minutes.saturating_sub(step_minutes) < MIN_CLEANUP_MINUTES
            || lines
                .iter()
                .any(|line| line.starts_with("    continue-on-error:"))
            || step
                .iter()
                .any(|line| line.starts_with("        continue-on-error:"))
        {
            return Err(invalid());
        }
    }
    Ok(())
}

pub fn check_ci_timeouts(workflow: &str) -> Result<(), String> {
    check_workflow_timeouts(
        workflow,
        &[
            ("quality", "run repository gates exactly once", 45),
            ("macos-workspace", "Run exact Mac workspace suite", 45),
            (
                "windows-runtime-suites",
                "verify Windows directory-handle containment regressions",
                35,
            ),
        ],
    )
}

pub fn check_release_timeouts(workflow: &str) -> Result<(), String> {
    check_workflow_timeouts(
        workflow,
        &[
            ("source_quality", "Run source quality gates", 45),
            ("build", "Build the target binary", 65),
        ],
    )
}

#[cfg(test)]
mod timeout_tests {
    use super::*;

    #[test]
    fn requires_job_and_step_limits_without_soft_failure() {
        let workflow = "jobs:\n  quality:\n    timeout-minutes: 75\n    steps:\n      - name: Run gates\n        timeout-minutes: 45\n        run: test\n  other-2:\n    timeout-minutes: 20\n";
        let critical = [("quality", "Run gates", 45)];
        assert_eq!(check_workflow_timeouts(workflow, &critical), Ok(()));
        for invalid in [
            workflow.replace("    timeout-minutes: 20\n", ""),
            workflow.replace("timeout-minutes: 75", "timeout-minutes: 360"),
            workflow.replace("timeout-minutes: 75", "timeout-minutes: 54"),
            workflow.replace("timeout-minutes: 45", "timeout-minutes: 46"),
            workflow.replace(
                "timeout-minutes: 45",
                "timeout-minutes: 45\n        continue-on-error: true",
            ),
            workflow.replace(
                "timeout-minutes: 45",
                "timeout-minutes: 45\n        timeout-minutes: 46",
            ),
            workflow.replace(
                "timeout-minutes: 75",
                "timeout-minutes: 75\n    continue-on-error: true",
            ),
        ] {
            assert!(
                check_workflow_timeouts(&invalid, &critical).is_err(),
                "{invalid}"
            );
        }
    }
}
