use super::*;

const CONTROLS: [&str; 2] = ["route", "platform-impact"];
const PATH_GATE: &str = "!cancelled() && github.event_name == 'pull_request' && needs.route.result == 'success' && (needs.platform-impact.result != 'success' || needs.platform-impact.outputs.mac_workspace != 'false')";

pub fn check_mac_validation_dependencies(workflow: &str) -> Result<(), String> {
    let root = parse(workflow)?;
    check_dependencies(jobs(&root)?)
}

fn sequence(node: &Node<'_>, values: &[&str]) -> Result<bool, String> {
    let Ok(actual) = node.seq() else {
        return Ok(false);
    };
    Ok(actual.len() == values.len()
        && actual
            .iter()
            .zip(values)
            .all(|(entry, value)| entry.scalar().ok() == Some(*value)))
}

fn check_dependencies(all: &Fields<'_>) -> Result<(), String> {
    let job = all.get(MAC).ok_or("Mac workspace job missing")?.map()?;
    if !sequence(
        job.get("needs").ok_or("Mac role has no dependency gate")?,
        &CONTROLS,
    )? || scalar(job, "if")? != Some(PATH_GATE)
        || job.contains_key("strategy")
        || all.keys().any(|name| name.starts_with("macos-workspace-"))
    {
        return Err(
            "Mac role dependency/path-impact gate differs or requires multiple runners".into(),
        );
    }
    Ok(())
}

pub fn check_mac_suite_configuration(workflow: &str) -> Result<(), String> {
    let root = parse(workflow)?;
    let all = jobs(&root)?;
    check_dependencies(all)?;
    let config = [
        ("GIT_CONFIG_NOSYSTEM", "1"),
        ("GIT_CONFIG_GLOBAL", "/dev/null"),
    ];
    let override_at = |fields: &Fields<'_>| -> Result<bool, String> {
        Ok(fields
            .get("env")
            .map(Node::map)
            .transpose()?
            .is_some_and(|env| config.iter().any(|(key, _)| env.contains_key(*key))))
    };
    if override_at(root.map()?)? {
        return Err(
            "Mac workspace test Git configuration isolation must not reach checkout".into(),
        );
    }
    {
        let name = MAC;
        let job = all
            .get(name)
            .ok_or_else(|| format!("workflow job is missing: {name}"))?
            .map()?;
        if timeout(job) != Some(MAC_JOB_MINUTES) || job.contains_key("continue-on-error") {
            return Err(format!(
                "Mac job timeout must be {MAC_JOB_MINUTES} minutes without soft failure"
            ));
        }
        if scalar(job, "runs-on")?
            != Some(
                crate::workflow_structure::workflow_profile::PROFILE
                    .platform("aarch64-apple-darwin")
                    .runner_image
                    .as_str(),
            )
            || override_at(job)?
        {
            return Err("Mac workspace test Git configuration isolation must not reach checkout, and runner must use the registered GitHub-hosted macOS ARM64 image".into());
        }
        let permissions = job
            .get("permissions")
            .ok_or("Mac role permissions missing")?
            .map()?;
        if permissions.len() != 1 || scalar(permissions, "contents")? != Some("read") {
            return Err("Mac role must use read-only permissions".into());
        }
        let stages = steps(job)?;
        let mut checkouts = Vec::new();
        let mut toolchains = Vec::new();
        for (index, item) in stages.iter().enumerate() {
            let fields = item.map()?;
            let uses = scalar(fields, "uses")?;
            if let Some(uses) = uses {
                if uses.starts_with("actions/checkout@") {
                    checkouts.push((index, fields));
                }
                if uses.starts_with("dtolnay/rust-toolchain@") {
                    toolchains.push((index, fields));
                }
                if fields.contains_key("continue-on-error") {
                    let env = job.get("env").map(Node::map).transpose()?;
                    let report_directory = env
                        .map(|env| scalar(env, "CI_COMPARISON_DIAGNOSTIC_DIR"))
                        .transpose()?
                        .flatten();
                    let with = fields.get("with").map(Node::map).transpose()?;
                    let path = with.map(|with| scalar(with, "path")).transpose()?.flatten();
                    let comparison_only = uses.starts_with("actions/upload-artifact@")
                        && scalar(fields, "continue-on-error")? == Some("true")
                        && report_directory.is_some_and(|directory| {
                            path == Some(format!("{directory}/*.json").as_str())
                        })
                        && path.is_some_and(|glob| {
                            scalar(fields, "if").ok().flatten()
                                == Some(format!("success() && hashFiles('{glob}') != ''").as_str())
                        });
                    if comparison_only {
                        continue;
                    }
                    return Err("Mac workflow action cannot fail open".into());
                }
            }
        }
        if checkouts.len() != 2 || toolchains.len() != 1 {
            return Err("Mac role must checkout sealed source and immutable tools".into());
        }
        let checkout = |entry: &Fields<'_>, tools: bool| -> Result<(), String> {
            let data = entry
                .get("with")
                .ok_or("Mac checkout configuration missing")?
                .map()?;
            if scalar(entry, "uses")?
                != crate::action_runtime_policy::approved_action_reference("actions/checkout")
                    .as_deref()
                || scalar(data, "persist-credentials")? != Some("false")
                || scalar(data, "ref")? != tools.then_some("${{ github.workflow_sha }}")
                || scalar(data, "path")? != tools.then_some("target/mac-workflow-source")
                || (!tools && scalar(data, "fetch-depth")? != Some("0"))
                || (tools && scalar(entry, "id")? != Some("mac_workflow_source"))
            {
                return Err("Mac source or immutable tool checkout is not pinned".into());
            }
            Ok(())
        };
        checkout(checkouts[0].1, false)?;
        checkout(checkouts[1].1, true)?;
        let toolchain = toolchains[0].1;
        let toolchain_inputs = toolchain
            .get("with")
            .ok_or("missing Mac Cargo toolchain")?
            .map()?;
        if scalar(toolchain, "uses")?
            != crate::action_runtime_policy::approved_action_reference("dtolnay/rust-toolchain")
                .as_deref()
            || scalar(toolchain_inputs, "toolchain")?
                != Some(crate::workflow_structure::workflow_profile::rust_channel())
        {
            return Err("Mac Cargo toolchain must remain pinned".into());
        }
        let components = scalar(toolchain_inputs, "components")?
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .collect::<Vec<_>>();
        let required = ["rustfmt", "clippy", "llvm-tools-preview"];
        if components.len() != required.len()
            || required
                .iter()
                .any(|component| !components.contains(component))
            || toolchain.contains_key("if")
        {
            return Err(format!(
                "Mac job must install its exact pinned Rust components before building: {name}"
            ));
        }
        let (compile_tool, native_tool) = exact_step(
            stages,
            r#"rustc --edition=2024 -D warnings "$GITHUB_WORKSPACE/target/mac-workflow-source/tests/ci/workflow-tools.rs" -o "$RUNNER_TEMP/ci-workflow-tools""#,
        )?;
        if scalar(native_tool, "if")?
            != Some("steps.mac_workflow_source.outputs.commit == github.workflow_sha")
            || scalar(native_tool, "working-directory")? != Some("${{ runner.temp }}")
        {
            return Err("Mac native tools source is not verified".into());
        }
        let (build_tool, build_step) =
            exact_step(stages, r#""$RUNNER_TEMP/ci-workflow-tools" mac-tools"#)?;
        let (binding, binding_step) =
            exact_step(stages, r#""$CI_MAC_REVISION_BINDER" --mac-workspace"#)?;
        let binding_env = binding_step
            .get("env")
            .ok_or("Mac revision binding environment missing")?
            .map()?;
        if timeout(build_step) != Some(5)
            || scalar(build_step, "working-directory")? != Some("${{ runner.temp }}")
            || scalar(binding_step, "working-directory")? != Some("${{ runner.temp }}")
            || scalar(binding_step, "id")? != Some("mac_revision_binding")
            || scalar(binding_env, "EVENT_NAME")? != Some("${{ github.event_name }}")
            || scalar(binding_env, "PR_HEAD_SHA")?
                != Some("${{ github.event.pull_request.head.sha }}")
            || scalar(binding_env, "PR_BASE_SHA")?
                != Some("${{ github.event.pull_request.base.sha }}")
            || [native_tool, build_step, binding_step]
                .iter()
                .any(|step| step.contains_key("continue-on-error"))
            || [build_step, binding_step]
                .iter()
                .any(|step| step.contains_key("if"))
        {
            return Err("Mac native tools or revision binding route differs".into());
        }
        if !(checkouts[0].0 < toolchains[0].0
            && toolchains[0].0 < checkouts[1].0
            && checkouts[1].0 < compile_tool
            && compile_tool < build_tool
            && build_tool < binding)
        {
            return Err("Mac native setup and revision binding order differs".into());
        }
        let required = |command,
                        label: &str,
                        minutes: Option<u16>,
                        isolated: bool,
                        extra: &[(&str, &str)]|
         -> Result<usize, String> {
            let (position, step) =
                exact_step(stages, command).map_err(|error| format!("{label}: {error}"))?;
            if ["if", "continue-on-error", "shell", "working-directory"]
                .iter()
                .any(|key| step.contains_key(*key))
            {
                return Err(format!(
                    "{label} must use the declared Mac job execution context"
                ));
            }
            if timeout(step) != minutes {
                return Err(format!("{label} timeout differs"));
            }
            let mut expected = extra.to_vec();
            if isolated {
                expected.extend(config);
            }
            let env = step.get("env").map(Node::map).transpose()?;
            if expected.is_empty() && env.is_some()
                || !expected.is_empty()
                    && !env.is_some_and(|env| {
                        env.len() == expected.len()
                            && expected
                                .iter()
                                .all(|(key, value)| scalar(env, key).ok().flatten() == Some(*value))
                    })
            {
                return Err(format!(
                    "{label}: Mac workspace test Git configuration isolation and role bindings must stay step-local"
                ));
            }
            Ok(position)
        };
        let transport = |uses: &str,
                         artifact: &str,
                         path: &str,
                         guard: Option<&str>|
         -> Result<usize, String> {
            let mut hit = None;
            for (index, item) in stages.iter().enumerate() {
                let fields = item.map()?;
                if scalar(fields, "uses")? != Some(uses) {
                    continue;
                }
                let inputs = fields
                    .get("with")
                    .ok_or("Mac artifact inputs missing")?
                    .map()?;
                if scalar(inputs, "name")? != Some(artifact) {
                    continue;
                }
                if scalar(inputs, "path")? != Some(path)
                    || scalar(fields, "if")? != guard
                    || inputs.contains_key("pattern")
                    || inputs.contains_key("merge-multiple")
                    || inputs.contains_key("run-id")
                    || (uses.starts_with("actions/upload-artifact")
                        && scalar(inputs, "if-no-files-found")?
                            != Some(if guard.is_some() { "warn" } else { "error" }))
                    || hit.replace(index).is_some()
                {
                    return Err(format!("Mac artifact route differs: {artifact}"));
                }
            }
            hit.ok_or_else(|| format!("Mac artifact missing: {artifact}"))
        };
        let temp = required(
            MAC_TEMP,
            "Mac canonical temporary directory",
            None,
            false,
            &[],
        )?;
        let fetch = required(
            r#""$RUNNER_TEMP/ci-workflow-tools" mac-worker-fetch"#,
            "Mac workspace dependency fetch",
            Some(5),
            false,
            &[],
        )?;
        let pre = required(
            MAC_PRECOMPILE,
            "Mac workspace precompile",
            Some(15),
            true,
            &[],
        )?;
        let plan = required(MAC_AUTHORITY, "Mac sealed authority", Some(5), true, &[])?;
        let scanner = required(MAC_SCANNER, "Mac Unix socket scanner", Some(3), false, &[])?;
        let suite = required(
            MAC_SUITE,
            "Mac workspace suite",
            Some(MAC_SUITE_MINUTES),
            true,
            &[],
        )?;
        let cleanup = required(
            MAC_CLEANUP,
            "Mac owner cleanup executable binding",
            Some(4),
            true,
            &[],
        )?;
        let aggregate = required(
            MAC_AGGREGATE,
            "Mac exact workspace aggregation",
            Some(2),
            false,
            &[
                ("MAC_MATRIX_RESULT", "${{ steps.mac_summary_run.outcome }}"),
                (
                    "MAC_CLEANUP_STEP_OUTCOME",
                    "${{ steps.mac_cleanup.outcome }}",
                ),
            ],
        )?;
        let named_budget: u16 = [
            build_tool, fetch, pre, plan, scanner, suite, cleanup, aggregate,
        ]
        .into_iter()
        .map(|index| {
            stages[index]
                .map()
                .ok()
                .and_then(timeout)
                .ok_or("missing Mac phase budget")
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .sum();
        if timeout(job).is_none_or(|job_budget| named_budget + 6 > job_budget) {
            return Err("Mac phases must reserve time for setup and evidence upload".into());
        }
        let legacy = transport(
            &crate::action_runtime_policy::approved_action_reference("actions/upload-artifact")
                .expect("registered upload action"),
            "ci-revision-binding-macos-workspace",
            "ci-revision-binding-macos.json",
            Some("always() && steps.mac_revision_binding.outcome == 'success'"),
        )?;
        if scalar(stages[suite].map()?, "id")? != Some("mac_summary_run")
            || scalar(stages[cleanup].map()?, "id")? != Some("mac_cleanup")
            || ![
                binding, temp, fetch, pre, plan, scanner, suite, cleanup, aggregate, legacy,
            ]
            .windows(2)
            .all(|pair| pair[0] < pair[1])
            || stages.iter().any(|step| {
                step.map().ok().is_some_and(|step| {
                    scalar(step, "uses")
                        .ok()
                        .flatten()
                        .is_some_and(|uses| uses.starts_with("actions/download-artifact@"))
                })
            })
        {
            return Err("Mac single runner preparation, receipt or cleanup order differs".into());
        }
        let isolated = [pre, plan, suite, cleanup];
        for (position, step) in stages.iter().enumerate() {
            if !isolated.contains(&position) && override_at(step.map()?)? {
                return Err("Mac workspace test Git configuration isolation must not reach checkout or unrelated steps".into());
            }
        }
    }
    let mut scanner = 0;
    let mut cleanup = 0;
    for job in all.values() {
        if let Some(items) = job.map()?.get("steps") {
            for step in items.seq()? {
                match scalar(step.map()?, "run")? {
                    Some(MAC_SCANNER) => scanner += 1,
                    Some(MAC_CLEANUP) => cleanup += 1,
                    _ => {}
                }
            }
        }
    }
    if scanner != 1 || cleanup != 1 {
        return Err("Mac scanner and live-owner cleanup must each execute once".into());
    }
    Ok(())
}
