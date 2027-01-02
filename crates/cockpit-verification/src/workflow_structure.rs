use saphyr_parser::{Event, Parser, ScalarStyle};
use std::{borrow::Cow, collections::BTreeMap};

#[path = "workflow_structure/step_selection.rs"]
mod step_selection;

#[path = "workflow_structure/rustup_selector_rule.rs"]
mod rustup_selector_rule;
use rustup_selector_rule::{
    workflow_exact_rustup_selector_allowed, workflow_rustup_selector_allowed,
};

#[path = "workflow_structure/execution_inventory.rs"]
mod execution_inventory;
pub use execution_inventory::{
    EXECUTION_INVENTORY_PATH, validate_workflow_execution_inventory, workflow_execution_digests,
};

#[path = "workflow_structure/hci_formal_wiring.rs"]
mod hci_formal_wiring;
pub use hci_formal_wiring::validate_required_hci_formal_wiring;

#[path = "workflow_structure/archived_release_binding.rs"]
mod archived_release_binding;
pub use archived_release_binding::validate_archived_release_binding;

#[path = "workflow_structure/release_close_writer.rs"]
mod release_close_writer;
pub use release_close_writer::validate_release_close_writer;

#[path = "workflow_structure/release_manifest_wire.rs"]
mod release_manifest_wire;
pub use release_manifest_wire::validate_release_manifest_wiring;

#[path = "workflow_structure/release_dispatch_routing.rs"]
mod release_dispatch_routing;
pub use release_dispatch_routing::validate_release_dispatch_routing;

#[path = "workflow_structure/linux_quality_fanout.rs"]
mod linux_quality_fanout;
pub use linux_quality_fanout::validate_linux_quality_fanout;

#[path = "workflow_structure/deadlines.rs"]
mod deadlines;
pub use deadlines::{
    ORDINARY_LINUX_GATE_STEP_MILLIS, ORDINARY_LINUX_GATE_STEP_SECONDS,
    RELEASE_SOURCE_QUALITY_DISPATCH_ID, RepositoryGateDispatch, WINDOWS_REPOSITORY_LIBRARY_SHARDS,
    check_ci_timeouts, check_hosted_dispatch_environment, check_hosted_dispatch_order,
    check_mac_suite_configuration, check_mac_validation_dependencies,
    check_release_dispatch_budget_and_failure_order, check_release_dispatch_order,
    check_release_timeouts, check_route_event_snapshot, linux_diagnostic_timeouts,
};

#[path = "workflow_structure/acceptance_job_wiring.rs"]
mod acceptance_job_wiring;
pub use acceptance_job_wiring::validate_acceptance_job_wiring;

#[path = "workflow_structure/action_references.rs"]
mod action_references;
pub use action_references::validate_release_action_references;

#[path = "workflow_structure/mac_release_strip.rs"]
mod mac_release_strip;
pub use mac_release_strip::validate_macos_release_strip_tooling;

#[path = "workflow_structure/workflow_observer.rs"]
mod workflow_observer;
pub use workflow_observer::validate_workflow_observer;

#[path = "workflow_structure/test_git_environment.rs"]
mod test_git_environment;
#[path = "workflow_structure/workflow_profile.rs"]
pub mod workflow_profile;
pub use test_git_environment::isolated_git_config;

pub const BYTE_LIMIT: usize = 1024 * 1024;
const EVENT_LIMIT: usize = 100_000;
const MAX_DEPTH: usize = 64;

#[derive(Debug)]
enum Node<'a> {
    Map(BTreeMap<Cow<'a, str>, Node<'a>>),
    Sequence(Vec<Node<'a>>),
    Scalar(Cow<'a, str>, ScalarStyle),
}

impl<'a> Node<'a> {
    fn map(&self) -> Result<&BTreeMap<Cow<'a, str>, Node<'a>>, String> {
        match self {
            Self::Map(map) => Ok(map),
            _ => Err("required workflow mapping has the wrong type".into()),
        }
    }
    fn seq(&self) -> Result<&[Node<'a>], String> {
        match self {
            Self::Sequence(items) => Ok(items),
            _ => Err("workflow steps must be a sequence".into()),
        }
    }
    fn scalar(&self) -> Result<&str, String> {
        match self {
            Self::Scalar(value, _) => Ok(value),
            _ => Err("workflow command must be a scalar".into()),
        }
    }
}

fn parse<'a>(source: &'a str) -> Result<Node<'a>, String> {
    if source.len() > BYTE_LIMIT {
        return Err("workflow byte budget exceeded".into());
    }
    let mut stream = Parser::new_from_str(source).take(EVENT_LIMIT).map(|event| {
        event
            .map(|(event, _)| event)
            .map_err(|error| error.to_string())
    });

    fn next<'a>(
        stream: &mut impl Iterator<Item = Result<Event<'a>, String>>,
    ) -> Result<Event<'a>, String> {
        stream
            .next()
            .ok_or_else(|| "incomplete or oversized workflow".to_owned())?
    }

    fn node<'a>(
        event: Event<'a>,
        stream: &mut impl Iterator<Item = Result<Event<'a>, String>>,
        depth: usize,
    ) -> Result<Node<'a>, String> {
        if depth > MAX_DEPTH {
            return Err("workflow nesting budget exceeded".into());
        }
        match event {
            Event::Scalar(value, style, 0, None) => Ok(Node::Scalar(value, style)),
            Event::SequenceStart(0, None) => {
                let mut items = Vec::new();
                loop {
                    let event = next(stream)?;
                    if matches!(event, Event::SequenceEnd) {
                        return Ok(Node::Sequence(items));
                    }
                    items.push(node(event, stream, depth + 1)?);
                }
            }
            Event::MappingStart(0, None) => {
                let mut map = BTreeMap::new();
                loop {
                    let key =
                        match next(stream)? {
                            Event::MappingEnd => return Ok(Node::Map(map)),
                            Event::Scalar(key, _, 0, None) if key != "<<" => key,
                            _ => return Err(
                                "workflow mapping requires a scalar key without merges or aliases"
                                    .into(),
                            ),
                        };
                    if map.contains_key(key.as_ref()) {
                        return Err(format!("duplicate workflow key: {key}"));
                    }
                    let value = node(next(stream)?, stream, depth + 1)?;
                    map.insert(key, value);
                }
            }
            _ => Err("workflow YAML tags, anchors, and aliases are not supported".into()),
        }
    }

    if !matches!(next(&mut stream)?, Event::StreamStart)
        || !matches!(next(&mut stream)?, Event::DocumentStart(_))
    {
        return Err("workflow needs one YAML document".into());
    }
    let root = node(next(&mut stream)?, &mut stream, 0)?;
    if !matches!(next(&mut stream)?, Event::DocumentEnd)
        || !matches!(next(&mut stream)?, Event::StreamEnd)
    {
        return Err("workflow needs exactly one YAML document".into());
    }
    Ok(root)
}

fn collect<'a>(root: &'a Node<'a>) -> Result<Vec<(&'a str, &'a str)>, String> {
    fn visit<'a>(steps: &'a Node<'a>, found: &mut Vec<(&'a str, &'a str)>) -> Result<(), String> {
        for step in steps.seq()? {
            let step = step.map()?;
            if let Some(run) = step.get("run") {
                if step.contains_key("uses") {
                    return Err("a workflow step cannot specify both run and uses".into());
                }
                let name = step
                    .get("name")
                    .map(Node::scalar)
                    .transpose()?
                    .unwrap_or("");
                found.push((name, run.scalar()?));
            } else if let Some(action) = step.get("uses") {
                action.scalar()?;
            } else {
                return Err("a workflow step must declare run or uses".into());
            }
        }
        Ok(())
    }

    let mut found = Vec::new();
    let root = root.map()?;
    if let Some(jobs) = root.get("jobs") {
        for job in jobs.map()?.values() {
            let body = job.map()?;
            if let Some(steps) = body.get("steps") {
                visit(steps, &mut found)?;
            } else if let Some(reusable) = body.get("uses") {
                reusable.scalar()?;
            } else {
                return Err("job needs steps or a reusable workflow".into());
            }
        }
    } else if let Some(runs) = root.get("runs") {
        let runs = runs.map()?;
        if runs
            .get("using")
            .ok_or("action requires running mode")?
            .scalar()?
            == "composite"
        {
            visit(
                runs.get("steps").ok_or("composite action needs steps")?,
                &mut found,
            )?;
        } else {
            return Err("unknown local action execution mode".into());
        }
    } else {
        return Err("unrecognized workflow or local action".into());
    }
    Ok(found)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkflowFile {
    Workflow,
    CompositeAction,
}

pub fn validate_workflow_structure(
    source: &str,
    file: WorkflowFile,
    expected_rust_toolchain: Option<&str>,
) -> Result<(), String> {
    validate_named_workflow_structure(source, file, expected_rust_toolchain, None)
}

pub fn validate_named_workflow_structure(
    source: &str,
    file: WorkflowFile,
    expected_rust_toolchain: Option<&str>,
    path: Option<&[u8]>,
) -> Result<(), String> {
    let root = parse(source)?;
    let fields = root.map()?;
    let correct_kind = match file {
        WorkflowFile::Workflow => fields.contains_key("jobs") && !fields.contains_key("runs"),
        WorkflowFile::CompositeAction => {
            fields.contains_key("runs") && !fields.contains_key("jobs")
        }
    };
    if !correct_kind {
        return Err("workflow file does not declare its required execution structure".into());
    }
    collect(&root)?;
    let allow_reviewed_diagnostic_calls = file == WorkflowFile::Workflow
        && path == Some(b".github/workflows/verification-release-components.yml")
        && fields
            .get("permissions")
            .and_then(|node| node.map().ok())
            .is_some_and(|permissions| {
                permissions.len() == 1
                    && permissions
                        .get("contents")
                        .and_then(|node| node.scalar().ok())
                        == Some("read")
            });
    if allow_reviewed_diagnostic_calls {
        let jobs = fields
            .get("jobs")
            .ok_or("missing Release diagnostic jobs")?
            .map()?;
        for (name, _) in diagnostic_parallel_targets::RELEASE_PARALLEL_TARGETS {
            let job = jobs
                .get(name)
                .ok_or_else(|| format!("missing exact Release diagnostic host {name}"))?
                .map()?;
            if !registered_native_diagnostic_call(name, job) {
                return Err(format!("unregistered Release diagnostic host route {name}"));
            }
        }
    }
    validate_launches(
        &root,
        expected_rust_toolchain,
        allow_reviewed_diagnostic_calls,
        path,
    )
}

fn transport(shell: &str) -> Result<(), String> {
    if matches!(shell, "bash" | "sh" | "pwsh" | "powershell") {
        Ok(())
    } else {
        Err("unregistered workflow shell transport".into())
    }
}

fn validate_defaults(fields: &BTreeMap<Cow<'_, str>, Node<'_>>) -> Result<(), String> {
    if let Some(defaults) = fields.get("defaults")
        && let Some(run) = defaults.map()?.get("run")
        && let Some(shell) = run.map()?.get("shell")
    {
        transport(shell.scalar()?)?;
    }
    if let Some(env) = fields.get("env") {
        for key in env.map()?.keys() {
            let key = key.to_ascii_uppercase();
            if matches!(
                key.as_str(),
                "PATH"
                    | "BASH_ENV"
                    | "ENV"
                    | "RUSTC"
                    | "RUSTC_WRAPPER"
                    | "RUSTC_WORKSPACE_WRAPPER"
                    | "CARGO_HOME"
                    | "CARGO_BUILD_RUSTC"
                    | "CARGO_BUILD_RUSTC_WRAPPER"
                    | "CARGO_BUILD_RUSTC_WORKSPACE_WRAPPER"
                    | "LD_PRELOAD"
                    | "DYLD_INSERT_LIBRARIES"
            ) {
                return Err(format!(
                    "workflow may not override execution control environment: {key}"
                ));
            }
        }
    }
    Ok(())
}

fn validate_defaults_with_committed_pin(
    fields: &BTreeMap<Cow<'_, str>, Node<'_>>,
    expected_rust_toolchain: Option<&str>,
) -> Result<(), String> {
    validate_defaults(fields)?;
    if let Some(env) = fields.get("env") {
        for (key, selector) in env.map()? {
            let key = key.to_ascii_uppercase();
            if !workflow_exact_rustup_selector_allowed!(
                key == "RUSTUP_TOOLCHAIN",
                expected_rust_toolchain,
                selector.scalar()
            ) {
                return Err(match expected_rust_toolchain {
                    Some(expected) => format!(
                        "RUSTUP_TOOLCHAIN override must match committed channel {expected} exactly"
                    ),
                    None => {
                        "RUSTUP_TOOLCHAIN override requires a committed rust-toolchain.toml channel"
                            .into()
                    }
                });
            }
        }
    }
    Ok(())
}

fn validate_action(
    step: &BTreeMap<Cow<'_, str>, Node<'_>>,
    expected_rust_toolchain: Option<&str>,
) -> Result<(), String> {
    let action = step.get("uses").ok_or("missing action route")?.scalar()?;
    match action {
        "./.github/actions/hci-formal" => Ok(()),
        "./.github/actions/dependency-audit" => {
            let with = step
                .get("with")
                .ok_or("dependency audit requires an explicit Rust runtime")?
                .map()?;
            let runtime = with
                .get("runtime")
                .ok_or("dependency audit requires an explicit Rust runtime")?
                .scalar()?;
            if matches!(
                runtime,
                "${{ github.workspace }}/dependency-audit-source/target/debug/ai-cockpit"
                    | "${{ github.workspace }}/target/release/ai-cockpit"
            ) {
                Ok(())
            } else {
                Err("dependency audit runtime is not a registered local Rust binary".into())
            }
        }
        _ if crate::action_runtime_policy::has_approved_action_pin(action) => {
            if action.starts_with("dtolnay/rust-toolchain@") {
                let expected = expected_rust_toolchain.ok_or(
                    "Rust toolchain setup requires a committed rust-toolchain.toml channel",
                )?;
                let actual = step
                    .get("with")
                    .ok_or("Rust toolchain setup is missing its explicit with selector")?
                    .map()?
                    .get("toolchain")
                    .ok_or("Rust toolchain setup is missing its explicit toolchain")?
                    .scalar()?;
                if actual != expected {
                    return Err(format!(
                        "Rust toolchain setup does not match committed channel {expected}: {actual}"
                    ));
                }
            }
            Ok(())
        }
        _ => Err(format!(
            "action is not registered at its approved runtime pin: {action}"
        )),
    }
}

fn validate_matrix_node(node: &Node<'_>, key: &str) -> Result<(), String> {
    match node {
        Node::Map(fields) => {
            for (field, value) in fields {
                validate_matrix_node(value, field)?;
            }
        }
        Node::Sequence(values) => {
            for value in values {
                validate_matrix_node(value, key)?;
            }
        }
        Node::Scalar(value, _) => {
            if key == "helper_binary"
                && !matches!(value.as_ref(), "cockpit-release" | "cockpit-release.exe")
            {
                return Err("matrix helper must resolve to the native release binary".into());
            }
            if matches!(key, "helper_artifact" | "target" | "helper_binary")
                && (value.is_empty()
                    || !value.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
                    }))
            {
                return Err(format!(
                    "matrix execution selector must be literal data: {key}"
                ));
            }
        }
    }
    Ok(())
}

#[path = "../../../tests/ci/verification_parallel_targets.rs"]
mod diagnostic_parallel_targets;

fn registered_native_diagnostic_call(name: &str, job: &BTreeMap<Cow<'_, str>, Node<'_>>) -> bool {
    let route = |key| job.get(key).and_then(|node| node.scalar().ok());
    if route("uses") != Some("./.github/workflows/verification-native-components.yml") {
        return false;
    }
    let Some(with) = job.get("with").and_then(|node| node.map().ok()) else {
        return false;
    };
    let input = |key| with.get(key).and_then(|node| node.scalar().ok());
    if input("candidate_sha") != Some("${{ inputs.candidate_sha }}")
        || input("mode") != Some("${{ inputs.mode }}")
    {
        return false;
    }
    match name {
        "native-components" => {
            job.len() == 3
                && route("if") == Some("inputs.native_target != 'all-native'")
                && with.len() == 3
                && input("native_target") == Some("${{ inputs.native_target }}")
        }
        "common-gate-component" => {
            job.len() == 3
                && route("if")
                    == Some(
                        r#"contains(fromJSON('["x86_64-apple-darwin","aarch64-apple-darwin","x86_64-pc-windows-msvc"]'), inputs.native_target)"#,
                    )
                && with.len() == 4
                && input("native_target") == Some("x86_64-unknown-linux-gnu")
                && input("component_role") == Some("release-common")
        }
        _ => diagnostic_parallel_targets::RELEASE_PARALLEL_TARGETS
            .iter()
            .find(|(job_name, _)| *job_name == name)
            .is_some_and(|(_, target)| {
                job.len() == 3
                    && route("if") == Some("inputs.native_target == 'all-native'")
                    && with.len() == 4
                    && input("native_target") == Some(*target)
                    && input("component_role") == Some("release-parallel")
            }),
    }
}

fn windows_checkout_config(
    path: Option<&[u8]>,
    name: &str,
    job: &Node<'_>,
    steps: &[Node<'_>],
) -> Result<Option<usize>, String> {
    let (index, condition, host, eligibility) = match (path, name) {
        (Some(b".github/workflows/ci.yml"), "windows-runtime-suites") => (
            1,
            None,
            workflow_profile::PROFILE
                .platform("x86_64-pc-windows-msvc")
                .runner_image
                .clone(),
            "!cancelled() && needs.route.result == 'success' && (needs.platform-impact.result != 'success' || needs.platform-impact.outputs.windows_any != 'false')",
        ),
        (Some(b".github/workflows/verification-native-components.yml"), "run-component") => {
            let targets = [
                "x86_64-unknown-linux-gnu",
                "aarch64-unknown-linux-gnu",
                "x86_64-apple-darwin",
                "aarch64-apple-darwin",
                "x86_64-pc-windows-msvc",
            ];
            let images = targets
                .map(|target| {
                    format!(
                        r#""{target}":"{}""#,
                        workflow_profile::PROFILE.platform(target).runner_image
                    )
                })
                .join(",");
            (
                5,
                Some("env.VERIFICATION_REQUEST_REJECTED == 'false' && runner.os == 'Windows'"),
                format!("${{{{ fromJSON('{{{images}}}')[inputs.native_target] }}}}"),
                "github.event_name == 'workflow_dispatch' && github.ref_type == 'branch' && github.actor == github.repository_owner && github.triggering_actor == github.repository_owner && github.event.sender.login == github.repository_owner",
            )
        }
        _ => return Ok(None),
    };
    let fields = job.map()?;
    let checkout = steps
        .get(index - 1)
        .ok_or("missing Windows checkout")?
        .map()?;
    let config = steps
        .get(index)
        .ok_or("missing Windows checkout configuration")?
        .map()?;
    let value = |node: &Node<'_>, key: &str, want: &str| {
        node.map()
            .ok()
            .and_then(|m| m.get(key))
            .and_then(|n| n.scalar().ok())
            == Some(want)
    };
    let step = &steps[index - 1];
    let local = &steps[index];
    let action = crate::action_runtime_policy::approved_action_reference("actions/checkout")
        .ok_or("missing checkout pin")?;
    let inputs = checkout
        .get("with")
        .ok_or("missing Windows checkout inputs")?;
    let env = checkout
        .get("env")
        .ok_or("missing Windows checkout environment")?;
    let conditional = usize::from(condition.is_some());
    if !value(job, "runs-on", &host)
        || !value(job, "if", eligibility)
        || fields.contains_key("defaults")
        || checkout.len() != 3 + conditional + usize::from(checkout.contains_key("name"))
        || config.len() != 1 + conditional + usize::from(config.contains_key("name"))
        || !value(step, "uses", &action)
        || inputs.map()?.len() != 2 + conditional
        || !value(inputs, "fetch-depth", "0")
        || !value(inputs, "persist-credentials", "false")
        || condition.is_some_and(|test| {
            !value(step, "if", test)
                || !value(local, "if", test)
                || !value(inputs, "ref", "${{ github.sha }}")
        })
        || env.map()?.len() != 3
        || !value(env, "GIT_CONFIG_COUNT", "1")
        || !value(env, "GIT_CONFIG_KEY_0", "core.autocrlf")
        || !value(env, "GIT_CONFIG_VALUE_0", "false")
        || !value(local, "run", "git config --local core.autocrlf false")
        || steps
            .iter()
            .filter(|s| {
                value(s, "uses", &action)
                    && s.map().is_ok_and(|m| {
                        m.get("env")
                            .is_some_and(|e| value(e, "GIT_CONFIG_KEY_0", "core.autocrlf"))
                    })
            })
            .count()
            != 1
    {
        return Err("unregistered Windows candidate checkout configuration".into());
    }
    Ok(Some(index))
}

fn validate_launches(
    root: &Node<'_>,
    expected_rust_toolchain: Option<&str>,
    allow_reviewed_diagnostic_calls: bool,
    path: Option<&[u8]>,
) -> Result<(), String> {
    fn steps(
        body: &Node<'_>,
        job: &str,
        expected_rust_toolchain: Option<&str>,
        allow_independent_native: bool,
        local_checkout: Option<usize>,
    ) -> Result<(), String> {
        for (position, step) in body.seq()?.iter().enumerate() {
            let step = step.map()?;
            validate_defaults_with_committed_pin(step, expected_rust_toolchain)?;
            let Some(run) = step.get("run") else {
                validate_action(step, expected_rust_toolchain)?;
                continue;
            };
            let run = run.scalar()?;
            let id = step.get("id").map(Node::scalar).transpose()?.unwrap_or("");
            let shell = step.get("shell").map(Node::scalar).transpose()?;
            let launch = || -> Result<(), String> {
                if local_checkout == Some(position) {
                    return Ok(());
                }
                if allow_independent_native
                    && hci_formal_wiring::independent_release_native::native_launch(
                        job, id, shell, run,
                    )
                {
                    return Ok(());
                }
                if let Some(result) =
                    release_manifest_wire::validate_staged_driver_native_launch(job, id, shell, run)
                {
                    return result;
                }
                if shell == Some(r#"/usr/bin/sha256sum --strict --check "{0}""#) {
                    let target = match (job, id) {
                        ("release_close", "close_writer_source_checksum") => {
                            "release-close-writer-download/cockpit-ci-release-close"
                        }
                        ("release_close", "close_writer_staged_checksum") => {
                            "release-close-writer/release/.cockpit-ci-release-close.staged"
                        }
                        _ => return Err("unregistered checksum data step".into()),
                    };
                    let data = r"${{ needs.release_input_preflight.outputs.close_writer_sha256 }}  ${{ runner.temp }}/";
                    if run.trim() != format!("{data}{target}") {
                        return Err("checksum step must contain only the exact producer digest and staged path".into());
                    }
                    return Ok(());
                }
                if let Some(shell) = shell {
                    transport(shell)?;
                }
                let source = "$RUNNER_TEMP/release-close-writer-download/cockpit-ci-release-close";
                let staged =
                    "$RUNNER_TEMP/release-close-writer/release/.cockpit-ci-release-close.staged";
                let installed =
                    "$RUNNER_TEMP/release-close-writer/release/cockpit-ci-release-close";
                if job == "release_close" {
                    let expected = match id {
                        "close_writer_unavailable" => Some("/usr/bin/false".to_owned()),
                        "close_writer_source_mode" => {
                            Some(format!(r#"/usr/bin/test -f "{source}" -a ! -L "{source}""#))
                        }
                        "close_writer_staged_mode" => {
                            Some(format!(r#"/usr/bin/test -f "{staged}" -a ! -L "{staged}""#))
                        }
                        "close_writer_staged" => Some(format!(
                            r#"/usr/bin/install -D -m 0755 -- "{source}" "{staged}""#
                        )),
                        "close_writer_restored" => Some(format!(
                            r#"/usr/bin/mv --no-copy -T -- "{staged}" "{installed}""#
                        )),
                        _ => None,
                    };
                    let exact = expected.as_deref() == Some(run.trim());
                    if exact {
                        return Ok(());
                    }
                }
                crate::workflow_launch::validate_direct_launch(run)
            };
            launch().map_err(|error| {
                let name = step
                    .get("name")
                    .and_then(|value| value.scalar().ok())
                    .unwrap_or(id);
                format!("{job}/{name}: {error}")
            })?;
        }
        Ok(())
    }

    let fields = root.map()?;
    validate_defaults_with_committed_pin(fields, expected_rust_toolchain)?;
    if let Some(jobs) = fields.get("jobs") {
        let allow_independent_native = jobs.map()?.contains_key("native_release_quality");
        if allow_independent_native {
            hci_formal_wiring::independent_release_native::validate(fields)?;
        }
        for (name, job_node) in jobs.map()? {
            let job = job_node.map()?;
            validate_defaults_with_committed_pin(job, expected_rust_toolchain)?;
            if let Some(strategy) = job.get("strategy")
                && let Some(matrix) = strategy.map()?.get("matrix")
            {
                matrix.map()?;
                validate_matrix_node(matrix, "")?;
            }
            if let Some(body) = job.get("steps") {
                let local = windows_checkout_config(path, name, job_node, body.seq()?)?;
                if local.is_some()
                    && (fields.contains_key("defaults")
                        || [fields, job].into_iter().any(|scope| {
                            scope
                                .get("env")
                                .and_then(|node| node.map().ok())
                                .is_some_and(|env| {
                                    env.keys()
                                        .any(|k| k.to_ascii_uppercase().starts_with("GIT_"))
                                })
                        }))
                {
                    return Err("unexpected Windows checkout defaults".into());
                }
                steps(
                    body,
                    name,
                    expected_rust_toolchain,
                    allow_independent_native,
                    local,
                )?;
            } else if !(allow_reviewed_diagnostic_calls
                && registered_native_diagnostic_call(name, job))
            {
                return Err(format!(
                    "{name}: reusable workflow route requires explicit native verification"
                ));
            }
        }
    } else if let Some(runs) = fields.get("runs") {
        let runs = runs.map()?;
        steps(
            runs.get("steps").ok_or("missing composite steps")?,
            "composite",
            expected_rust_toolchain,
            false,
            None,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn obtains_actual_decoded_run_from_quoted_key_and_folded_step() {
        let root = parse("jobs: {ci: {steps: [{\"r\\u0075n\": cargo test}]}}").unwrap();
        assert_eq!(collect(&root).unwrap(), [("", "cargo test")]);
        let root = parse("runs:\n  using: composite\n  steps:\n    - run: >-\n        cargo test\n        --locked\n").unwrap();
        assert_eq!(collect(&root).unwrap(), [("", "cargo test --locked")]);
    }

    #[test]
    fn rejects_duplicate_jobs_steps_run_alias_merges_and_second_documents() {
        for bad in [
            "jobs: {ci: {}, ci: {}}",
            "jobs: {ci: {steps: [], steps: []}}",
            "jobs: {ci: {steps: [{run: cargo test, \"r\\u0075n\": python3} ]}}",
            "jobs: {ci: {steps: [&original {run: cargo test}, *original]}}",
            "jobs: {ci: {steps: [{<<: {run: cargo test}}]}}",
            "jobs: {}\n---\njobs: {}",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn unregistered_action_matrix_and_environment_cannot_redirect_execution() {
        for source in [
            "jobs: {ci: {steps: [{uses: docker://python:3}]}}",
            "jobs: {ci: {steps: [{uses: actions/checkout@main}]}}",
            "jobs: {ci: {steps: [{uses: actions/checkout@0000000000000000000000000000000000000000}]}}",
            "jobs: {ci: {uses: owner/repo/.github/workflows/any.yml@main}}",
            "jobs: {ci: {strategy: {matrix: {helper_binary: [python3]}}, steps: [{run: cargo build}]}}",
            "jobs: {ci: {strategy: {matrix: {target: ['x; python -V']}}, steps: [{run: cargo build}]}}",
            "jobs: {ci: {env: {RUSTC_WRAPPER: bash}, steps: [{run: cargo build}]}}",
            "jobs: {ci: {steps: [{run: cargo build --config build.rustc-wrapper=python3}]}}",
        ] {
            assert!(
                validate_workflow_structure(source, WorkflowFile::Workflow, None).is_err(),
                "{source}"
            );
        }
    }

    #[test]
    fn currently_registered_workflows_have_unambiguous_structure() {
        let inputs = [
            (
                ".github/workflows/ci.yml",
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../.github/workflows/ci.yml"
                )),
                WorkflowFile::Workflow,
            ),
            (
                ".github/workflows/release.yml",
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../.github/workflows/release.yml"
                )),
                WorkflowFile::Workflow,
            ),
            (
                ".github/actions/dependency-audit/action.yml",
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../.github/actions/dependency-audit/action.yml"
                )),
                WorkflowFile::CompositeAction,
            ),
            (
                ".github/actions/hci-formal/action.yml",
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../.github/actions/hci-formal/action.yml"
                )),
                WorkflowFile::CompositeAction,
            ),
        ];
        let declared = include_str!("../../../rust-toolchain.toml")
            .lines()
            .find_map(|line| line.strip_prefix("channel = "))
            .unwrap()
            .trim_matches('"');
        for (name, source, kind) in inputs {
            assert_eq!(
                validate_named_workflow_structure(
                    source,
                    kind,
                    Some(declared),
                    Some(name.as_bytes())
                ),
                Ok(())
            );
        }
    }

    #[test]
    fn ambiguous_execution_shapes_are_errors() {
        for bad in [
            "jobs: {ci: {steps: [{run: [cargo, test]}]}}",
            "jobs: {ci: {steps: [{run: cargo test, uses: external/invalid}]}}",
            "jobs: {ci: {runs: blah}}",
            "runs: {using: node24}",
        ] {
            let root = parse(bad).unwrap();
            assert!(collect(&root).is_err(), "{bad}");
        }
    }
}

#[cfg(test)]
mod test_fixtures;

#[cfg(test)]
#[path = "workflow_structure/cargo_lock_regressions.rs"]
mod cargo_lock_regressions;

mod release_version_route;
pub use release_version_route::{
    validate_release_version_route, validate_release_version_route_in_repository,
};

pub mod windows_native_checks;
