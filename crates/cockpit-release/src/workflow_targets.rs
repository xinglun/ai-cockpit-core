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

fn check_same_lane_helper(body: &[&str]) -> Result<(), String> {
    let fail = || "each native build must validate and seal its own verified helper".to_owned();
    let (checkout, _) = named_step(
        body,
        "Checkout immutable workflow source for the helper verifier",
    )
    .ok_or_else(fail)?;
    let (compile, build) =
        named_step(body, "Build the platform release helper once").ok_or_else(fail)?;
    let (seal, seal_step) =
        named_step(body, "Seal the exact platform release helper with Rust").ok_or_else(fail)?;
    let (verify, _) = named_step(body, "Verify the prebuilt platform helper").ok_or_else(fail)?;
    let (upload, upload_step) =
        named_step(body, "Upload the verified platform helper").ok_or_else(fail)?;
    let (runtime, _) = named_step(body, "Build the target binary").ok_or_else(fail)?;
    if !(checkout < compile && compile < seal && seal < verify && verify < upload && upload < runtime)
        || !build.contains(&"        working-directory: target/release-helper-verifier-source")
        || !build.contains(&"        run: cargo build --locked --profile release-helper --package cockpit-cli --bin cockpit-release --target-dir ../release-helper-build")
        || seal_step.iter().filter_map(|line| line.strip_prefix("        run: ")).collect::<Vec<_>>()
            != ["target/release-helper-build/release-helper/${{ matrix.helper_binary }} seal-platform-helper --lane ${{ matrix.helper_artifact }}"]
        || !upload_step.contains(&"          name: cockpit-release-tool-${{ matrix.helper_artifact }}")
        || !upload_step.contains(&"            tools/${{ matrix.helper_binary }}")
        || !upload_step.contains(&"            tools/cockpit-release.sha256")
        || build.iter().chain(seal_step.iter()).any(|line| line.starts_with("        if:") || line.starts_with("        continue-on-error:"))
    {
        return Err(fail());
    }
    Ok(())
}

fn check_macos(workflow: &str, job: &str) -> Result<(), String> {
    let body = job_body(workflow, job);
    let rows = rows(&body, job)?;
    let artifact_key = "helper_artifact";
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
        let fail =
            || "macOS Release must validate the helper before mandatory native smoke".to_owned();
        let (verify, _) =
            named_step(&body, "Verify the prebuilt platform helper").ok_or_else(fail)?;
        let (intel, direct) =
            named_step(&body, "Smoke test the staged Intel archive directly").ok_or_else(fail)?;
        let (formula, step) =
            named_step(&body, "Install and uninstall the staged Formula").ok_or_else(fail)?;
        if !(verify < intel && intel < formula)
            || !required_step(&step)
            || !literal_property(
                &direct,
                "        if: ",
                "matrix.target == 'x86_64-apple-darwin'",
            )
            || direct
                .iter()
                .any(|line| line.starts_with("        continue-on-error:"))
            || !literal_property(
                &direct,
                "        run: ",
                "tools/cockpit-release run-smoke-archive --dist dist --target x86_64-apple-darwin",
            )
        {
            return Err(fail());
        }
        check_native_failure_diagnostics(&body, |step| runs_tool(step, "run-homebrew-smoke"))?;
        return native_helper_verification(&body, job, "${{ matrix.target }}");
    }
    check_same_lane_helper(&body)?;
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

fn property_block<'a>(body: &[&'a str], header: &str) -> Option<Vec<&'a str>> {
    let indentation = header.bytes().take_while(|byte| *byte == b' ').count();
    let mut matches = body.iter().enumerate().filter(|(_, line)| **line == header);
    let (index, _) = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some(
        body[index + 1..]
            .iter()
            .copied()
            .filter(|line| !line.trim().is_empty())
            .take_while(|line| line.bytes().take_while(|byte| *byte == b' ').count() > indentation)
            .collect(),
    )
}

fn required_step(lines: &[&str]) -> bool {
    !lines.iter().any(|line| {
        line.starts_with("        if:") || line.starts_with("        continue-on-error:")
    })
}

fn literal_property(lines: &[&str], prefix: &str, value: &str) -> bool {
    lines
        .iter()
        .filter_map(|line| line.strip_prefix(prefix))
        .eq([value])
}

fn linux_smoke_download(steps: &[&str], artifact: &str, destination: &str) -> Option<usize> {
    let mut matches = steps
        .iter()
        .enumerate()
        .filter(|(_, line)| line.starts_with("      - uses: actions/download-artifact@"))
        .filter_map(|(index, _)| {
            let step = steps[index + 1..]
                .iter()
                .copied()
                .take_while(|line| !line.starts_with("      - "))
                .collect::<Vec<_>>();
            let inputs = property_block(&step, "        with:")?;
            literal_property(&inputs, "          name: ", artifact).then_some((index, step, inputs))
        });
    let (index, step, inputs) = matches.next()?;
    (matches.next().is_none()
        && required_step(&step)
        && literal_property(&inputs, "          path: ", destination))
    .then_some(index)
}

fn check_linux_smoke(workflow: &str) -> Result<(), String> {
    let job = "smoke_linux";
    let body = job_body(workflow, job);
    let matrix_error = || format!("{job} must have one include matrix on its native runner");
    let strategy = property_block(&body, "    strategy:").ok_or_else(matrix_error)?;
    let matrix = property_block(&strategy, "      matrix:").ok_or_else(matrix_error)?;
    if matrix.first() != Some(&"        include:")
        || matrix
            .iter()
            .skip(1)
            .any(|line| !line.starts_with("          "))
        || !literal_property(&body, "    runs-on: ", "${{ matrix.os }}")
    {
        return Err(matrix_error());
    }
    let rows = rows(&body, job)?;
    let platforms = RELEASE_PLATFORMS
        .iter()
        .filter(|platform| platform.os == "linux");
    if rows.len() != platforms.clone().count() {
        return Err(format!(
            "{job} must include exactly the official Linux targets"
        ));
    }
    for platform in platforms {
        let target = platform.target;
        let runner = platform.runner_image;
        let artifact = format!("ubuntu-{}", platform.architecture);
        let mut lanes = rows
            .iter()
            .filter(|row| value(row, "target") == Some(target));
        let exact = lanes.next().is_some_and(|row| {
            row.len() == 3
                && value(row, "os") == Some(runner)
                && value(row, "helper_artifact") == Some(artifact.as_str())
        });
        if !exact || lanes.next().is_some() {
            return Err(format!(
                "{job} must bind one {target} lane to {runner} and {artifact}"
            ));
        }
    }

    let steps_error = || format!("{job} must download, verify, and run the same native lane");
    let steps = property_block(&body, "    steps:").ok_or_else(steps_error)?;
    let candidate =
        linux_smoke_download(&steps, "ai-cockpit-candidate", "dist").ok_or_else(steps_error)?;
    let helper = linux_smoke_download(
        &steps,
        "cockpit-release-tool-${{ matrix.helper_artifact }}",
        "tools",
    )
    .ok_or_else(steps_error)?;
    native_helper_verification(&steps, job, "${{ matrix.target }}")?;
    let (verify_index, _) =
        named_step(&steps, "Verify the prebuilt platform helper").ok_or_else(steps_error)?;
    let (smoke_index, smoke) =
        named_step(&steps, "Verify and run Linux archive").ok_or_else(steps_error)?;
    let run = "tools/cockpit-release run-smoke-archive --dist dist --target ${{ matrix.target }}";
    let run_property = format!("run: {run}");
    if candidate >= verify_index
        || helper >= verify_index
        || verify_index >= smoke_index
        || !required_step(&smoke)
        || !literal_property(&smoke, "        run: ", run)
        || steps
            .iter()
            .filter(|line| line.trim() == run_property)
            .count()
            != 1
    {
        return Err(steps_error());
    }
    check_native_failure_diagnostics(&body, |step| runs_tool(step, "run-smoke-archive"))
}

fn step_blocks<'a>(body: &'a [&'a str]) -> impl Iterator<Item = (usize, &'a [&'a str])> {
    body.iter().enumerate().filter_map(|(index, line)| {
        if !line.starts_with("      - ") {
            return None;
        }
        let end = body[index + 1..]
            .iter()
            .position(|line| line.starts_with("      - "))
            .map_or(body.len(), |offset| index + 1 + offset);
        Some((index, &body[index..end]))
    })
}

fn runs_tool(step: &[&str], operation: &str) -> bool {
    step.iter()
        .map(|line| line.trim().trim_start_matches("run: "))
        .any(|line| {
            let mut words = line.split_ascii_whitespace();
            words.next().is_some_and(|program| {
                program.ends_with("/cockpit-release") || program.ends_with("/cockpit-release.exe")
            }) && words.next() == Some(operation)
        })
}

pub fn check_native_failure_diagnostics(
    body: &[&str],
    is_native: impl Fn(&[&str]) -> bool,
) -> Result<(), String> {
    check_native_observation(
        body,
        is_native,
        "failure",
        "CI_FAILURE_DIAGNOSTIC_DIR",
        "ci-failure",
    )
}

pub fn check_native_comparison_observation(
    body: &[&str],
    is_native: impl Fn(&[&str]) -> bool,
) -> Result<(), String> {
    check_native_observation(
        body,
        is_native,
        "success",
        "CI_COMPARISON_DIAGNOSTIC_DIR",
        "ci-comparison",
    )
}

fn check_native_observation(
    body: &[&str],
    is_native: impl Fn(&[&str]) -> bool,
    outcome: &str,
    directory_key: &str,
    artifact_prefix: &str,
) -> Result<(), String> {
    let fail = || {
        format!("native jobs must retain separate bounded {outcome} observations after execution")
    };
    let env = property_block(body, "    env:").ok_or_else(fail)?;
    let declared = |key: &str| {
        let mut values = env.iter().filter_map(|line| line.strip_prefix(key));
        values.next().filter(|_| values.next().is_none())
    };
    let directory = declared(&format!("      {directory_key}: ")).ok_or_else(fail)?;
    let scope = declared("      CI_FAILURE_DIAGNOSTIC_SCOPE: ").ok_or_else(fail)?;
    if !directory
        .strip_prefix("target/")
        .is_some_and(|suffix| !suffix.is_empty())
        || !directory.split('/').all(|part| {
            !part.is_empty()
                && part
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        })
        || scope.is_empty()
    {
        return Err(fail());
    }
    let path = format!("{directory}/*.json");
    let when = format!("{outcome}() && hashFiles('{path}') != ''");
    let native = step_blocks(body)
        .filter(|(_, step)| is_native(step))
        .map(|(index, _)| index)
        .last()
        .ok_or_else(fail)?;
    let path_property = format!("path: {path}");
    let mut uploads = step_blocks(body)
        .filter(|(_, step)| step.iter().any(|line| line.trim_start() == path_property));
    let (upload, step) = uploads.next().ok_or_else(fail)?;
    let name = format!("{artifact_prefix}-{scope}-{}", "${{ github.run_attempt }}");
    if uploads.next().is_some()
        || upload <= native
        || !literal_property(step, "        if: ", &when)
        || !step
            .iter()
            .any(|line| line.starts_with("        uses: actions/upload-artifact@"))
        || !literal_property(step, "          name: ", &name)
        || !literal_property(step, "          path: ", &path)
        || !literal_property(step, "          if-no-files-found: ", "error")
        || (outcome == "success" && !literal_property(step, "        continue-on-error: ", "true"))
        || (outcome == "failure"
            && step
                .iter()
                .any(|line| line.starts_with("        continue-on-error:")))
    {
        return Err(fail());
    }
    Ok(())
}

fn check_windows_smoke(workflow: &str) -> Result<(), String> {
    let job = "smoke_windows";
    let body = job_body(workflow, job);
    let err = || "Windows Release must download, verify, and run its native archive".to_owned();
    let steps = property_block(&body, "    steps:").ok_or_else(err)?;
    let candidate = linux_smoke_download(&steps, "ai-cockpit-candidate", "dist").ok_or_else(err)?;
    let helper = linux_smoke_download(&steps, "cockpit-release-tool-windows-x86_64", "tools")
        .ok_or_else(err)?;
    let (verify, _) = named_step(&steps, "Verify the prebuilt platform helper").ok_or_else(err)?;
    let (smoke, native) = named_step(&steps, "Verify and run Windows archive").ok_or_else(err)?;
    if !literal_property(&body, "    runs-on: ", "windows-2025")
        || candidate >= verify
        || helper >= verify
        || verify >= smoke
        || !required_step(&native)
        || !literal_property(
            &native,
            "        run: ",
            "./tools/cockpit-release.exe run-smoke-archive --dist dist --target x86_64-pc-windows-msvc",
        )
    {
        return Err(err());
    }
    native_helper_verification(&steps, job, "x86_64-pc-windows-msvc")?;
    check_native_failure_diagnostics(&body, |step| runs_tool(step, "run-smoke-archive"))
}

pub fn check_homebrew_smoke(workflow: &str) -> Result<(), String> {
    check_macos(workflow, "smoke_homebrew")
}

fn check_release_stage_observation(
    workflow: &str,
    job: &str,
    required_operations: &[&str],
) -> Result<(), String> {
    let body = job_body(workflow, job);
    let fail =
        || format!("release {job} must record actual failed phases using immutable workflow tools");
    let env = property_block(&body, "    env:").ok_or_else(fail)?;
    if !literal_property(
        &env,
        "      VERIFIED_RELEASE_SOURCE_REVISION: ",
        "${{ needs.release_preflight.outputs.source_revision }}",
    ) {
        return Err(fail());
    }

    let (diagnosis, diagnostic) = step_blocks(&body)
        .find(|(_, step)| literal_property(step, "        id: ", "release_failure_diagnostics"))
        .ok_or_else(fail)?;
    let (compile, compiler) = step_blocks(&body)
        .find(|(_, step)| literal_property(step, "        id: ", "release_failure_recorder"))
        .ok_or_else(fail)?;
    if compile >= diagnosis
        || !literal_property(compiler, "        if: ", "failure()")
        || !literal_property(
            diagnostic,
            "        if: ",
            "failure() && steps.release_failure_recorder.outcome == 'success'",
        )
    {
        return Err(fail());
    }
    let (source_step, source) = compiler
        .iter()
        .find_map(|line| line.split_once("$GITHUB_WORKSPACE/"))
        .and_then(|(prefix, rest)| {
            rest.split_once("/tests/ci/workflow-tools.rs")
                .map(|(path, _)| (prefix, path))
        })
        .ok_or_else(fail)?;
    if source_step != r#"        run: rustc --edition=2024 -D warnings ""# {
        return Err(fail());
    }
    if !step_blocks(&body).any(|(index, step)| {
        index < compile
            && step
                .iter()
                .any(|line| line.contains("uses: actions/checkout@"))
            && literal_property(step, "          ref: ", "${{ github.workflow_sha }}")
            && literal_property(step, "          path: ", source)
            && literal_property(step, "          persist-credentials: ", "false")
    }) {
        return Err(fail());
    }
    for operation in required_operations {
        let (phase, step) = step_blocks(&body)
            .find(|(_, step)| {
                step.iter()
                    .any(|line| !line.contains("name: ") && line.contains(operation))
            })
            .ok_or_else(fail)?;
        let id = step
            .iter()
            .find_map(|line| line.strip_prefix("        id: "))
            .ok_or_else(fail)?;
        let expected = format!("          COCKPIT_OUTCOME_{id}: ${{{{ steps.{id}.outcome }}}}");
        let called = diagnostic.iter().any(|line| {
            line.strip_prefix(
                r#"        run: '"$RUNNER_TEMP/ci-release-diagnostics.exe" release-failure "#,
            )
            .and_then(|arguments| arguments.strip_suffix('\''))
            .is_some_and(|arguments| {
                arguments
                    .split_ascii_whitespace()
                    .any(|argument| argument == id)
            })
        });
        if !diagnostic.contains(&expected.as_str()) || !called || phase >= compile {
            return Err(fail());
        }
    }
    check_native_failure_diagnostics(&body, |step| step == diagnostic).map_err(|_| fail())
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
    check_macos(workflow, "build")?;
    check_macos(workflow, "smoke_homebrew")?;
    check_linux_smoke(workflow)?;
    check_windows_smoke(workflow)?;
    for job in ["smoke_homebrew", "smoke_linux", "smoke_windows"] {
        let body = job_body(workflow, job);
        if !body
            .iter()
            .filter_map(|line| line.strip_prefix("    needs: ["))
            .filter_map(|value| value.strip_suffix(']'))
            .any(|value| {
                let dependencies = value
                    .split(',')
                    .map(str::trim)
                    .collect::<std::collections::BTreeSet<_>>();
                dependencies.contains("release_policy") && dependencies.contains("verify")
            })
        {
            return Err(format!(
                "official release {job} must wait for candidate verification and release policy"
            ));
        }
    }
    check_release_stage_observation(
        workflow,
        "build",
        &[
            "cargo build --locked --profile release-helper",
            "seal-platform-helper --lane",
            "id: verify_release_checkout",
            "platform-verifier/Cargo.toml",
            "cargo build --locked --release --package cockpit-cli",
            "verify-macos-runtime --target",
            "package-build-artifacts --target",
            "uses: anchore/sbom-action@",
            "bind-build-sbom --target",
            "verify-build-source --target",
            "id: preview_native_install",
        ],
    )?;
    let staged_bootstrap = [
        "id: download_staged_driver",
        "id: missing_staged_driver",
        "id: staged_driver_source_mode",
        "id: verify_staged_driver",
        "id: install_staged_driver",
        "id: staged_candidate_download",
        "id: staged_helper_download",
        "id: restore_attempt",
    ];
    for (job, processes) in [
        (
            "staged_adopter_acceptance",
            &[
                "dispatch-staged install run",
                "dispatch-staged install seal",
            ][..],
        ),
        (
            "staged_adopter_upgrade_acceptance",
            &[
                "dispatch-staged upgrade resolve-pair",
                "dispatch-staged upgrade run",
                "dispatch-staged upgrade record-not-applicable",
                "dispatch-staged upgrade seal",
            ][..],
        ),
    ] {
        let required = staged_bootstrap
            .into_iter()
            .chain(processes.iter().copied())
            .collect::<Vec<_>>();
        check_release_stage_observation(workflow, job, &required)?;
    }
    Ok(())
}

#[cfg(test)]
fn release_workflow_fixture() -> &'static str {
    static SOURCE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        include_str!("../../../.github/workflows/release.yml").replace("\r\n", "\n")
    });
    SOURCE.as_str()
}

#[cfg(test)]
mod linux_smoke_tests {
    use super::*;

    const ARM_ROW: &str = "          - os: ubuntu-24.04-arm\n            target: aarch64-unknown-linux-gnu\n            helper_artifact: ubuntu-arm64\n";

    fn change_linux_job(from: &str, to: &str) -> String {
        let (before, rest) = release_workflow_fixture()
            .split_once("\n  smoke_linux:\n")
            .unwrap();
        let (body, after) = rest.split_once("\n  smoke_windows:\n").unwrap();
        assert!(body.contains(from));
        let body = body.replacen(from, to, 1);
        format!("{before}\n  smoke_linux:\n{body}\n  smoke_windows:\n{after}")
    }

    #[test]
    fn official_release_preflight_rejects_skipped_native_smoke_and_missing_diagnostics() {
        assert!(check_official_targets(release_workflow_fixture()).is_ok());
        for (original, mutated) in [
            (
                "      - name: Install and uninstall the staged Formula\n",
                "      - name: Install and uninstall the staged Formula\n        if: false\n",
            ),
            (
                "      - name: Verify and run Windows archive\n",
                "      - name: Verify and run Windows archive\n        continue-on-error: true\n",
            ),
            (
                "          path: target/ci-failure-diagnostics/*.json",
                "          path: target/wrong-diagnostics/*.json",
            ),
        ] {
            assert!(release_workflow_fixture().contains(original));
            assert!(
                check_official_targets(&release_workflow_fixture().replacen(original, mutated, 1))
                    .is_err(),
                "{original}"
            );
        }
    }

    #[test]
    fn release_failure_gate_rejects_mismatched_phase_and_mutable_collector_source() {
        assert!(check_official_targets(release_workflow_fixture()).is_ok());
        let (before, staging) = release_workflow_fixture()
            .split_once("\n  staged_adopter_acceptance:\n")
            .unwrap();
        let missing = staging.replacen(
            "      VERIFIED_RELEASE_SOURCE_REVISION: ${{ needs.release_preflight.outputs.source_revision }}\n",
            "",
            1,
        );
        assert_ne!(missing, staging);
        assert!(
            check_official_targets(&format!(
                "{before}\n  staged_adopter_acceptance:\n{missing}"
            ))
            .is_err()
        );

        for (before, after) in [
            (
                "COCKPIT_OUTCOME_staged_upgrade: ${{ steps.staged_upgrade.outcome }}",
                "COCKPIT_OUTCOME_staged_upgrade: ${{ steps.seal_staged_upgrade.outcome }}",
            ),
            (
                "ref: ${{ github.workflow_sha }}
          path: target/release-diagnostic-source",
                "ref: main
          path: target/release-diagnostic-source",
            ),
        ] {
            assert!(release_workflow_fixture().contains(before));
            assert!(
                check_official_targets(&release_workflow_fixture().replace(before, after)).is_err()
            );
        }
    }

    #[test]
    fn official_targets_require_both_native_linux_smoke_lanes() {
        assert_eq!(check_official_targets(release_workflow_fixture()), Ok(()));
        for (from, to) in [
            (ARM_ROW, ""),
            ("ubuntu-24.04-arm\n", "ubuntu-24.04\n"),
            (
                "target: aarch64-unknown-linux-gnu",
                "target: x86_64-unknown-linux-gnu",
            ),
            (
                "helper_artifact: ubuntu-arm64",
                "helper_artifact: ubuntu-x86_64",
            ),
            ("    runs-on: ${{ matrix.os }}", "    runs-on: ubuntu-24.04"),
        ] {
            assert!(
                check_official_targets(&change_linux_job(from, to))
                    .is_err_and(|error| error.contains("smoke_linux")),
                "{from:?} -> {to:?}"
            );
        }
    }

    #[test]
    fn official_targets_require_the_same_linux_bundle_helper_verifier_and_runtime_target() {
        for (from, to) in [
            ("name: ai-cockpit-candidate", "name: wrong-bundle"),
            (
                "name: cockpit-release-tool-${{ matrix.helper_artifact }}",
                "name: cockpit-release-tool-ubuntu-x86_64",
            ),
            ("ref: ${{ github.workflow_sha }}", "ref: ${{ github.sha }}"),
            (
                "TARGET: ${{ matrix.target }}",
                "TARGET: x86_64-unknown-linux-gnu",
            ),
            (
                "run-smoke-archive --dist dist --target ${{ matrix.target }}",
                "run-smoke-archive --dist dist --target x86_64-unknown-linux-gnu",
            ),
            (
                "- name: Verify and run Linux archive\n",
                "- name: Verify and run Linux archive\n        if: false\n",
            ),
        ] {
            assert!(
                check_official_targets(&change_linux_job(from, to))
                    .is_err_and(|error| error.contains("smoke_linux")),
                "{from:?} -> {to:?}"
            );
        }
    }

    #[test]
    fn official_targets_still_reject_a_non_zip_windows_build() {
        let (before, windows) = release_workflow_fixture()
            .split_once("target: x86_64-pc-windows-msvc\n            archive: zip")
            .unwrap();
        let bad =
            format!("{before}target: x86_64-pc-windows-msvc\n            archive: tar.gz{windows}");
        assert!(
            check_official_targets(&bad)
                .is_err_and(|error| error.contains("x86_64-pc-windows-msvc"))
        );
    }
}

#[cfg(test)]
mod per_target_pipeline_tests {
    use super::*;

    #[test]
    fn five_native_targets_keep_helper_and_packaging_in_one_lane() {
        let workflow = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../.github/workflows/release.yml"
        ));
        assert!(check_official_targets(workflow).is_ok());
        let build = job_body(workflow, "build");
        let needs = build.iter().find(|line| line.starts_with("    needs: "));
        assert_eq!(
            needs.copied(),
            Some("    needs: [release_input_preflight, release_preflight]"),
            "native packaging must start after source preflight without waiting for full source quality"
        );
        for job in ["aggregate", "attest", "publish"] {
            let dependencies = job_body(workflow, job);
            let dependencies = dependencies
                .iter()
                .find_map(|line| line.strip_prefix("    needs: ["))
                .and_then(|items| items.strip_suffix(']'))
                .unwrap_or_else(|| panic!("{job} lacks declared release dependencies"));
            assert!(
                dependencies
                    .split(',')
                    .map(str::trim)
                    .any(|id| id == "source_quality"),
                "{job} must still require independent source quality"
            );
        }
        for step in [
            "Build the platform release helper once",
            "Seal the exact platform release helper with Rust",
            "Verify the prebuilt platform helper",
            "Build the target binary",
            "Package the exact archive layout",
            "Generate SPDX SBOM",
            "Bind SBOM to the release version",
            "Seal the platform archive and SBOM source",
        ] {
            assert!(
                named_step(&build, step).is_some(),
                "shared five-target build lost {step}"
            );
        }
    }

    #[test]
    fn official_target_guard_accepts_both_workflow_line_endings() {
        let lf = release_workflow_fixture();
        let crlf = lf.replace('\n', "\r\n");
        assert_eq!(check_official_targets(lf), Ok(()));
        assert_eq!(check_official_targets(&crlf), Ok(()));
    }

    #[test]
    fn native_matrix_rejects_reintroduced_helpers_and_wrong_platform_inputs() {
        let workflow = release_workflow_fixture();
        for (old, new) in [
            (
                "working-directory: target/release-helper-verifier-source",
                "working-directory: .",
            ),
            (
                "target/release-helper-build/release-helper/${{ matrix.helper_binary }} seal-platform-helper",
                "tools/${{ matrix.helper_binary }} seal-platform-helper",
            ),
            (
                "seal-platform-helper --lane ${{ matrix.helper_artifact }}",
                "seal-platform-helper --lane ubuntu-x86_64",
            ),
            ("tools/cockpit-release.sha256", "tools/unverified.sha256"),
            (
                "os: ubuntu-24.04-arm\n            target: aarch64-unknown-linux-gnu",
                "os: ubuntu-24.04\n            target: aarch64-unknown-linux-gnu",
            ),
            (
                "target: x86_64-pc-windows-msvc\n            archive: zip",
                "target: x86_64-pc-windows-msvc\n            archive: tar.gz",
            ),
            (
                "target: x86_64-apple-darwin\n            archive: tar.gz",
                "target: aarch64-apple-darwin\n            archive: tar.gz",
            ),
        ] {
            let changed = workflow.replacen(old, new, 1);
            assert_ne!(changed, workflow);
            assert!(check_official_targets(&changed).is_err(), "{old}");
        }
    }
}
