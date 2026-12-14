use super::*;

const AUTH: &str = "macos-workspace-authority";
const WORKERS: &str = "macos-workspace-shards";
const CLEANUP: &str = "macos-workspace-cleanup";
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
    for (name, needs, gated) in [
        (
            MAC,
            &["route", "platform-impact", AUTH, WORKERS, CLEANUP][..],
            true,
        ),
        (AUTH, &CONTROLS[..], true),
        (WORKERS, &[AUTH][..], false),
        (CLEANUP, &[AUTH, WORKERS][..], false),
    ] {
        let job = all
            .get(name)
            .ok_or_else(|| format!("workflow job is missing: {name}"))?
            .map()?;
        if !sequence(
            job.get("needs").ok_or("Mac role has no dependency gate")?,
            needs,
        )? || scalar(job, "if")? != gated.then_some(PATH_GATE)
        {
            return Err(format!(
                "Mac role dependency/path-impact gate differs: {name}"
            ));
        }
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
    for name in [MAC, AUTH, WORKERS, CLEANUP] {
        let job = all
            .get(name)
            .ok_or_else(|| format!("workflow job is missing: {name}"))?
            .map()?;
        if timeout(job) != Some(75) || job.contains_key("continue-on-error") {
            return Err("Mac job timeout must be 75 minutes without soft failure".into());
        }
        if scalar(job, "runs-on")? != Some("macos-15") || override_at(job)? {
            return Err("Mac workspace test Git configuration isolation must not reach checkout, and runner must be GitHub-hosted macos-15".into());
        }
        let permissions = job
            .get("permissions")
            .ok_or("Mac role permissions missing")?
            .map()?;
        if permissions.len() != 1 || scalar(permissions, "contents")? != Some("read") {
            return Err("Mac role must use read-only permissions".into());
        }
        if name == WORKERS {
            let strategy = job
                .get("strategy")
                .ok_or("Mac worker matrix missing")?
                .map()?;
            let matrix = strategy
                .get("matrix")
                .ok_or("Mac worker matrix missing")?
                .map()?;
            if strategy.len() != 2
                || matrix.len() != 1
                || scalar(strategy, "fail-fast")? != Some("false")
                || !sequence(
                    matrix.get("role").ok_or("Mac worker roles missing")?,
                    &["libraries-docs", "harness-a", "harness-b"],
                )?
            {
                return Err("Mac role matrix does not cover the exact three roles".into());
            }
        } else if job.contains_key("strategy") {
            return Err("only Mac test workers may use a matrix".into());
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
                    let comparison_only = name == WORKERS
                        && uses.starts_with("actions/upload-artifact@")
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
                != Some("actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1")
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
            != Some("dtolnay/rust-toolchain@6c977a6ca4077a0ceb28ffbe03f59d46e9ac8772")
            || scalar(toolchain_inputs, "toolchain")? != Some("1.100.1")
        {
            return Err("Mac Cargo toolchain must remain pinned".into());
        }
        let components = scalar(toolchain_inputs, "components")?
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .collect::<Vec<_>>();
        let required: &[&str] = if name == WORKERS {
            &["rustfmt", "clippy", "llvm-tools-preview"]
        } else {
            &["llvm-tools-preview"]
        };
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
        if scalar(build_step, "working-directory")? != Some("${{ runner.temp }}")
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
        let authority = "mac-observation-authority-${{ github.run_attempt }}";
        let authority_path = "${{ runner.temp }}/mac-authority";
        let download = MAC_DOWNLOAD;
        let upload = MAC_UPLOAD;
        let temp = required(
            MAC_TEMP,
            "Mac canonical temporary directory",
            None,
            false,
            &[],
        )?;
        let mut isolated = Vec::new();
        if temp <= binding {
            return Err("Mac preparation order differs".into());
        }
        match name {
            MAC => {
                let aggregate = required(
                    MAC_AGGREGATE,
                    "Mac exact workspace aggregation",
                    Some(5),
                    false,
                    &[
                        (
                            "MAC_MATRIX_RESULT",
                            "${{ needs.macos-workspace-shards.result }}",
                        ),
                        (
                            "MAC_CLEANUP_STEP_OUTCOME",
                            "${{ needs.macos-workspace-cleanup.result }}",
                        ),
                    ],
                )?;
                let download_auth = transport(download, authority, authority_path, None)?;
                if !(temp < download_auth && download_auth < aggregate) {
                    return Err("Mac authoritative inventory arrival order differs".into());
                }
                for role in ["libraries-docs", "harness-a", "harness-b"] {
                    let index = transport(
                        download,
                        &format!("mac-observation-role-{role}-${{{{ github.run_attempt }}}}"),
                        &format!("${{{{ runner.temp }}}}/mac-role-{role}"),
                        None,
                    )?;
                    if !(temp < index && index < aggregate) {
                        return Err("Mac role receipt arrival order differs".into());
                    }
                }
                let legacy = transport(
                    upload,
                    "ci-revision-binding-macos-workspace",
                    "ci-revision-binding-macos.json",
                    Some("always() && steps.mac_revision_binding.outcome == 'success'"),
                )?;
                if legacy <= aggregate {
                    return Err("Mac revision binding publication order differs".into());
                }
            }
            "macos-workspace-authority" => {
                let pre = required(
                    MAC_PRECOMPILE,
                    "Mac workspace precompile",
                    Some(15),
                    true,
                    &[],
                )?;
                let plan = required(
                    MAC_AUTHORITY,
                    "Mac independent sealed authority",
                    Some(5),
                    true,
                    &[],
                )?;
                let scanner =
                    required(MAC_SCANNER, "Mac Unix socket scanner", Some(5), false, &[])?;
                let artifact = transport(upload, authority, authority_path, None)?;
                isolated.extend([pre, plan]);
                if !(temp < pre && pre < plan && plan < scanner && scanner < artifact) {
                    return Err("Mac authority preparation order differs".into());
                }
            }
            "macos-workspace-shards" => {
                let baseline = transport(download, authority, authority_path, None)?;
                for stage in stages {
                    if scalar(stage.map()?, "run")? == Some(MAC_PRECOMPILE) {
                        return Err(
                            "Mac worker must not independently precompile the full workspace"
                                .into(),
                        );
                    }
                }
                let fetch = required(
                    r#""$RUNNER_TEMP/ci-workflow-tools" mac-worker-fetch"#,
                    "Mac worker workspace dependency fetch",
                    Some(8),
                    false,
                    &[],
                )?;
                let plan = required(
                    MAC_WORKER_PLAN,
                    "Mac worker scoped build and local plan",
                    Some(15),
                    true,
                    &[("MAC_ROLE", "${{ matrix.role }}")],
                )?;
                let suite = required(
                    MAC_SUITE,
                    "Mac workspace suite",
                    Some(MAC_SUITE_MINUTES),
                    true,
                    &[("MAC_ROLE", "${{ matrix.role }}")],
                )?;
                let artifact = transport(
                    upload,
                    "mac-observation-role-${{ matrix.role }}-${{ github.run_attempt }}",
                    "${{ runner.temp }}/mac-role-result",
                    None,
                )?;
                isolated.extend([plan, suite]);
                if !(temp < baseline
                    && baseline < fetch
                    && fetch < plan
                    && plan < suite
                    && suite < artifact)
                {
                    return Err("Mac worker preparation order differs".into());
                }
            }
            _ => {
                let prepare = required(
                    r#""$RUNNER_TEMP/ci-workflow-tools" mac-cleanup-prepare"#,
                    "Mac cleanup precompile",
                    Some(15),
                    true,
                    &[],
                )?;
                let cleanup = required(
                    MAC_CLEANUP,
                    "Mac owner cleanup executable binding",
                    Some(5),
                    true,
                    &[],
                )?;
                isolated.extend([prepare, cleanup]);
                if !(temp < prepare && prepare < cleanup) {
                    return Err("Mac cleanup preparation order differs".into());
                }
            }
        }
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
