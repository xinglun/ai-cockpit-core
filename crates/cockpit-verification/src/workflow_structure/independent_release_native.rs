use super::{
    Fields, Node, absent, child, child_map, exact_inputs, exact_keys, exact_pairs, required_scalar,
    scalar, unique_step,
};
use crate::action_runtime_policy::has_approved_action_pin;
use crate::workflow_structure::deadlines::{NATIVE_JOB_TIMEOUT, NATIVE_STEP_TIMEOUT};

pub(in crate::workflow_structure) const SOURCE_IF: &str = "always() && !cancelled() && needs.release_input_preflight.result == 'success' && needs.release_preflight.result == 'success' && (needs.release_input_preflight.outputs.plan_mode == 'normal_release' || needs.release_input_preflight.outputs.plan_mode == 'source_only_release') && needs.native_release_quality.result == 'success'";
pub(in crate::workflow_structure) const SOURCE_NEEDS: &[&str] = &[
    "native_release_quality",
    "release_input_preflight",
    "release_preflight",
];
pub(in crate::workflow_structure) const NATIVE_JOB_IF: &str = "needs.release_input_preflight.outputs.plan_mode == 'normal_release' || needs.release_input_preflight.outputs.plan_mode == 'source_only_release'";
const PLAN_ENV: &str = "${{ needs.release_input_preflight.outputs.plan_digest }}";
const SOURCE_ENV: &str = "${{ needs.release_preflight.outputs.source_revision }}";
pub(in crate::workflow_structure) const NATIVE_COMMAND: &str = "target/release/ai-cockpit${{ runner.os == 'Windows' && '.exe' || '' }} __repository-gate-execute --release-session --repo .";
pub(in crate::workflow_structure) const JOIN_COMMAND: &str =
    "target/release/ai-cockpit __repository-gate-execute --release-join --repo release-source";
use crate::workflow_structure::workflow_profile::{PROFILE, rust_channel};

const FETCH_COMMANDS: &[&str] = &[
    "cargo fetch --locked",
    "cargo fetch --locked --manifest-path tests/ci/repository-prechecks/Cargo.toml",
    "cargo fetch --locked --manifest-path tests/ci/gate-plan-artifact/Cargo.toml",
    "cargo fetch --locked --manifest-path tests/ci/development-check/Cargo.toml",
    "cargo fetch --locked --manifest-path tests/ci/release-close-deadline/Cargo.toml",
    "cargo fetch --locked --manifest-path tests/ci/gate-plan-artifact/platform-verifier/Cargo.toml",
];

pub(in crate::workflow_structure) fn native_launch(
    job: &str,
    id: &str,
    shell: Option<&str>,
    run: &str,
) -> bool {
    match (job, id, shell) {
        ("native_release_quality", "", None) => run == "git config --local core.autocrlf false",
        ("native_release_quality", "", Some("bash")) => run
            .lines()
            .map(str::trim)
            .eq(FETCH_COMMANDS.iter().copied()),
        ("native_release_quality", "independent_native_gates", Some("bash")) => {
            run == NATIVE_COMMAND
        }
        ("source_quality", "native_release_join", None) => run == JOIN_COMMAND,
        _ => false,
    }
}

fn approved_action(fields: &Fields<'_>, action: &str) -> Result<(), String> {
    let uses = scalar(fields, "uses")?.unwrap_or("");
    if uses.split_once('@').map(|parts| parts.0) != Some(action) || !has_approved_action_pin(uses) {
        return Err(format!("independent Release requires approved {action}"));
    }
    Ok(())
}

fn action_step(fields: &Fields<'_>, action: &str, required: &[&str]) -> Result<(), String> {
    exact_keys(fields, required, &["name"])?;
    approved_action(fields, action)
}

fn lines(fields: &Fields<'_>, key: &str, expected: &[&str]) -> Result<(), String> {
    if !scalar(fields, key)?
        .is_some_and(|value| value.lines().map(str::trim).eq(expected.iter().copied()))
    {
        return Err(format!(
            "independent Release {key} differs from exact registered lines"
        ));
    }
    Ok(())
}

fn artifact_step<'t, 's>(
    steps: &'t [Node<'s>],
    name: &str,
) -> Result<(usize, &'t Fields<'s>), String> {
    unique_step(steps, name, |step| {
        Ok(step
            .get("with")
            .map(Node::map)
            .transpose()?
            .map(|with| scalar(with, "name"))
            .transpose()?
            .flatten()
            == Some(name))
    })
}

pub(in crate::workflow_structure) fn source_condition(job: &Fields<'_>) -> Result<(), String> {
    if !scalar(job, "if")?.is_some_and(|value| {
        value
            .split_ascii_whitespace()
            .eq(SOURCE_IF.split_ascii_whitespace())
    }) {
        return Err("independent Release source_quality condition must check both preflights and native matrix success".into());
    }
    Ok(())
}

pub(in crate::workflow_structure) fn validate(root: &Fields<'_>) -> Result<usize, String> {
    let input = child_map(
        child_map(
            child_map(child_map(root, "on")?, "workflow_dispatch")?,
            "inputs",
        )?,
        "source_only_release_branch",
    )?;
    required_scalar(input, "type", "boolean")?;
    required_scalar(input, "required", "false")?;
    required_scalar(input, "default", "false")?;
    let jobs = child_map(root, "jobs")?;
    let native = child_map(jobs, "native_release_quality")?;
    exact_keys(
        native,
        &[
            "if",
            "needs",
            "strategy",
            "runs-on",
            "permissions",
            "timeout-minutes",
            "steps",
        ],
        &["name"],
    )?;
    required_scalar(native, "if", NATIVE_JOB_IF)?;
    let needs = child(native, "needs")?
        .seq()?
        .iter()
        .map(Node::scalar)
        .collect::<Result<Vec<_>, _>>()?;
    if needs != ["release_input_preflight", "release_preflight"] {
        return Err("independent Release matrix preflight dependencies differ".into());
    }
    required_scalar(native, "runs-on", "${{ matrix.os }}")?;
    required_scalar(native, "timeout-minutes", NATIVE_JOB_TIMEOUT.as_str())?;
    exact_pairs(child_map(native, "permissions")?, &[("contents", "read")])?;
    let strategy = child_map(native, "strategy")?;
    exact_keys(strategy, &["fail-fast", "matrix"], &[])?;
    required_scalar(strategy, "fail-fast", "false")?;
    let matrix = child_map(strategy, "matrix")?;
    exact_keys(matrix, &["include"], &[])?;
    let include = child(matrix, "include")?.seq()?;
    if include.len() != PROFILE.current.len() {
        return Err("independent Release requires exactly five native hosts".into());
    }
    for (row, platform) in include.iter().zip(PROFILE.ordered()) {
        exact_pairs(
            row.map()?,
            &[("os", &platform.runner_image), ("target", &platform.target)],
        )?;
    }

    let [
        checkout,
        config,
        toolchain,
        download,
        fetch,
        build,
        execute,
        upload,
        diagnostics,
    ] = child(native, "steps")?.seq()?
    else {
        return Err("independent Release native steps missing, duplicated or reordered".into());
    };
    let checkout = checkout.map()?;
    action_step(checkout, "actions/checkout", &["uses", "with", "env"])?;
    exact_inputs(
        checkout,
        &[
            ("ref", SOURCE_ENV),
            ("fetch-depth", "0"),
            ("persist-credentials", "false"),
        ],
    )?;
    exact_pairs(
        child_map(checkout, "env")?,
        &[
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "core.autocrlf"),
            ("GIT_CONFIG_VALUE_0", "false"),
        ],
    )?;
    let config = config.map()?;
    exact_keys(config, &["run"], &["name"])?;
    required_scalar(config, "run", "git config --local core.autocrlf false")?;
    let toolchain = toolchain.map()?;
    action_step(toolchain, "dtolnay/rust-toolchain", &["uses", "with"])?;
    exact_inputs(
        toolchain,
        &[
            ("toolchain", rust_channel()),
            ("components", "rustfmt, clippy"),
        ],
    )?;
    let download = download.map()?;
    action_step(download, "actions/download-artifact", &["uses", "with"])?;
    exact_inputs(
        download,
        &[
            ("name", PROFILE.evidence_names.native_preflight.as_str()),
            ("path", "target"),
        ],
    )?;
    let fetch = fetch.map()?;
    exact_keys(fetch, &["shell", "run"], &["name"])?;
    required_scalar(fetch, "shell", "bash")?;
    lines(fetch, "run", FETCH_COMMANDS)?;
    let build = build.map()?;
    exact_keys(build, &["env", "run"], &["name"])?;
    required_scalar(
        build,
        "run",
        "cargo build --locked --offline --release -p cockpit-cli --bin ai-cockpit",
    )?;
    exact_pairs(child_map(build, "env")?, &[("CARGO_INCREMENTAL", "0")])?;
    let execute = execute.map()?;
    exact_keys(
        execute,
        &["id", "shell", "timeout-minutes", "env", "run"],
        &["name"],
    )?;
    required_scalar(execute, "id", "independent_native_gates")?;
    required_scalar(execute, "shell", "bash")?;
    required_scalar(execute, "timeout-minutes", NATIVE_STEP_TIMEOUT.as_str())?;
    required_scalar(execute, "run", NATIVE_COMMAND)?;
    exact_pairs(
        child_map(execute, "env")?,
        &[
            ("AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST", PLAN_ENV),
            (
                "AI_COCKPIT_RELEASE_SOURCE_TREE",
                "${{ needs.release_preflight.outputs.source_tree }}",
            ),
            ("AI_COCKPIT_RELEASE_NATIVE_TARGET", "${{ matrix.target }}"),
            ("CARGO_PROFILE_DEV_DEBUG", "0"),
            ("CARGO_PROFILE_TEST_DEBUG", "0"),
            ("CARGO_INCREMENTAL", "0"),
            (
                "WORKSPACE_TEST_WORKERS",
                &PROFILE.budgets.release_workspace_workers.to_string(),
            ),
            ("WORKSPACE_TEST_SCHEDULE", "independent"),
        ],
    )?;
    let upload = upload.map()?;
    action_step(upload, "actions/upload-artifact", &["if", "uses", "with"])?;
    required_scalar(upload, "if", "always()")?;
    let with = child_map(upload, "with")?;
    exact_keys(
        with,
        &["name", "path", "if-no-files-found", "retention-days"],
        &[],
    )?;
    required_scalar(with, "name", PROFILE.evidence_names.native_result.as_str())?;
    required_scalar(with, "if-no-files-found", "error")?;
    required_scalar(with, "retention-days", "7")?;
    lines(
        with,
        "path",
        &[
            "target/release-native-gates.json",
            "target/workspace-package-coverage.json",
            "target/governance-integrity-report.json",
        ],
    )?;
    let diagnostics = diagnostics.map()?;
    action_step(
        diagnostics,
        "actions/upload-artifact",
        &["if", "uses", "with"],
    )?;
    required_scalar(
        diagnostics,
        "if",
        "always() && hashFiles('target/repository-gate-diagnostics/*.log', 'target/repository-gate-captures/**', 'target/local-gates/runs/**/executor-logs/*.stderr') != ''",
    )?;
    let with = child_map(diagnostics, "with")?;
    exact_keys(
        with,
        &["name", "path", "if-no-files-found", "retention-days"],
        &[],
    )?;
    required_scalar(
        with,
        "name",
        PROFILE.evidence_names.native_diagnostics.as_str(),
    )?;
    required_scalar(with, "if-no-files-found", "error")?;
    required_scalar(with, "retention-days", "7")?;
    lines(
        with,
        "path",
        &[
            "target/repository-gate-diagnostics/*.log",
            "target/repository-gate-captures/**",
            "target/local-gates/runs/**/executor-logs/*.stderr",
        ],
    )?;

    let preflight = child(child_map(jobs, "release_preflight")?, "steps")?.seq()?;
    let (plan_index, _) = unique_step(preflight, "release route plan", |s| {
        Ok(scalar(s, "run")?
            == Some("target/release/ai-cockpit __release-source-quality-preflight plan-route"))
    })?;
    let (upload_index, receipt) =
        artifact_step(preflight, PROFILE.evidence_names.native_preflight.as_str())?;
    action_step(receipt, "actions/upload-artifact", &["if", "uses", "with"])?;
    required_scalar(receipt, "if", NATIVE_JOB_IF)?;
    let with = child_map(receipt, "with")?;
    exact_keys(
        with,
        &["name", "path", "if-no-files-found", "retention-days"],
        &[],
    )?;
    required_scalar(with, "if-no-files-found", "error")?;
    required_scalar(with, "retention-days", "7")?;
    lines(
        with,
        "path",
        &[
            "target/release-input-preflight.json",
            "target/release-quality-route.json",
            "target/rust-contract-quality-gate.json",
        ],
    )?;
    let (contract_index, contract) = unique_step(preflight, "native release Contract", |s| {
        Ok(scalar(s, "run")?
            == Some("target/release/ai-cockpit __release-source-quality-preflight contract-gate"))
    })?;
    exact_keys(contract, &["env", "run"], &["name"])?;
    exact_pairs(
        child_map(contract, "env")?,
        &[(
            "EXPECTED_RELEASE_SOURCE",
            "${{ steps.bind_source_identity.outputs.source_revision }}",
        )],
    )?;
    if !(plan_index < contract_index && contract_index < upload_index) {
        return Err("independent Release plan must be produced before upload".into());
    }

    let source = child_map(jobs, "source_quality")?;
    source_condition(source)?;
    let mut needs = child(source, "needs")?
        .seq()?
        .iter()
        .map(Node::scalar)
        .collect::<Result<Vec<_>, _>>()?;
    needs.sort_unstable();
    if needs != SOURCE_NEEDS {
        return Err("independent Release source_quality dependencies differ".into());
    }
    absent(source, "continue-on-error")?;
    let steps = child(source, "steps")?.seq()?;
    for step in steps {
        let fields = step.map()?;
        if scalar(fields, "run")?
            .is_some_and(|run| run.contains("dispatch-quality") || run.contains("dispatch-current"))
        {
            return Err("retired release dispatcher must not be present".into());
        }
    }
    let (join_index, join) = unique_step(steps, "five-host native Release join", |s| {
        Ok(scalar(s, "id")? == Some("native_release_join"))
    })?;
    exact_keys(join, &["id", "env", "run"], &["name"])?;
    required_scalar(join, "run", JOIN_COMMAND)?;
    exact_pairs(
        child_map(join, "env")?,
        &[
            ("AI_COCKPIT_GOVERNANCE_RELEASE_PLAN_DIGEST", PLAN_ENV),
            (
                "AI_COCKPIT_RELEASE_SOURCE_TREE",
                "${{ needs.release_preflight.outputs.source_tree }}",
            ),
            (
                "AI_COCKPIT_RELEASE_NATIVE_TARGET",
                "x86_64-unknown-linux-gnu",
            ),
        ],
    )?;
    for platform in PROFILE.ordered() {
        let target = &platform.target;
        let artifact = PROFILE
            .evidence_names
            .native_result
            .replace("${{ matrix.target }}", target);
        let (index, download) = artifact_step(steps, &artifact)?;
        action_step(download, "actions/download-artifact", &["uses", "with"])?;
        let destination = format!("release-source/target/release-native-evidence/{target}");
        exact_inputs(download, &[("name", &artifact), ("path", &destination)])?;
        if index >= join_index {
            return Err("independent Release downloads must precede join".into());
        }
    }
    let (receipt_index, receipt) = artifact_step(steps, "source-gate-receipts")?;
    let report_path = "release-source/target/release-native-join.json";
    if receipt_index <= join_index
        || scalar(child_map(receipt, "with")?, "path")?
            .is_none_or(|p| p.lines().filter(|line| line.trim() == report_path).count() != 1)
    {
        return Err("independent Release join receipt must be preserved after join".into());
    }
    Ok(join_index)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow_structure::{
        parse,
        test_fixtures::{for_each_line_ending, replace, replace_between},
    };
    const RELEASE: &str = include_str!("../../../../.github/workflows/release.yml");

    fn check(source: &str) -> Result<usize, String> {
        let parsed = parse(source)?;
        validate(parsed.map()?)
    }

    #[test]
    fn current_release_binds_five_exact_hosts_and_same_attempt_join() {
        for_each_line_ending(RELEASE, |source| {
            assert!(check(source).is_ok(), "{:?}", check(source))
        });
    }

    #[test]
    fn independent_release_rejects_host_preflight_selector_and_join_mutations() {
        let intel_runner = format!(
            "os: {}",
            PROFILE.platform("x86_64-apple-darwin").runner_image
        );
        for_each_line_ending(RELEASE, |source| {
            let native_mutate = |from: &str, to: &str| {
                replace_between(
                    source,
                    "  native_release_quality:\n",
                    "  source_quality:\n",
                    from,
                    to,
                )
            };
            let source_mutate = |from: &str, to: &str| {
                replace_between(source, "  source_quality:\n", "  aggregate:\n", from, to)
            };
            for changed in [
                native_mutate(&intel_runner, "os: macos-15"),
                native_mutate(
                    "target: aarch64-unknown-linux-gnu",
                    "target: x86_64-unknown-linux-gnu",
                ),
                native_mutate(
                    "          - os: windows-2025\n            target: x86_64-pc-windows-msvc\n",
                    "",
                ),
                native_mutate(
                    "needs: [release_input_preflight, release_preflight]",
                    "needs: [release_preflight]",
                ),
                native_mutate(
                    &format!("    timeout-minutes: {}", NATIVE_JOB_TIMEOUT.as_str()),
                    &format!(
                        "    continue-on-error: true\n    timeout-minutes: {}",
                        NATIVE_JOB_TIMEOUT.as_str()
                    ),
                ),
                native_mutate(
                    "        id: independent_native_gates",
                    "        id: independent_native_gates\n        if: false",
                ),
                native_mutate(
                    "__repository-gate-execute --release-session --repo .",
                    "__repository-gate-execute --release-session --repo target",
                ),
                native_mutate(
                    "AI_COCKPIT_RELEASE_NATIVE_TARGET: ${{ matrix.target }}",
                    "AI_COCKPIT_RELEASE_NATIVE_TARGET: x86_64-unknown-linux-gnu",
                ),
                native_mutate(
                    "name: release-native-preflight-${{ github.run_attempt }}",
                    "name: release-native-preflight-1",
                ),
                native_mutate(
                    "name: release-native-${{ github.run_attempt }}-${{ matrix.target }}",
                    "name: release-native-1-${{ matrix.target }}",
                ),
                native_mutate(
                    "target/workspace-package-coverage.json",
                    "target/fake-coverage.json",
                ),
                source_mutate(
                    "needs.release_preflight.result == 'success'",
                    "needs.release_preflight.result == 'skipped'",
                ),
                source_mutate(
                    "needs.native_release_quality.result == 'success'",
                    "needs.native_release_quality.result == 'skipped'",
                ),
                native_mutate(
                    NATIVE_JOB_IF,
                    "github.event.inputs.source_only_release_branch == 'true'",
                ),
                source_mutate(
                    "path: release-source/target/release-native-evidence/x86_64-pc-windows-msvc",
                    "path: release-source/target/release-native-evidence/x86_64-apple-darwin",
                ),
                source_mutate(
                    "name: release-native-${{ github.run_attempt }}-x86_64-pc-windows-msvc",
                    "name: release-native-1-x86_64-pc-windows-msvc",
                ),
                source_mutate(
                    "        id: native_release_join",
                    "        id: native_release_join\n        continue-on-error: true",
                ),
                source_mutate("        id: native_release_join", "        id: wrong_join"),
                source_mutate(
                    "target/release/ai-cockpit __repository-gate-execute --release-join --repo release-source",
                    "target/release/ai-cockpit __repository-gate-execute --release-join --repo .",
                ),
                source_mutate(
                    "            release-source/target/release-native-join.json\n",
                    "",
                ),
                replace(
                    source,
                    "name: release-native-preflight-${{ github.run_attempt }}",
                    "name: release-native-preflight-1",
                ),
            ] {
                assert!(check(&changed).is_err(), "mutation admitted");
            }
        });
    }
}
