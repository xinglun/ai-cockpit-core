#[path = "deadlines/linux_diagnostic_budget_rule.rs"]
mod linux_diagnostic_budget_rule;
use linux_diagnostic_budget_rule::linux_diagnostic_budget;
#[path = "deadlines/release_job_envelopes.rs"]
mod release_job_envelopes;
pub(super) use release_job_envelopes::{NATIVE_JOB_TIMEOUT, NATIVE_STEP_TIMEOUT};

use super::{Node, parse};
use saphyr_parser::ScalarStyle;
use std::{borrow::Cow, collections::BTreeMap};

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

const TIMEOUT: &str = "timeout-minutes";
const MAX_WORKFLOW_JOB_MINUTES: u16 = 90;
const MIN_CLEANUP_MINUTES: u16 = 10;
const LINUX_CI_SETUP_MINUTES: u16 = 10;
const LINUX_CI_JOB_MINUTES: u16 = 165;
const LINUX_RELEASE_SOURCE_JOB_MINUTES: u16 = 120;
pub const ORDINARY_LINUX_GATE_STEP_MINUTES: u16 = 90;
pub const ORDINARY_LINUX_GATE_STEP_SECONDS: u64 = ORDINARY_LINUX_GATE_STEP_MINUTES as u64 * 60;
pub const ORDINARY_LINUX_GATE_STEP_MILLIS: u64 = ORDINARY_LINUX_GATE_STEP_SECONDS * 1000;
pub fn linux_diagnostic_timeouts(
    profile: &super::workflow_profile::WorkflowProfile,
) -> [(&'static str, String); 8] {
    let setup = LINUX_CI_SETUP_MINUTES;
    let cleanup = MIN_CLEANUP_MINUTES;
    let prepare = 10;
    let build = 25;
    let budget = &profile.budgets;
    let ordinary = ORDINARY_LINUX_GATE_STEP_MINUTES;
    let release = budget.native_default_step_minutes;
    let linux = "endsWith(inputs.native_target, '-unknown-linux-gnu')";
    let setup_step = format!("${{{{ {linux} && {setup} || 135 }}}}");
    let (ordinary_step, small) =
        linux_diagnostic_budget!(ordinary, setup, prepare, build, cleanup, 135_u16);
    let (release_step, full) = linux_diagnostic_budget!(
        release,
        setup,
        prepare,
        build,
        cleanup,
        budget.native_default_job_minutes
    );
    [
        (
            "",
            format!(
                "${{{{ {linux} && (inputs.mode == 'release_tests' && {full} || {small}) || 135 }}}}"
            ),
        ),
        ("Checkout exact diagnostic candidate", setup_step.clone()),
        ("Checkout exact workflow tools", setup_step.clone()),
        ("Install pinned Rust toolchain", setup_step),
        (
            "Prepare declared Linux Gate Cargo inputs",
            prepare.to_string(),
        ),
        (
            "Build Linux candidate diagnostic executor",
            build.to_string(),
        ),
        (
            "Run selected Linux Gates and record partial evidence explicitly",
            format!(
                "${{{{ inputs.mode == 'release_tests' && {} || {} }}}}",
                release_step, ordinary_step
            ),
        ),
        (
            "Retain bounded native Linux diagnostic receipt",
            cleanup.to_string(),
        ),
    ]
}

#[test]
fn diagnostic_envelope_keeps_setup_and_teardown_separate() {
    let profile = &super::workflow_profile::PROFILE;
    let times = linux_diagnostic_timeouts(profile);
    assert!(times[0].1.contains("315 || 195"));
    assert!(times[0].1.ends_with("|| 135 }}"));
    assert!(times[6].1.contains("220 || 100"));
    assert_eq!(times[7].1, "10");
    for (job, owner) in [(195, 90), (315, 210)] {
        assert_eq!(job - 4 * 10 - 10 - 25 - owner, 3 * 10);
    }
}

const WINDOWS_REPOSITORY_JOB: &str = "windows-runtime-suites";
const WINDOWS_REPOSITORY_JOB_MAX_MINUTES: u16 = 115;
const WINDOWS_REPOSITORY_SUITE_MAX_MINUTES: u16 = 105;
const MAC: &str = "macos-workspace";
const MAC_TEMP: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-temp"#;
const MAC_PRECOMPILE: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-precompile"#;
const MAC_SCANNER: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-serial-scanner"#;
const MAC_SUITE: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-run-local-roles"#;
const MAC_AUTHORITY: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-authority-plan"#;
const MAC_AGGREGATE: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-aggregate"#;
const MAC_CLEANUP: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-cleanup"#;
const MAC_JOB_MINUTES: u16 = 150;
const MAC_SUITE_MINUTES: u16 = 105;

#[derive(Clone, Copy)]
pub enum RepositoryGateDispatch {
    Ci,
    Release,
}

impl RepositoryGateDispatch {
    pub const fn job(self) -> &'static str {
        match self {
            Self::Ci => "quality",
            Self::Release => "source_quality",
        }
    }

    pub const fn operation(self) -> &'static str {
        match self {
            Self::Ci => "run-hosted-gates",
            Self::Release => "--release-join",
        }
    }

    const fn entry(self) -> &'static str {
        match self {
            Self::Ci => "__ci-quality-route",
            Self::Release => "__repository-gate-execute",
        }
    }

    fn matches(self, run: &str) -> bool {
        let run = run.trim_matches([' ', '\t', '\n']);
        if run.contains(['\n', '\r']) {
            return false;
        }
        let expected: &[&str] = match self {
            Self::Ci => &["target/release/ai-cockpit", self.entry(), self.operation()],
            Self::Release => &[
                "target/release/ai-cockpit",
                self.entry(),
                self.operation(),
                "--repo",
                "release-source",
            ],
        };
        run.split([' ', '\t'])
            .filter(|word| !word.is_empty())
            .eq(expected.iter().copied())
    }

    pub(super) fn find_in_steps<'a, 's>(
        self,
        steps: &'a [Node<'s>],
    ) -> Result<(usize, &'a Fields<'s>), String> {
        let mut found = None;
        for (index, step) in steps.iter().enumerate() {
            let fields = step.map()?;
            if scalar(fields, "run")?.is_some_and(|run| self.matches(run))
                && (fields.contains_key("uses") || found.replace((index, fields)).is_some())
            {
                return Err("workflow must declare one exact native step without aliases".into());
            }
        }
        found.ok_or_else(|| "workflow is missing the registered native step".into())
    }

    pub fn check_workflow(self, workflow: &str) -> Result<(), String> {
        let root = parse(workflow)?;
        self.find_in_steps(steps(self.job_fields(&root)?)?)?;
        Ok(())
    }

    fn job_fields<'a, 's>(self, root: &'a Node<'s>) -> Result<&'a Fields<'s>, String> {
        jobs(root)?
            .get(self.job())
            .ok_or_else(|| format!("workflow is missing dispatch job {}", self.job()))?
            .map()
    }
}

#[derive(Clone, Copy)]
enum StepCommand {
    Exact(&'static str),
    Dispatch(RepositoryGateDispatch),
}

impl StepCommand {
    fn find<'a, 's>(self, steps: &'a [Node<'s>]) -> Result<(usize, &'a Fields<'s>), String> {
        match self {
            Self::Exact(command) => exact_step(steps, command),
            Self::Dispatch(dispatch) => dispatch.find_in_steps(steps),
        }
    }
}

struct Deadline {
    job: &'static str,
    command: StepCommand,
    condition: Option<&'static str>,
    label: &'static str,
    limit: u16,
}

macro_rules! windows_repository_command_2 {
    () => {
        "cargo test --locked --offline -p cockpit-repository --lib -- --test-threads=1 --skip lifecycle:: --skip contract_amendment:: --skip archived_reopen::"
    };
}

macro_rules! windows_repository_command_1 {
    () => {
        "cargo test --locked --offline -p cockpit-repository --lib -- --test-threads=1 lifecycle:: contract_amendment:: archived_reopen::"
    };
}

pub const WINDOWS_REPOSITORY_LIBRARY_SHARDS: [(&str, &str); 2] = [
    (
        "verify Windows repository lifecycle, Contract and archived reopen",
        windows_repository_command_1!(),
    ),
    (
        "verify remaining Windows repository library behavior",
        windows_repository_command_2!(),
    ),
];

const CI_DEADLINES: &[Deadline] = &[
    Deadline {
        job: RepositoryGateDispatch::Ci.job(),
        command: StepCommand::Dispatch(RepositoryGateDispatch::Ci),
        condition: None,
        label: "repository gate dispatch",
        limit: ORDINARY_LINUX_GATE_STEP_MINUTES,
    },
    Deadline {
        job: MAC,
        command: StepCommand::Exact(MAC_SUITE),
        condition: None,
        label: "Mac workspace suite",
        limit: MAC_SUITE_MINUTES,
    },
    Deadline {
        job: WINDOWS_REPOSITORY_JOB,
        command: StepCommand::Exact(
            r#"& "$env:RUNNER_TEMP/windows-ci-build/debug/cockpit-windows-suite-aggregate.exe" --run-local-suites"#,
        ),
        condition: None,
        label: "Windows same-runner native suite",
        limit: WINDOWS_REPOSITORY_SUITE_MAX_MINUTES,
    },
];

const RELEASE_DEADLINES: &[Deadline] = &[
    Deadline {
        job: "native_release_quality",
        command: StepCommand::Exact(
            super::hci_formal_wiring::independent_release_native::NATIVE_COMMAND,
        ),
        condition: None,
        label: "five native release inventories",
        limit: 210,
    },
    Deadline {
        job: "build",
        command: StepCommand::Exact(
            "cargo build --locked --release --package cockpit-cli --bin ai-cockpit --target ${{ matrix.target }}",
        ),
        condition: None,
        label: "target binary build",
        limit: 65,
    },
];

fn scalar<'a>(fields: &'a Fields<'_>, key: &str) -> Result<Option<&'a str>, String> {
    fields.get(key).map(Node::scalar).transpose()
}

fn jobs<'a, 's>(root: &'a Node<'s>) -> Result<&'a Fields<'s>, String> {
    root.map()?
        .get("jobs")
        .ok_or("workflow must declare jobs with explicit timeout budgets")?
        .map()
}

fn steps<'a, 's>(job: &'a Fields<'s>) -> Result<&'a [Node<'s>], String> {
    job.get("steps")
        .ok_or("workflow job is missing steps")?
        .seq()
}

fn timeout(fields: &Fields<'_>) -> Option<u16> {
    let Node::Scalar(value, ScalarStyle::Plain) = fields.get(TIMEOUT)? else {
        return None;
    };
    value.parse().ok().filter(|minutes| *minutes > 0)
}

fn exact_step<'a, 's>(
    steps: &'a [Node<'s>],
    command: &str,
) -> Result<(usize, &'a Fields<'s>), String> {
    let mut found = None;
    for (index, step) in steps.iter().enumerate() {
        let fields = step.map()?;
        let Some(run) = scalar(fields, "run")? else {
            continue;
        };
        if run
            .split_ascii_whitespace()
            .eq(command.split_ascii_whitespace())
            && (run.trim() != command
                || fields.contains_key("uses")
                || found.replace((index, fields)).is_some())
        {
            return Err("workflow must declare one exact native step without aliases".into());
        }
    }
    found.ok_or_else(|| "workflow is missing the registered native step".into())
}

fn check_workflow_timeouts(
    workflow: &str,
    deadlines: &[Deadline],
    workflow_kind: RepositoryGateDispatch,
) -> Result<(), String> {
    let root = parse(workflow)?;
    let jobs = jobs(&root)?;
    if jobs.is_empty() {
        return Err("workflow must declare jobs with explicit timeout budgets".into());
    }
    if matches!(workflow_kind, RepositoryGateDispatch::Release) {
        release_job_envelopes::require_jobs(jobs)?;
    }
    let job_limit = |name: &str, job: &Fields<'_>| -> Result<u16, String> {
        if matches!(workflow_kind, RepositoryGateDispatch::Release)
            && let Some(limit) = release_job_envelopes::job_budget(name, job)?
        {
            return Ok(limit);
        }
        let exact_linux_budget = match workflow_kind {
            RepositoryGateDispatch::Ci if name == RepositoryGateDispatch::Ci.job() => {
                Some(LINUX_CI_JOB_MINUTES)
            }
            RepositoryGateDispatch::Release if name == RepositoryGateDispatch::Release.job() => {
                Some(LINUX_RELEASE_SOURCE_JOB_MINUTES)
            }
            _ => None,
        };
        if let Some(minutes) = exact_linux_budget {
            return timeout(job)
                .filter(|actual| *actual == minutes)
                .ok_or_else(|| {
                    format!("{name} must declare the exact Linux job budget of {minutes} minutes")
                });
        }
        let maximum = match workflow_kind {
            RepositoryGateDispatch::Ci if name == MAC => MAC_JOB_MINUTES,
            RepositoryGateDispatch::Ci if name == WINDOWS_REPOSITORY_JOB => {
                WINDOWS_REPOSITORY_JOB_MAX_MINUTES
            }
            _ => MAX_WORKFLOW_JOB_MINUTES,
        };
        timeout(job)
            .filter(|minutes| *minutes <= maximum)
            .ok_or_else(|| {
                format!("{name} must declare one integer timeout from 1 to {maximum} minutes")
            })
    };
    for (name, job) in jobs {
        job_limit(name, job.map()?)?;
    }
    for deadline in deadlines {
        let invalid = || {
            format!(
                "{}/{} needs a bounded timeout and at least {MIN_CLEANUP_MINUTES} minutes of job budget for cleanup and diagnostics",
                deadline.job, deadline.label
            )
        };
        let job = jobs.get(deadline.job).ok_or_else(invalid)?.map()?;
        let (_, step) = deadline.command.find(steps(job)?).map_err(|_| invalid())?;
        let job_limit = job_limit(deadline.job, job)?;
        let minutes = if deadline.job == "native_release_quality" {
            release_job_envelopes::native_step_budget(step)
        } else {
            timeout(step)
        }
        .ok_or_else(invalid)?;
        let synchronized_linux_step = matches!(deadline.command, StepCommand::Dispatch(_));
        if minutes > deadline.limit
            || (synchronized_linux_step && minutes != ORDINARY_LINUX_GATE_STEP_MINUTES)
            || job_limit.saturating_sub(minutes) < MIN_CLEANUP_MINUTES
            || job.contains_key("continue-on-error")
            || step.contains_key("continue-on-error")
            || scalar(step, "if")? != deadline.condition
        {
            return Err(invalid());
        }
    }
    Ok(())
}

pub fn check_ci_timeouts(workflow: &str) -> Result<(), String> {
    check_workflow_timeouts(workflow, CI_DEADLINES, RepositoryGateDispatch::Ci)?;
    let parsed = parse(workflow)?;
    let job = RepositoryGateDispatch::Ci.job_fields(&parsed)?;
    let allocated = steps(job)?.iter().try_fold(0u16, |total, step| {
        let fields = step.map()?;
        if !fields.contains_key(TIMEOUT) {
            return Ok::<u16, String>(total);
        }
        let minutes = timeout(fields).ok_or("quality step needs a fixed positive timeout")?;
        total
            .checked_add(minutes)
            .ok_or_else(|| "quality step timeout sum overflow".into())
    })?;
    if allocated.saturating_add(LINUX_CI_SETUP_MINUTES + MIN_CLEANUP_MINUTES) > LINUX_CI_JOB_MINUTES
    {
        return Err("quality job must cover all bounded steps plus setup and cleanup".into());
    }
    Ok(())
}

pub fn check_release_timeouts(workflow: &str) -> Result<(), String> {
    check_workflow_timeouts(workflow, RELEASE_DEADLINES, RepositoryGateDispatch::Release)?;
    check_retired_release_routes(workflow)
}

fn check_retired_release_routes(workflow: &str) -> Result<(), String> {
    let root = parse(workflow)?;
    let jobs = jobs(&root)?;
    for retired in [
        "staged_intel_candidate",
        "attest_intel_candidate",
        "publish_intel_release",
        "public_intel_acceptance",
        "close_intel_release",
    ] {
        if jobs.contains_key(retired) {
            return Err(format!("retired Release job: {retired}"));
        }
    }
    for job in jobs.values() {
        for step in steps(job.map()?)? {
            let fields = step.map()?;
            if scalar(fields, "run")?.is_some_and(|run| {
                run.contains("verify-preview-native-install")
                    || run.contains("dispatch-quality")
                    || run.contains("dispatch-current")
            }) || scalar(fields, "id")? == Some("preview_native_install")
            {
                return Err("retired Release execution step".into());
            }
            if let Some(with) = fields.get("with").map(Node::map).transpose()?
                && scalar(with, "name")?.is_some_and(|name| name.contains("preview-native-install"))
            {
                return Err("retired Release preview receipt".into());
            }
        }
    }
    Ok(())
}

pub fn check_hosted_dispatch_environment(workflow: &str) -> Result<(), String> {
    let root =
        parse(workflow).map_err(|error| format!("workflow static policy failed: {error}"))?;
    let dispatch = RepositoryGateDispatch::Ci;
    let (_, step) = dispatch
        .find_in_steps(steps(dispatch.job_fields(&root)?)?)
        .map_err(|_| "hosted quality routes must use one bound Rust repository gate dispatch")?;
    if step.contains_key("if") || step.contains_key("continue-on-error") {
        return Err(
            "hosted quality routes must use one bound Rust repository gate dispatch".into(),
        );
    }
    let env = step.get("env").ok_or("workflow static policy failed: Linux hosted repository gates must isolate runner Git configuration")?.map()?;
    if scalar(env, "GIT_CONFIG_NOSYSTEM")? != Some("1")
        || scalar(env, "GIT_CONFIG_GLOBAL")? != Some("/dev/null")
    {
        return Err("workflow static policy failed: Linux hosted repository gates must isolate runner Git configuration".into());
    }
    let before =
        "hosted governance must use the workflow's validated pull request or push checkout";
    if scalar(env, "AI_COCKPIT_GOVERNANCE_TESTED_REVISION")?
        != Some(
            "${{ ((github.event_name == 'pull_request' && steps.quality_route.outputs.lane == 'archived') || ((github.event_name == 'pull_request' || github.event_name == 'push') && steps.quality_route.outputs.lane == 'ordinary')) && steps.quality_route.outputs.tested_revision || '' }}",
        )
    {
        return Err(format!("workflow static policy failed: {before}"));
    }
    for (key, expected) in [
        (
            "AI_COCKPIT_VERIFICATION_RECEIPT",
            "${{ steps.quality_route.outputs.lane == 'active' && 'target/hosted-runtime-verification.json' || '' }}",
        ),
        (
            "AI_COCKPIT_VERIFICATION_ORCHESTRATION",
            "${{ steps.quality_route.outputs.lane == 'active' && 'target/hosted-runtime-orchestration.json' || '' }}",
        ),
        ("ROUTE_LANE", "${{ steps.quality_route.outputs.lane }}"),
        ("AI_COCKPIT_RUNTIME_BIN", "target/release/ai-cockpit"),
        (
            "CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER",
            "${{ github.workspace }}/target/release/cockpit-process-observer-test-runner",
        ),
        (
            "AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256",
            "${{ steps.quality_tools.outputs.observer_runner_sha256 }}",
        ),
    ] {
        if scalar(env, key)? != Some(expected) {
            let message = match key {
                "AI_COCKPIT_VERIFICATION_RECEIPT" | "AI_COCKPIT_VERIFICATION_ORCHESTRATION" => {
                    "repository gates must receive the active hosted verification receipt paths"
                }
                "AI_COCKPIT_RUNTIME_BIN" => "repository gates must receive the candidate Runtime",
                _ => {
                    return Err(format!(
                        "quality source declaration is missing or wrong: {key}"
                    ));
                }
            };
            return Err(format!("workflow static policy failed: {message}"));
        }
    }
    Ok(())
}

pub fn check_route_event_snapshot(workflow: &str) -> Result<(), String> {
    fn mentions_legacy_event(node: &Node<'_>) -> bool {
        match node {
            Node::Map(fields) => fields
                .iter()
                .any(|(key, value)| key.contains("EVENT_BEFORE") || mentions_legacy_event(value)),
            Node::Sequence(items) => items.iter().any(mentions_legacy_event),
            Node::Scalar(value, _) => value.contains("EVENT_BEFORE"),
        }
    }

    let root = parse(workflow)?;
    let route = jobs(&root)?
        .get("route")
        .ok_or("missing quality route job")?
        .map()?;
    let mut plan = None;
    for step in steps(route)? {
        if scalar(step.map()?, "id")? == Some("plan") && plan.replace(step).is_some() {
            return Err("quality route must have one planning step".into());
        }
    }
    let plan = plan.ok_or("missing quality route planning step")?;
    if mentions_legacy_event(plan) {
        return Err("quality route planning must use the admitted event snapshot".into());
    }
    let plan = plan.map()?;
    if scalar(plan, "run")? != Some(r#""$ROUTE_SELECTOR_CONTROL""#) || plan.contains_key("uses") {
        return Err("quality route planning must invoke the admitted route selector".into());
    }
    let env = plan
        .get("env")
        .ok_or("quality route planning is missing environment bindings")?
        .map()?;
    for (key, expected) in [
        ("EVENT_NAME", "${{ github.event_name }}"),
        ("PR_HEAD_REF", "${{ github.event.pull_request.head.ref }}"),
        ("PR_HEAD_SHA", "${{ github.event.pull_request.head.sha }}"),
        ("PR_URL", "${{ github.event.pull_request.html_url }}"),
        ("PR_BASE_SHA", "${{ github.event.pull_request.base.sha }}"),
        (
            "ROUTE_SELECTOR",
            "${{ steps.route_selector.outputs.binary }}",
        ),
        (
            "ROUTE_RUNTIME_SHA256",
            "${{ steps.route_selector.outputs.sha256 }}",
        ),
        (
            "ROUTE_SELECTOR_CONTROL",
            "${{ steps.route_selector.outputs.controller }}",
        ),
    ] {
        if scalar(env, key)? != Some(expected) {
            return Err(format!(
                "quality route planning event binding is missing or wrong: {key}"
            ));
        }
    }
    Ok(())
}

pub fn check_hosted_dispatch_order(
    workflow: &str,
    before: &[&str],
    after: &[&str],
    locked_fetch: bool,
) -> Result<(), String> {
    let root = parse(workflow)?;
    let dispatch = RepositoryGateDispatch::Ci;
    let steps = steps(dispatch.job_fields(&root)?)?;
    let (dispatch_index, _) = dispatch.find_in_steps(steps)?;
    for (names, expected_before) in [(before, true), (after, false)] {
        for name in names {
            let mut position = None;
            for (index, step) in steps.iter().enumerate() {
                if scalar(step.map()?, "name")? == Some(*name) && position.replace(index).is_some()
                {
                    return Err(format!(
                        "hosted report and artifact steps are out of order: {name} is duplicated"
                    ));
                }
            }
            if position.is_none_or(|index| (index < dispatch_index) != expected_before) {
                return Err(format!(
                    "hosted report and artifact steps are out of order: {name}"
                ));
            }
        }
    }
    if locked_fetch
        && exact_step(
            steps,
            "cargo fetch --locked --target x86_64-unknown-linux-gnu",
        )
        .map_or(true, |(index, _)| index >= dispatch_index)
    {
        return Err("workflow static policy failed: the locked workspace dependencies must be available before offline Linux gates".into());
    }
    Ok(())
}

pub fn check_release_dispatch_order(workflow: &str) -> Result<(), String> {
    let root = parse(workflow)?;
    let dispatch = RepositoryGateDispatch::Release;
    let steps = steps(dispatch.job_fields(&root)?)?;
    let (dispatch_index, dispatch) = dispatch
        .find_in_steps(steps)
        .map_err(|_| "workflow static policy failed: native release warning route")?;
    let (versions, _) = exact_step(steps,
        super::release_version_route::VERSIONS)
        .map_err(|_| "workflow static policy failed: release gates must verify the selected source before dispatch")?;
    if versions >= dispatch_index {
        return Err("workflow static policy failed: release gates must verify the selected source before dispatch".into());
    }
    if dispatch.contains_key("if") || dispatch.contains_key("continue-on-error") {
        return Err(
            "native release quality dispatch must neither be skipped nor ignore failure".into(),
        );
    }
    super::hci_formal_wiring::independent_release_native::validate(root.map()?)?;
    Ok(())
}

pub const RELEASE_SOURCE_QUALITY_DISPATCH_ID: &str = "native_release_join";

pub fn check_release_dispatch_budget_and_failure_order(
    workflow: &str,
    persist_failure_step: &str,
    upload_receipts_step: &str,
) -> Result<(), String> {
    let root = parse(workflow)?;
    let dispatch = RepositoryGateDispatch::Release;
    let steps = steps(dispatch.job_fields(&root)?)?;
    let (dispatch_index, step) = dispatch.find_in_steps(steps)?;
    let required_id = RELEASE_SOURCE_QUALITY_DISPATCH_ID;
    let mut matching_ids = 0;
    let mut persist_index = None;
    let mut upload_index = None;
    let mut ambiguous = false;
    for (index, step) in steps.iter().enumerate() {
        let step = step.map()?;
        if scalar(step, "id")? == Some(required_id) {
            matching_ids += 1;
        }
        match scalar(step, "name")? {
            Some(name) if name == persist_failure_step => {
                ambiguous |= persist_index.replace(index).is_some();
            }
            Some(name) if name == upload_receipts_step => {
                ambiguous |= upload_index.replace(index).is_some();
            }
            _ => {}
        }
    }
    if scalar(step, "id")? != Some(required_id) || matching_ids != 1 {
        return Err(format!(
            "release source quality must bind the unique {required_id} step ID to native dispatch"
        ));
    }
    let join_index = super::hci_formal_wiring::independent_release_native::validate(root.map()?)?;
    if ambiguous
        || !persist_index
            .zip(upload_index)
            .is_some_and(|(persist, upload)| {
                dispatch_index == join_index && join_index < persist && persist < upload
            })
    {
        return Err("release source quality must dispatch before persisting failure evidence and then uploading receipts".into());
    }
    Ok(())
}

#[path = "mac_shard_policy.rs"]
mod mac_shard_policy;
pub use mac_shard_policy::{check_mac_suite_configuration, check_mac_validation_dependencies};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workflow_structure::test_fixtures::{
        for_each_line_ending, pattern, replace as changed,
    };

    const CI: &str = include_str!("../../../../.github/workflows/ci.yml");
    const RELEASE: &str = include_str!("../../../../.github/workflows/release.yml");
    const CI_DISPATCH: &str = "target/release/ai-cockpit __ci-quality-route run-hosted-gates";

    #[test]
    fn windows_local_runner_reserves_preparation_and_receipt_time() {
        assert_eq!(check_ci_timeouts(CI), Ok(()));
        let partial_reserve = changed(
            CI,
            "    timeout-minutes: 115\n",
            "    timeout-minutes: 114\n",
        );
        assert!(check_ci_timeouts(&partial_reserve).is_err());
    }

    #[test]
    fn actual_ci_and_release_deadlines_accept_equivalent_yaml_layout_and_names() {
        assert_eq!(check_ci_timeouts(CI), Ok(()));
        assert_eq!(check_release_timeouts(RELEASE), Ok(()));
        let mac_over_budget = changed(CI, "    timeout-minutes: 150", "    timeout-minutes: 151");
        assert!(
            check_ci_timeouts(&mac_over_budget)
                .unwrap_err()
                .contains("macos-workspace")
        );
        let windows_over_budget = changed(
            CI,
            "    timeout-minutes: 115\n",
            "    timeout-minutes: 116\n",
        );
        assert!(
            check_ci_timeouts(&windows_over_budget)
                .unwrap_err()
                .contains("windows-runtime-suites")
        );
        let release_over_budget = changed(RELEASE, "&& 100 || 85 }}", "&& 100 || 91 }}");
        assert!(
            check_release_timeouts(&release_over_budget)
                .unwrap_err()
                .contains("build")
        );
        let mac_insufficient_reserve =
            changed(CI, "    timeout-minutes: 150", "    timeout-minutes: 114");
        assert!(
            check_ci_timeouts(&mac_insufficient_reserve)
                .unwrap_err()
                .contains("cleanup and diagnostics")
        );
        let ci = changed(CI, "\njobs:\n", "\n'jobs':\n");
        let ci = changed(
            &ci,
            "  windows-runtime-suites:",
            "  'windows-runtime-suites':",
        );
        let ci = changed(
            &ci,
            "name: Run exact Mac workspace suite",
            "name: Execute workspace suite",
        );
        let ci = changed(
            &ci,
            "name: run repository gates exactly once",
            "name: Dispatch repository gates",
        );
        let ci = changed(
            &ci,
            "name: Run exact Windows suites using local runner slots",
            "name: Repository directory checks",
        );
        let release = changed(RELEASE, "\njobs:\n", "\n\"jobs\":\n");
        let release = changed(&release, "  build:\n", "  \"build\":\n");
        let release = changed(
            &release,
            "name: Verify and join all five native Release inventories",
            "name: Run source checks",
        );
        let release = changed(
            &release,
            "name: Build the target binary",
            "name: Build the selected platform",
        );
        assert_eq!(check_ci_timeouts(&ci), Ok(()));
        assert_eq!(check_release_timeouts(&release), Ok(()));
    }

    #[test]
    fn retired_preview_install_and_receipt_are_rejected() {
        assert_eq!(check_release_timeouts(RELEASE), Ok(()));
        let anchor = "      - name: Verify and join all five native Release inventories";
        for injected in [
            "      - run: tools/helper verify-preview-native-install --target x86_64-apple-darwin",
            "      - id: preview_native_install\n        run: test",
            "      - uses: actions/upload-artifact\n        with:\n          name: ai-cockpit-preview-native-install",
            "      - run: target/release/ai-cockpit __release-source-quality-preflight dispatch-quality",
        ] {
            assert!(
                check_release_timeouts(&changed(RELEASE, anchor, &format!("{injected}\n{anchor}")))
                    .is_err()
            );
        }
    }

    #[test]
    fn dispatch_deadline_is_independent_of_equivalent_single_command_formatting() {
        for (workflow, dispatch, check) in [(
            CI,
            CI_DISPATCH,
            check_ci_timeouts as fn(&str) -> Result<(), String>,
        )] {
            let command = format!("run: {dispatch}");
            let spaced = format!("run: '{}'", dispatch.replace(' ', "   "));
            let folded = format!(
                "run: >-\n          {}",
                dispatch.replace(' ', "\n          ")
            );
            for equivalent in [spaced, folded] {
                assert_eq!(check(&changed(workflow, &command, &equivalent)), Ok(()));
            }
            for invalid in [
                "run: wrong-dispatch".to_owned(),
                format!("run: {dispatch}; true"),
                format!("run: |\n          {dispatch}\n          true"),
                format!("run: {dispatch}\n      - timeout-minutes: 45\n        run: {dispatch}"),
            ] {
                assert!(
                    check(&changed(workflow, &command, &invalid)).is_err(),
                    "{invalid}"
                );
            }
        }
    }

    #[test]
    fn ordinary_linux_step_budget_matches_sealed_clock_and_keeps_cleanup() {
        let step_minutes = ORDINARY_LINUX_GATE_STEP_MINUTES;
        assert!(
            LINUX_CI_JOB_MINUTES
                >= step_minutes + 18 + 30 + 5 + 2 + LINUX_CI_SETUP_MINUTES + MIN_CLEANUP_MINUTES
        );
        let exact_step =
            format!("id: quality_repository_gates\n        timeout-minutes: {step_minutes}");
        let job_prefix = "runs-on: ubuntu-24.04\n    env:\n      CARGO_INCREMENTAL: '0'\n      CARGO_PROFILE_DEV_DEBUG: '0'\n      CARGO_PROFILE_TEST_DEBUG: '0'\n    permissions:\n      contents: read\n    timeout-minutes: ";
        for_each_line_ending(CI, |workflow| {
            assert_eq!(check_ci_timeouts(workflow), Ok(()));
            assert!(workflow.contains(pattern(workflow, &exact_step).as_ref()));
            for minutes in [step_minutes - 1, step_minutes + 1] {
                let altered_step =
                    format!("id: quality_repository_gates\n        timeout-minutes: {minutes}");
                assert!(check_ci_timeouts(&changed(workflow, &exact_step, &altered_step)).is_err());
            }
            let current_job = format!("{job_prefix}{LINUX_CI_JOB_MINUTES}");
            let no_reserve = changed(
                workflow,
                &current_job,
                &format!("{job_prefix}{}", step_minutes + 9),
            );
            assert!(check_ci_timeouts(&no_reserve).is_err());
            let oversized = changed(
                workflow,
                "timeout-minutes: 5\n        run: cargo fetch --locked --target ",
                "timeout-minutes: 6\n        run: cargo fetch --locked --target ",
            );
            assert_eq!(
                check_ci_timeouts(&oversized),
                Err("quality job must cover all bounded steps plus setup and cleanup".into())
            );
        });
        assert_eq!(check_release_timeouts(RELEASE), Ok(()));
    }

    #[test]
    fn release_linux_source_budget_retains_separate_cleanup_headroom() {
        for_each_line_ending(RELEASE, |workflow| {
            assert_eq!(check_release_timeouts(workflow), Ok(()));
            assert!(
                check_release_timeouts(&changed(
                    workflow,
                    NATIVE_STEP_TIMEOUT.as_str(),
                    "${{ matrix.target == 'x86_64-apple-darwin' && 270 || 211 }}",
                ))
                .is_err()
            );
            assert!(
                check_release_timeouts(&changed(
                    workflow,
                    "timeout-minutes: 120",
                    "timeout-minutes: 99",
                ))
                .is_err()
            );
        });
    }

    #[test]
    fn requires_job_and_step_limits_without_soft_failure() {
        const CRITICAL: &[Deadline] = &[Deadline {
            job: "quality",
            command: StepCommand::Exact("test"),
            condition: None,
            label: "test",
            limit: 45,
        }];
        let workflow = "jobs:\n  quality:\n    timeout-minutes: 165\n    steps:\n      - name: Run gates\n        timeout-minutes: 45\n        run: test\n  other-2:\n    timeout-minutes: 20\n";
        assert_eq!(
            check_workflow_timeouts(workflow, CRITICAL, RepositoryGateDispatch::Ci),
            Ok(())
        );
        for invalid in [
            changed(
                workflow,
                "    timeout-minutes: 20\n",
                "    runs-on: local\n",
            ),
            changed(workflow, "timeout-minutes: 165", "timeout-minutes: 360"),
            changed(workflow, "timeout-minutes: 165", "timeout-minutes: 54"),
            changed(workflow, "timeout-minutes: 45", "timeout-minutes: 46"),
            changed(workflow, "timeout-minutes: 45", "timeout-minutes: 0"),
            changed(
                workflow,
                "timeout-minutes: 45",
                "timeout-minutes: ${{ inputs.minutes }}",
            ),
            changed(
                workflow,
                "timeout-minutes: 45",
                "timeout-minutes: 45\n        continue-on-error: true",
            ),
            changed(
                workflow,
                "timeout-minutes: 45",
                "timeout-minutes: 45\n        'timeout-minutes': 46",
            ),
            changed(
                workflow,
                "timeout-minutes: 165",
                "timeout-minutes: 165\n    continue-on-error: true",
            ),
            changed(workflow, "run: test", "run: another-command"),
            changed(workflow, "run: test", "run: test\n        uses: action@pin"),
            changed(
                workflow,
                "run: test",
                "run: test\n      - run: test\n        timeout-minutes: 45",
            ),
            changed(workflow, "run: test", "run: test\n        if: false"),
            changed(workflow, "  other-2:", "  'quality':"),
        ] {
            assert!(
                check_workflow_timeouts(&invalid, CRITICAL, RepositoryGateDispatch::Ci).is_err(),
                "{invalid}"
            );
        }
        let ci_bypass = changed(CI, "--run-local-suites", "replacement");
        assert!(check_ci_timeouts(&ci_bypass).is_err());
        let release_bypass = changed(
            RELEASE,
            "cargo build --locked --release --package cockpit-cli --bin ai-cockpit --target ${{ matrix.target }}",
            "replacement",
        );
        assert!(check_release_timeouts(&release_bypass).is_err());
    }

    #[test]
    fn mac_preparation_uses_semantic_steps_and_checks_their_own_deadlines() {
        assert_eq!(check_mac_suite_configuration(CI), Ok(()));
        let mac = changed(CI, "  macos-workspace:", "  'macos-workspace':");
        let mac = changed(
            &mac,
            "name: Verify Mac Unix socket scanner fixture",
            "name: Check socket scanner",
        );
        let mac = changed(
            &mac,
            "name: Precompile Mac workspace tests",
            "name: Prepare Mac test binaries",
        );
        let mac = changed(
            &mac,
            "name: Run exact Mac workspace suite",
            "name: Execute workspace suite",
        );
        let mac = changed(
            &mac,
            &format!("run: '{MAC_SUITE}'"),
            &format!("run: >-\n          {MAC_SUITE}"),
        );
        assert_eq!(check_mac_suite_configuration(&mac), Ok(()));
        let mac_start = pattern(CI, "\n  macos-workspace:\n");
        let mac_end = pattern(CI, "\n  v1-behavioral-oracle:\n");
        let (before, rest) = CI.split_once(mac_start.as_ref()).unwrap();
        let (mac, after) = rest.split_once(mac_end.as_ref()).unwrap();
        let temp_step = format!(
            "      - name: Use canonical Mac test temp\n        run: '{MAC_TEMP}'\n      - name: Fetch workspace dependencies for native Mac role\n        id: mac_summary_fetch\n        timeout-minutes: 5\n        run: '\"$RUNNER_TEMP/ci-workflow-tools\" mac-worker-fetch'\n"
        );
        let compile_step = format!(
            "      - name: Precompile Mac workspace tests\n        id: mac_summary_precompile\n        timeout-minutes: 15\n        env:\n          GIT_CONFIG_NOSYSTEM: \"1\"\n          GIT_CONFIG_GLOBAL: /dev/null\n        run: '{MAC_PRECOMPILE}'\n"
        );
        for (invalid, reason) in [
            (
                changed(mac, "timeout-minutes: 15\n", "timeout-minutes: 16\n"),
                "precompile timeout",
            ),
            (
                changed(mac, "timeout-minutes: 150", "timeout-minutes: 149"),
                "Mac job timeout",
            ),
            (
                changed(mac, "timeout-minutes: 105", "timeout-minutes: 106"),
                "workspace suite timeout",
            ),
            (
                changed(
                    mac,
                    "GIT_CONFIG_GLOBAL: /dev/null",
                    "GIT_CONFIG_GLOBAL: elsewhere",
                ),
                "configuration isolation",
            ),
            (
                changed(mac, "mac-serial-scanner", "wrong-scanner-command"),
                "Unix socket scanner",
            ),
            (
                changed(
                    mac,
                    &format!("run: '{MAC_CLEANUP}'"),
                    "run: 'other-cleanup'",
                ),
                "cleanup executable binding",
            ),
            (
                changed(
                    mac,
                    &format!("run: '{MAC_SUITE}'"),
                    &format!("run: '{MAC_SUITE}'\n        if: false"),
                ),
                "execution context",
            ),
            (
                changed(
                    mac,
                    &format!("run: '{MAC_PRECOMPILE}'"),
                    &format!("run: '{MAC_PRECOMPILE}'\n        continue-on-error: true"),
                ),
                "execution context",
            ),
            (
                changed(
                    mac,
                    &format!("{temp_step}{compile_step}"),
                    &format!("{compile_step}{temp_step}"),
                ),
                "Mac single runner preparation, receipt or cleanup order differs",
            ),
        ] {
            let invalid = format!("{before}{mac_start}{invalid}{mac_end}{after}");
            assert!(
                check_mac_suite_configuration(&invalid)
                    .unwrap_err()
                    .contains(reason),
                "{reason}"
            );
        }
    }
    #[test]
    fn mac_git_isolation_cannot_escape_to_checkout() {
        let overrides = changed(
            CI,
            "      CI_FAILURE_DIAGNOSTIC_SCOPE: macos-workspace",
            "      GIT_CONFIG_GLOBAL: /dev/null\n      CI_FAILURE_DIAGNOSTIC_SCOPE: macos-workspace",
        );
        let result = check_mac_suite_configuration(&overrides);
        assert!(result.unwrap_err().contains("must not reach checkout"));
        let missing = changed(
            CI,
            "name: Run exact Mac workspace suite\n        id: mac_summary_run\n        timeout-minutes: 105\n        env:\n          GIT_CONFIG_NOSYSTEM: \"1\"\n          GIT_CONFIG_GLOBAL: /dev/null",
            "name: Run exact Mac workspace suite\n        id: mac_summary_run\n        timeout-minutes: 105\n        env:\n          GIT_CONFIG_NOSYSTEM: \"1\"",
        );
        let result = check_mac_suite_configuration(&missing);
        assert!(result.unwrap_err().contains("must stay step-local"));
    }

    #[test]
    fn mac_shards_cannot_omit_roles_or_substitute_artifacts_or_cleanup() {
        assert!(check_mac_suite_configuration(CI).is_ok());
        for (from, to) in [
            ("id: mac_summary_run", "id: mac_wrong_run"),
            (
                "MAC_CLEANUP_STEP_OUTCOME: ${{ steps.mac_cleanup.outcome }}",
                "MAC_CLEANUP_STEP_OUTCOME: success",
            ),
            (
                "name: Run exact Mac workspace suite",
                "if: false\n        name: Run exact Mac workspace suite",
            ),
            ("id: mac_cleanup", "id: omitted_cleanup"),
        ] {
            assert!(
                check_mac_suite_configuration(&changed(CI, from, to)).is_err(),
                "{from}"
            );
        }
    }

    #[test]
    fn mac_test_workers_require_exact_pinned_components() {
        let workers_heading = pattern(CI, "  macos-workspace:\n");
        let cleanup_heading = pattern(CI, "  v1-behavioral-oracle:\n");
        let (prefix, suffix) = CI.split_once(workers_heading.as_ref()).unwrap();
        let (workers, suffix) = suffix.split_once(cleanup_heading.as_ref()).unwrap();
        let variant = |from, to| {
            let changed = changed(workers, from, to);
            format!("{prefix}{workers_heading}{changed}{cleanup_heading}{suffix}")
        };
        let components = "          components: rustfmt, clippy, llvm-tools-preview\n";
        for replacement in [
            "",
            "          components: rustfmt\n",
            "          components: clippy\n",
            "          components: rustfmt, clippy\n",
            "          components: rustfmt, llvm-tools-preview\n",
            "          components: clippy, llvm-tools-preview\n",
            "          components: rustfmt, rustfmt, llvm-tools-preview\n",
        ] {
            assert!(
                check_mac_suite_configuration(&variant(components, replacement))
                    .unwrap_err()
                    .contains("must install its exact pinned Rust components")
            );
        }
        let unconditional = "      - uses: dtolnay/rust-toolchain@";
        let conditional = "      - if: false\n        uses: dtolnay/rust-toolchain@";
        assert!(
            check_mac_suite_configuration(&variant(unconditional, conditional))
                .unwrap_err()
                .contains("must install its exact pinned Rust components")
        );
        assert!(
            check_mac_suite_configuration(&variant(
                components,
                "          components: 'llvm-tools-preview, clippy, rustfmt'\n",
            ))
            .is_ok()
        );
    }

    #[test]
    fn quoted_deadlines_are_not_integer_budgets() {
        let ci_job = changed(CI, "    timeout-minutes: 150", "    timeout-minutes: '150'");
        let mac_step = changed(
            CI,
            "name: Run exact Mac workspace suite\n        id: mac_summary_run\n        timeout-minutes: 105",
            "name: Run exact Mac workspace suite\n        id: mac_summary_run\n        timeout-minutes: '105'",
        );
        let release_step = changed(RELEASE, "timeout-minutes: 65", "timeout-minutes: \"65\"");
        assert!(check_ci_timeouts(&ci_job).is_err());
        assert!(check_ci_timeouts(&mac_step).is_err());
        assert!(check_mac_suite_configuration(&mac_step).is_err());
        assert!(check_release_timeouts(&release_step).is_err());
    }
}
