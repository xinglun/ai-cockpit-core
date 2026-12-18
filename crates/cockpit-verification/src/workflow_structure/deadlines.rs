#[path = "deadlines/release_job_envelopes.rs"]
mod release_job_envelopes;

use super::{Node, parse, windows_native_checks::MAX_WINDOWS_NATIVE_SUITE_MINUTES};
use saphyr_parser::ScalarStyle;
use std::{borrow::Cow, collections::BTreeMap};

type Fields<'a> = BTreeMap<Cow<'a, str>, Node<'a>>;

const TIMEOUT: &str = "timeout-minutes";
const MAX_WORKFLOW_JOB_MINUTES: u16 = 90;
const MIN_CLEANUP_MINUTES: u16 = 10;
const WINDOWS_REPOSITORY_JOB: &str = "windows-runtime-suites";
const WINDOWS_REPOSITORY_COMMAND: &str = r#"& "$env:RUNNER_TEMP/windows-ci-build/debug/cockpit-windows-suite-aggregate.exe" --run-local-suites"#;
const MAC: &str = "macos-workspace";
const MAC_TEMP: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-temp"#;
const MAC_PRECOMPILE: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-precompile"#;
const MAC_SCANNER: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-serial-scanner"#;
const MAC_SUITE: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-run-local-roles"#;
const MAC_AUTHORITY: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-authority-plan"#;
const MAC_AGGREGATE: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-aggregate"#;
const MAC_UPLOAD: &str = "actions/upload-artifact@043fb46d1a93c77aae656e7c1c64a875d1fc6a0a";
const MAC_CLEANUP: &str = r#""$RUNNER_TEMP/ci-workflow-tools" mac-cleanup"#;
const MAC_JOB_MINUTES: u16 = 120;
const MAC_SUITE_MINUTES: u16 = 75;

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
            Self::Release => "dispatch-quality",
        }
    }

    const fn entry(self) -> &'static str {
        match self {
            Self::Ci => "__ci-quality-route",
            Self::Release => "__release-source-quality-preflight",
        }
    }

    fn matches(self, run: &str) -> bool {
        let run = run.trim_matches([' ', '\t', '\n']);
        !run.contains(['\n', '\r'])
            && run.split([' ', '\t']).filter(|word| !word.is_empty()).eq([
                "target/release/ai-cockpit",
                self.entry(),
                self.operation(),
            ])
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
        "cargo test --locked -p cockpit-repository --lib -- --skip lifecycle:: --skip contract_amendment:: --skip archived_reopen::"
    };
}

macro_rules! windows_repository_command_1 {
    () => {
        "cargo test --locked -p cockpit-repository --lib -- lifecycle:: contract_amendment:: archived_reopen::"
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
        limit: 45,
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
        command: StepCommand::Exact(WINDOWS_REPOSITORY_COMMAND),
        condition: None,
        label: "Windows same-runner native suite",
        limit: MAX_WINDOWS_NATIVE_SUITE_MINUTES,
    },
];

const RELEASE_DEADLINES: &[Deadline] = &[
    Deadline {
        job: RepositoryGateDispatch::Release.job(),
        command: StepCommand::Dispatch(RepositoryGateDispatch::Release),
        condition: None,
        label: "source quality dispatch",
        limit: 45,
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
        let maximum = match workflow_kind {
            RepositoryGateDispatch::Ci if name == MAC => MAC_JOB_MINUTES,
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
        let minutes = timeout(step).ok_or_else(invalid)?;
        if minutes > deadline.limit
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
    check_workflow_timeouts(workflow, CI_DEADLINES, RepositoryGateDispatch::Ci)
}

pub fn windows_native_suite_budget_seconds(workflow: &str) -> Result<u64, String> {
    check_ci_timeouts(workflow)?;
    let root = parse(workflow)?;
    let suite = jobs(&root)?
        .get(WINDOWS_REPOSITORY_JOB)
        .ok_or("Windows native budget requires the exact registered job")?
        .map()?;
    let (_, step) = exact_step(steps(suite)?, WINDOWS_REPOSITORY_COMMAND)?;
    timeout(step)
        .map(|minutes| u64::from(minutes) * 60)
        .ok_or_else(|| "Windows native budget requires the exact registered step timeout".into())
}

pub fn check_release_timeouts(workflow: &str) -> Result<(), String> {
    check_workflow_timeouts(workflow, RELEASE_DEADLINES, RepositoryGateDispatch::Release)?;
    check_preview_install_route(workflow)
}

fn check_preview_install_route(workflow: &str) -> Result<(), String> {
    const INSTALL: &str = r#"tools/${{ matrix.helper_binary }} verify-preview-native-install --target "${{ matrix.target }}""#;
    const SEALED: &str =
        r#"tools/${{ matrix.helper_binary }} verify-build-source --target "${{ matrix.target }}""#;
    const MODE: &str = "needs.release_input_preflight.outputs.plan_mode == 'source_only_preview'";
    const RECEIPT_NAME: &str =
        "ai-cockpit-preview-native-install-${{ matrix.target }}-${{ github.run_attempt }}";
    let root = parse(workflow)?;
    let jobs = jobs(&root)?;
    let build = jobs.get("build").ok_or("missing Release build matrix")?;
    let steps = steps(build.map()?)?;
    let (sealed_at, sealed) =
        exact_step(steps, SEALED).map_err(|_| "preview install requires sealed platform source")?;
    let (install_at, install) =
        exact_step(steps, INSTALL).map_err(|_| "missing exact native preview install step")?;
    let environment = install
        .get("env")
        .ok_or("preview install has no plan mode binding")?
        .map()?;
    if sealed_at >= install_at
        || sealed.contains_key("if")
        || sealed.contains_key("continue-on-error")
        || scalar(install, "id")? != Some("preview_native_install")
        || scalar(install, "if")? != Some(MODE)
        || install.contains_key("continue-on-error")
        || !timeout(install).is_some_and(|minutes| (1..=5).contains(&minutes))
        || scalar(environment, "PLAN_MODE")?
            != Some("${{ needs.release_input_preflight.outputs.plan_mode }}")
        || scalar(environment, "CARGO_NET_OFFLINE")? != Some("true")
    {
        return Err(
            "native preview install must run only after sealing, with a bounded preview plan"
                .into(),
        );
    }
    let mut found = 0;
    for (index, step) in steps.iter().enumerate() {
        let step = step.map()?;
        let Some(inputs) = step.get("with") else {
            continue;
        };
        let inputs = inputs.map()?;
        if scalar(inputs, "name")? != Some(RECEIPT_NAME) {
            continue;
        }
        found += 1;
        let condition = format!("{MODE} && steps.preview_native_install.outcome == 'success'");
        if index <= install_at
            || scalar(step, "if")? != Some(condition.as_str())
            || scalar(step, "uses")?
                != Some("actions/upload-artifact@043fb46d1a93c77aae656e7c1c64a875d1fc6a0a")
            || step.contains_key("continue-on-error")
            || scalar(inputs, "path")? != Some("${{ runner.temp }}/preview-native-install.json")
            || scalar(inputs, "if-no-files-found")? != Some("error")
        {
            return Err(
                "native preview upload must require a successful, distinct preview receipt".into(),
            );
        }
    }
    if found != 1 {
        return Err(
            "native preview requires exactly one distinct per-target receipt upload".into(),
        );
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
    Ok(())
}

pub const RELEASE_SOURCE_QUALITY_DISPATCH_ID: &str = "source_quality_gates";

#[derive(Clone, Copy)]
pub struct ReleaseSourceWorkspaceProfile;

impl ReleaseSourceWorkspaceProfile {
    pub const WORKERS: usize = 3;
    pub const WORKERS_ENV: &str = "WORKSPACE_TEST_WORKERS";
    pub const SCHEDULE: &str = "independent";
    pub const SCHEDULE_ENV: &str = "WORKSPACE_TEST_SCHEDULE";
    pub const CARGO_DEBUG: &str = "0";
    pub const CARGO_DEBUG_ENV: [&str; 2] = ["CARGO_PROFILE_DEV_DEBUG", "CARGO_PROFILE_TEST_DEBUG"];
}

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
    let environment = step.get("env").map(Node::map).transpose()?;
    use ReleaseSourceWorkspaceProfile as Profile;
    let workers = Profile::WORKERS.to_string();
    for (key, expected) in [
        (Profile::CARGO_DEBUG_ENV[0], Profile::CARGO_DEBUG),
        (Profile::CARGO_DEBUG_ENV[1], Profile::CARGO_DEBUG),
        (Profile::WORKERS_ENV, workers.as_str()),
        (Profile::SCHEDULE_ENV, Profile::SCHEDULE),
    ] {
        let display = if key == Profile::SCHEDULE_ENV {
            expected.to_owned()
        } else {
            format!("'{expected}'")
        };
        let actual = environment
            .map(|env| scalar(env, key))
            .transpose()?
            .flatten();
        if actual != Some(expected) {
            return Err(format!(
                "release source quality must configure {key}: {display} in the gate step exactly once"
            ));
        }
    }
    if ambiguous
        || !persist_index
            .zip(upload_index)
            .is_some_and(|(persist, upload)| dispatch_index < persist && persist < upload)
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
    use crate::workflow_structure::test_fixtures::{pattern, replace as changed};

    const CI: &str = include_str!("../../../../.github/workflows/ci.yml");
    const RELEASE: &str = include_str!("../../../../.github/workflows/release.yml");
    const CI_DISPATCH: &str = "target/release/ai-cockpit __ci-quality-route run-hosted-gates";
    const RELEASE_DISPATCH: &str =
        "target/release/ai-cockpit __release-source-quality-preflight dispatch-quality";

    #[test]
    fn windows_local_runner_reserves_preparation_and_receipt_time() {
        assert_eq!(check_ci_timeouts(CI), Ok(()));
        let partial_reserve = changed(CI, "    timeout-minutes: 85", "    timeout-minutes: 84");
        assert!(check_ci_timeouts(&partial_reserve).is_err());
    }

    #[test]
    fn windows_diagnostic_reads_the_real_suite_step_budget_not_mac_or_parent_job() {
        assert_eq!(windows_native_suite_budget_seconds(CI), Ok(75 * 60));
        let windows_step = "        id: windows_native_suites\n        timeout-minutes: 75";
        let adjusted = changed(
            CI,
            windows_step,
            "        id: windows_native_suites\n        timeout-minutes: 74",
        );
        assert_eq!(windows_native_suite_budget_seconds(&adjusted), Ok(74 * 60));
        let removed = changed(CI, windows_step, "        id: windows_native_suites");
        assert!(windows_native_suite_budget_seconds(&removed).is_err());
    }

    #[test]
    fn actual_ci_and_release_deadlines_accept_equivalent_yaml_layout_and_names() {
        assert_eq!(check_ci_timeouts(CI), Ok(()));
        assert_eq!(check_release_timeouts(RELEASE), Ok(()));
        let mac_over_budget = changed(CI, "    timeout-minutes: 120", "    timeout-minutes: 121");
        assert!(
            check_ci_timeouts(&mac_over_budget)
                .unwrap_err()
                .contains("macos-workspace")
        );
        let windows_over_budget = changed(CI, "    timeout-minutes: 85", "    timeout-minutes: 91");
        assert!(
            check_ci_timeouts(&windows_over_budget)
                .unwrap_err()
                .contains("windows-runtime-suites")
        );
        let release_over_budget = changed(RELEASE, "&& 145 || 85 }}", "&& 145 || 91 }}");
        assert!(
            check_release_timeouts(&release_over_budget)
                .unwrap_err()
                .contains("build")
        );
        let mac_insufficient_reserve =
            changed(CI, "    timeout-minutes: 120", "    timeout-minutes: 84");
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
            "name: Run source quality gates",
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
    fn native_preview_install_is_bounded_and_uploads_only_success() {
        assert_eq!(check_release_timeouts(RELEASE), Ok(()));
        for (from, to) in [
            ("id: preview_native_install", "id: different_install"),
            (
                "verify-preview-native-install --target",
                "run-smoke-archive --target",
            ),
            (" && steps.preview_native_install.outcome == 'success'", ""),
            (
                "${{ runner.temp }}/preview-native-install.json",
                "dist/release-manifest.json",
            ),
            (
                "ai-cockpit-preview-native-install-${{ matrix.target }}-${{ github.run_attempt }}",
                "candidate-receipt",
            ),
        ] {
            assert!(
                check_release_timeouts(&changed(RELEASE, from, to)).is_err(),
                "{from}"
            );
        }
    }

    #[test]
    fn dispatch_deadline_is_independent_of_equivalent_single_command_formatting() {
        for (workflow, dispatch, check) in [
            (CI, CI_DISPATCH, check_ci_timeouts as fn(&str) -> _),
            (RELEASE, RELEASE_DISPATCH, check_release_timeouts),
        ] {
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
    fn requires_job_and_step_limits_without_soft_failure() {
        const CRITICAL: &[Deadline] = &[Deadline {
            job: "quality",
            command: StepCommand::Exact("test"),
            condition: None,
            label: "test",
            limit: 45,
        }];
        let workflow = "jobs:\n  quality:\n    timeout-minutes: 75\n    steps:\n      - name: Run gates\n        timeout-minutes: 45\n        run: test\n  other-2:\n    timeout-minutes: 20\n";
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
            changed(workflow, "timeout-minutes: 75", "timeout-minutes: 360"),
            changed(workflow, "timeout-minutes: 75", "timeout-minutes: 54"),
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
                "timeout-minutes: 75",
                "timeout-minutes: 75\n    continue-on-error: true",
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
                changed(mac, "timeout-minutes: 15", "timeout-minutes: 16"),
                "precompile timeout",
            ),
            (
                changed(mac, "timeout-minutes: 120", "timeout-minutes: 119"),
                "Mac job timeout",
            ),
            (
                changed(mac, "timeout-minutes: 75", "timeout-minutes: 76"),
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
            "name: Run exact Mac workspace suite\n        id: mac_summary_run\n        timeout-minutes: 75\n        env:\n          GIT_CONFIG_NOSYSTEM: \"1\"\n          GIT_CONFIG_GLOBAL: /dev/null",
            "name: Run exact Mac workspace suite\n        id: mac_summary_run\n        timeout-minutes: 75\n        env:\n          GIT_CONFIG_NOSYSTEM: \"1\"",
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
        let ci_job = changed(CI, "    timeout-minutes: 120", "    timeout-minutes: '120'");
        let mac_step = changed(
            CI,
            "name: Run exact Mac workspace suite\n        id: mac_summary_run\n        timeout-minutes: 75",
            "name: Run exact Mac workspace suite\n        id: mac_summary_run\n        timeout-minutes: '75'",
        );
        let release_step = changed(RELEASE, "timeout-minutes: 65", "timeout-minutes: \"65\"");
        assert!(check_ci_timeouts(&ci_job).is_err());
        assert!(check_ci_timeouts(&mac_step).is_err());
        assert!(check_mac_suite_configuration(&mac_step).is_err());
        assert!(check_release_timeouts(&release_step).is_err());
    }
}
