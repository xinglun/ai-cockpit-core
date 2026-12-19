#[cfg(test)]
#[path = "scheduler_admission_tests.rs"]
mod scheduler_admission_tests;

use super::*;

#[cfg(target_os = "linux")]
use crate::workspace_trace::scheduler_admission::{Decision, SchedulerTrace};

#[path = "fresh_reuse_receipt_rule.rs"]
mod fresh_reuse_receipt_rule;

use fresh_reuse_receipt_rule::fresh_reuse_receipt_observation_admissible;

#[path = "full_budget_admission_rule.rs"]
mod full_budget_admission_rule;

use full_budget_admission_rule::full_budget_admission;

pub fn execute_bounded(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
) -> Result<VerificationReceipt, ExecutionError> {
    let now_epoch_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    execute_bounded_at(commands, max_workers, now_epoch_seconds)
}

pub fn execute_bounded_at(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
    now_epoch_seconds: i64,
) -> Result<VerificationReceipt, ExecutionError> {
    if max_workers == 0 {
        return Err(ExecutionError::InvalidWorkerCount);
    }
    let plan = plan_verification_commands(commands, now_epoch_seconds)?;
    execute_verification_plan_bounded_with_budget_at(
        plan,
        max_workers,
        max_workers,
        now_epoch_seconds,
    )
}

pub fn execute_bounded_with_process_observer<F>(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
    observer: F,
) -> Result<VerificationReceipt, ExecutionError>
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    if max_workers == 0 {
        return Err(ExecutionError::InvalidWorkerCount);
    }
    let now_epoch_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let plan = plan_verification_commands(commands, now_epoch_seconds)?;
    execute_verification_plan_bounded_with_observer_at(
        plan,
        max_workers,
        max_workers,
        now_epoch_seconds,
        Some(Arc::new(observer)),
        None,
        None,
    )
}

pub type ProcessAdmissionCheck =
    Arc<dyn Fn(&str, &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> + Send + Sync>;

pub type ProcessStartGate = Arc<
    dyn Fn(&str, &mut dyn FnMut() -> Result<Child, String>) -> Result<Child, String> + Send + Sync,
>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SupervisorCleanupContext {
    pub(super) repository_root: PathBuf,
    pub(super) work_item_id: String,
    pub(super) execution_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TaskOutputCaptureConfig {
    pub(super) directory: PathBuf,
    pub(super) max_total_bytes: u64,
    pub(super) max_bytes_per_command: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SupervisorTaskOutputCapture {
    pub(super) directory: PathBuf,
    pub(super) max_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerificationSupervisorLaunch {
    pub(super) executable: PathBuf,
    pub(super) arguments: Vec<String>,
    pub(super) cleanup_context: Option<SupervisorCleanupContext>,
    pub(super) task_output_capture: Option<TaskOutputCaptureConfig>,
    pub(super) owner_deadline: Option<Instant>,
    order_full_budget_reservations: bool,
    #[cfg(target_os = "linux")]
    pub(super) workspace_trace: Option<crate::workspace_trace::WorkspaceTrace>,
    #[cfg(target_os = "linux")]
    pub(super) workspace_worker_slot: Option<(usize, u16)>,
    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    pub(super) extra_environment: Vec<(std::ffi::OsString, std::ffi::OsString)>,
}

impl VerificationSupervisorLaunch {
    pub fn new(executable: impl Into<PathBuf>, arguments: Vec<String>) -> Self {
        Self {
            executable: executable.into(),
            arguments,
            cleanup_context: None,
            task_output_capture: None,
            owner_deadline: None,
            order_full_budget_reservations: false,
            #[cfg(target_os = "linux")]
            workspace_trace: None,
            #[cfg(target_os = "linux")]
            workspace_worker_slot: None,
            #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
            extra_environment: Vec::new(),
        }
    }

    pub fn for_current_executable(arguments: Vec<String>) -> std::io::Result<Self> {
        #[cfg(target_os = "linux")]
        let executable = PathBuf::from("/proc/self/exe");
        #[cfg(not(target_os = "linux"))]
        let executable = std::env::current_exe()?;
        Ok(Self::new(executable, arguments))
    }

    #[cfg(unix)]
    pub fn with_owner_deadline(mut self, deadline: Instant) -> Self {
        self.owner_deadline = Some(deadline);
        self
    }

    pub fn with_ordered_full_budget_reservations(mut self) -> Self {
        self.order_full_budget_reservations = true;
        self
    }

    #[cfg(target_os = "linux")]
    pub fn with_workspace_trace(mut self, trace: crate::workspace_trace::WorkspaceTrace) -> Self {
        self.workspace_trace = Some(trace);
        self
    }

    pub fn with_process_cleanup_context(
        mut self,
        repository_root: PathBuf,
        work_item_id: String,
        execution_id: String,
    ) -> Self {
        self.cleanup_context = Some(SupervisorCleanupContext {
            repository_root,
            work_item_id,
            execution_id,
        });
        self
    }

    pub fn with_task_output_capture(
        mut self,
        directory: impl Into<PathBuf>,
        max_total_bytes: u64,
    ) -> Self {
        self.task_output_capture = Some(TaskOutputCaptureConfig {
            directory: directory.into(),
            max_total_bytes,
            max_bytes_per_command: None,
        });
        self
    }

    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    pub(super) fn test_harness(executable: impl Into<PathBuf>, arguments: Vec<String>) -> Self {
        let mut launch = Self::new(executable, arguments);
        launch
            .extra_environment
            .push(("AI_COCKPIT_VERIFICATION_SUPERVISOR_TEST".into(), "1".into()));
        launch
    }

    #[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
    pub(super) fn with_test_environment(
        mut self,
        key: &str,
        value: impl Into<std::ffi::OsString>,
    ) -> Self {
        self.extra_environment.push((key.into(), value.into()));
        self
    }
}

pub fn execute_bounded_with_process_observer_and_start_gate<O>(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
    observer: O,
    start_gate: ProcessStartGate,
) -> Result<VerificationReceipt, ExecutionError>
where
    O: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    if max_workers == 0 {
        return Err(ExecutionError::InvalidWorkerCount);
    }
    let now_epoch_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let plan = plan_verification_commands(commands, now_epoch_seconds)?;
    execute_verification_plan_bounded_with_observer_at(
        plan,
        max_workers,
        max_workers,
        now_epoch_seconds,
        Some(Arc::new(observer)),
        Some(start_gate),
        None,
    )
}

pub fn execute_bounded_with_process_observer_and_start_gate_supervised<O>(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
    observer: O,
    start_gate: ProcessStartGate,
    supervisor: VerificationSupervisorLaunch,
) -> Result<VerificationReceipt, ExecutionError>
where
    O: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    if max_workers == 0 {
        return Err(ExecutionError::InvalidWorkerCount);
    }
    let now_epoch_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    let plan = plan_verification_commands(commands, now_epoch_seconds)?;
    execute_verification_plan_bounded_with_observer_at(
        plan,
        max_workers,
        max_workers,
        now_epoch_seconds,
        Some(Arc::new(observer)),
        Some(start_gate),
        Some(supervisor),
    )
}

pub fn execute_bounded_with_resource_budget(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
    max_resource_units: usize,
) -> Result<VerificationReceipt, ExecutionError> {
    let now_epoch_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    execute_bounded_with_resource_budget_at(
        commands,
        max_workers,
        max_resource_units,
        now_epoch_seconds,
    )
}

pub fn execute_bounded_with_resource_budget_at(
    commands: Vec<VerificationCommand>,
    max_workers: usize,
    max_resource_units: usize,
    now_epoch_seconds: i64,
) -> Result<VerificationReceipt, ExecutionError> {
    if max_workers == 0 {
        return Err(ExecutionError::InvalidWorkerCount);
    }
    if max_resource_units == 0 {
        return Err(ExecutionError::InvalidResourceBudget);
    }
    for command in &commands {
        if command.resource_weight == 0 {
            return Err(ExecutionError::CommandExceedsResourceBudget(
                command.id.clone(),
            ));
        }
        if command.resource_weight > max_resource_units {
            return Err(ExecutionError::CommandExceedsResourceBudget(
                command.id.clone(),
            ));
        }
    }
    let plan = plan_verification_commands(commands, now_epoch_seconds)?;
    execute_verification_plan_bounded_with_budget_at(
        plan,
        max_workers,
        max_resource_units,
        now_epoch_seconds,
    )
}

pub fn execute_verification_plan_bounded(
    plan: VerificationExecutionPlan,
    max_workers: usize,
) -> Result<VerificationReceipt, ExecutionError> {
    let now_epoch_seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0);
    execute_verification_plan_bounded_with_budget_at(
        plan,
        max_workers,
        max_workers,
        now_epoch_seconds,
    )
}

pub(super) fn execute_verification_plan_bounded_with_budget_at(
    plan: VerificationExecutionPlan,
    max_workers: usize,
    max_resource_units: usize,
    now_epoch_seconds: i64,
) -> Result<VerificationReceipt, ExecutionError> {
    execute_verification_plan_bounded_with_observer_at(
        plan,
        max_workers,
        max_resource_units,
        now_epoch_seconds,
        None,
        None,
        None,
    )
}

pub(super) type ProcessObserver = Arc<dyn Fn(&str, u32, bool) -> Result<(), String> + Send + Sync>;

pub(super) fn execute_verification_plan_bounded_with_observer_at(
    plan: VerificationExecutionPlan,
    max_workers: usize,
    max_resource_units: usize,
    now_epoch_seconds: i64,
    process_observer: Option<ProcessObserver>,
    process_start_gate: Option<ProcessStartGate>,
    process_supervisor: Option<VerificationSupervisorLaunch>,
) -> Result<VerificationReceipt, ExecutionError> {
    if max_workers == 0 {
        return Err(ExecutionError::InvalidWorkerCount);
    }
    if max_resource_units == 0 {
        return Err(ExecutionError::InvalidResourceBudget);
    }
    let started = Instant::now();
    let planning_elapsed_ms = plan.planning_elapsed_ms;
    let planned_count = plan.commands.len();
    let result_plan = plan.commands.clone();
    let mut process_supervisor = process_supervisor;
    if let Some(capture) = process_supervisor
        .as_mut()
        .and_then(|supervisor| supervisor.task_output_capture.as_mut())
    {
        if capture.max_total_bytes == 0 || capture.max_total_bytes > MAX_TASK_OUTPUT_CAPTURE_BYTES {
            return Err(ExecutionError::InvalidTaskOutputCaptureBudget);
        }
        if result_plan
            .iter()
            .any(|entry| entry.action == PlannedAction::Reuse)
        {
            return Err(ExecutionError::TaskOutputCaptureCannotReuse);
        }
        let executing_count = result_plan
            .iter()
            .filter(|entry| entry.action == PlannedAction::Execute)
            .count();
        if executing_count > 0 {
            let per_command = capture.max_total_bytes / executing_count as u64;
            if per_command == 0 {
                return Err(ExecutionError::InvalidTaskOutputCaptureBudget);
            }
            capture.max_bytes_per_command = Some(per_command);
        }
    }
    for entry in &result_plan {
        validate_timeout_seconds(entry.command.timeout_seconds, &entry.command.id)?;
    }
    let timeout_seconds = common_timeout_seconds(&result_plan);
    let nodes_reused = plan
        .commands
        .iter()
        .filter(|entry| entry.action == PlannedAction::Reuse)
        .count();
    let rerun_stale = plan
        .commands
        .iter()
        .filter(|entry| {
            entry.action == PlannedAction::Execute && entry.state == PlannedState::Stale
        })
        .count();
    let rerun_unknown = plan
        .commands
        .iter()
        .filter(|entry| {
            entry.action == PlannedAction::Execute && entry.state == PlannedState::Unknown
        })
        .count();
    let protected_nodes_skipped = plan
        .commands
        .iter()
        .filter(|entry| entry.command.is_protected() && entry.action == PlannedAction::Reuse)
        .count();

    let commands = plan
        .commands
        .into_iter()
        .filter_map(|entry| (entry.action == PlannedAction::Execute).then_some(entry.command))
        .collect::<Vec<_>>();
    for command in &commands {
        if command.resource_weight == 0 || command.resource_weight > max_resource_units {
            return Err(ExecutionError::CommandExceedsResourceBudget(
                command.id.clone(),
            ));
        }
    }
    let has_execution = !commands.is_empty();
    let worker_count = max_workers.min(commands.len().max(1));
    let mut state = SchedulerState::new(commands, max_resource_units);
    state.order_full_budget_reservations = process_supervisor
        .as_ref()
        .is_some_and(|launch| launch.order_full_budget_reservations);
    #[cfg(target_os = "linux")]
    let workspace_trace = process_supervisor
        .as_ref()
        .and_then(|launch| launch.workspace_trace.as_ref());
    #[cfg(target_os = "linux")]
    if let (Some(trace), Some(launch)) = (workspace_trace, process_supervisor.as_ref()) {
        state.admission_trace =
            SchedulerTrace::new(max_resource_units, trace.started(), launch.owner_deadline);
    }
    let scheduler = Arc::new((Mutex::new(state), Condvar::new()));
    let mut workers = Vec::with_capacity(worker_count);
    for worker_id in 0..worker_count {
        let scheduler = Arc::clone(&scheduler);
        let process_observer = process_observer.clone();
        let process_start_gate = process_start_gate.clone();
        let process_supervisor = process_supervisor.clone();
        workers.push(std::thread::spawn(move || -> Result<(), ExecutionError> {
            #[cfg(target_os = "linux")]
            let mut diagnostic_ordinal = 0u16;
            loop {
                let command = {
                    let (lock, ready) = &*scheduler;
                    let mut state = lock.lock().map_err(|_| ExecutionError::WorkerPoisoned)?;
                    loop {
                        if let Some(command) = state.take_ready_for_worker(worker_id) {
                            break Some(command);
                        }
                        if state.completed == state.total {
                            break None;
                        }
                        state = ready
                            .wait(state)
                            .map_err(|_| ExecutionError::WorkerPoisoned)?;
                    }
                };
                let Some(command) = command else {
                    return Ok(());
                };
                #[cfg(target_os = "linux")]
                let trace = process_supervisor
                    .as_ref()
                    .and_then(|s| s.workspace_trace.as_ref());
                #[cfg(target_os = "linux")]
                if let Some(trace) = trace {
                    trace.observe(
                        &command.id,
                        crate::workspace_trace::Phase::Dispatch,
                        crate::workspace_trace::Status::Enter,
                    );
                }
                #[cfg(target_os = "linux")]
                let mut diagnostic_supervisor;
                #[cfg(target_os = "linux")]
                let process_supervisor = if trace.is_some() {
                    diagnostic_supervisor = process_supervisor.clone();
                    if let Some(s) = &mut diagnostic_supervisor {
                        s.workspace_worker_slot = Some((worker_id, diagnostic_ordinal));
                        diagnostic_ordinal = diagnostic_ordinal.saturating_add(1);
                    }
                    &diagnostic_supervisor
                } else {
                    &process_supervisor
                };
                let run = || {
                    execute_captured_with_supervisor(
                        &command,
                        process_observer.as_ref(),
                        process_start_gate.as_ref(),
                        process_supervisor.as_ref(),
                    )
                };
                let outcome = run();
                #[cfg(target_os = "linux")]
                let trace_outcome = if outcome.timed_out {
                    crate::workspace_trace::Status::TimedOut
                } else if outcome.passed {
                    crate::workspace_trace::Status::Ok
                } else {
                    crate::workspace_trace::Status::ChildFailed
                };
                let (lock, ready) = &*scheduler;
                let mut state = lock.lock().map_err(|_| ExecutionError::WorkerPoisoned)?;
                state.complete(
                    &command.id,
                    command.is_protected(),
                    command.resource_weight,
                    outcome,
                );
                ready.notify_all();
                drop(state);
                #[cfg(target_os = "linux")]
                if let Some(trace) = trace {
                    trace.observe(
                        &command.id,
                        crate::workspace_trace::Phase::Dispatch,
                        trace_outcome,
                    );
                }
            }
        }));
    }
    for worker in workers {
        worker
            .join()
            .map_err(|_| ExecutionError::WorkerPoisoned)??;
    }
    #[cfg(target_os = "linux")]
    if let Some(trace) = workspace_trace {
        let admission = scheduler
            .0
            .lock()
            .ok()
            .and_then(|mut state| state.admission_trace.take());
        if let Some(admission) = admission {
            let _ = crate::workspace_trace::scheduler_admission::publish(trace, admission);
        }
    }
    let metrics = scheduler
        .0
        .lock()
        .map_err(|_| ExecutionError::WorkerPoisoned)?
        .metrics
        .clone();
    let execution_elapsed_ms = if !has_execution {
        0
    } else {
        started.elapsed().as_millis()
    };
    let mut results = Vec::with_capacity(result_plan.len());
    let mut execution_records = Vec::new();
    let mut receipt_candidates = Vec::new();
    for entry in result_plan {
        let reused = entry.action == PlannedAction::Reuse;
        let outcome = metrics.outcomes.get(&entry.command.id);
        if !reused && let Some(outcome) = outcome {
            execution_records.push(VerificationExecutionRecord {
                node_id: entry.command.id.clone(),
                command_digest: entry.command.command_digest(),
                timeout_seconds: outcome.timeout_seconds,
                deadline_ms: outcome.deadline_ms,
                spawned: outcome.spawned,
                passed: outcome.passed,
                command_result: (cfg!(target_os = "macos") || outcome.cleanup_uncertain.is_some())
                    .then(|| observed_command_result(outcome)),
                unmanaged_descendants_unproved: cfg!(target_os = "macos") && outcome.spawned,
                cleanup_uncertainty: outcome.cleanup_uncertain.clone(),
                exit_code: outcome.exit_code,
                termination_signal: outcome.termination_signal,
                stdout_hex: encode_hex(&outcome.stdout),
                stderr_hex: encode_hex(&outcome.stderr),
                stdout_truncated: outcome.stdout_truncated,
                stderr_truncated: outcome.stderr_truncated,
                timed_out: outcome.timed_out,
                elapsed_ms: outcome.elapsed_ms,
                task_output_capture: outcome.task_output_capture.clone(),
            });
        }
        let mut receipt_id = reused.then_some(entry.receipt_id).flatten();
        if fresh_reuse_receipt_observation_admissible!(
            reused,
            entry.command.reuse_policy == VerificationReusePolicy::Reusable,
            cfg!(target_os = "macos"),
            outcome.is_some_and(|outcome| outcome.passed && !outcome.output_truncated)
        ) && let (Some(candidate), Some(output_digest)) = (
            entry.command.reuse_candidate.as_ref(),
            outcome.and_then(|outcome| outcome.output_digest.as_deref()),
        ) {
            let mut context = candidate.current_context.clone();
            context.command_digest = entry.command.command_digest();
            if let Ok(receipt) = ReusableReceipt::new(
                &entry.command.id,
                true,
                context,
                output_digest,
                now_epoch_seconds,
                now_epoch_seconds.saturating_add(REUSABLE_RECEIPT_TTL_SECONDS),
            ) {
                receipt_id = Some(receipt.receipt_id.clone());
                receipt_candidates.push(receipt);
            }
        }
        results.push(VerificationResult {
            node_id: entry.command.id.clone(),
            passed: reused || outcome.is_some_and(|outcome| outcome.passed),
            reused,
            protected: entry.command.is_protected(),
            action: entry.action,
            state: entry.state,
            reason: entry.reason.code().into(),
            receipt_id,
            output_digest: outcome.and_then(|outcome| outcome.output_digest.clone()),
            output_truncated: outcome.is_some_and(|outcome| outcome.output_truncated),
            timed_out: outcome.is_some_and(|outcome| outcome.timed_out),
            satisfied_by: entry.satisfied_by,
        });
    }
    execution_records.sort_by(|left, right| left.node_id.cmp(&right.node_id));
    Ok(VerificationReceipt {
        work_item_id: None,
        repository_id: None,
        runtime_version: None,
        runtime_digest: None,
        timeout_seconds,
        results,
        execution_records,
        receipt_candidates,
        nodes_planned: planned_count,
        nodes_executed: metrics.nodes_executed,
        nodes_reused,
        rerun_stale,
        rerun_unknown,
        protected_nodes_executed: metrics.protected_nodes_executed,
        protected_nodes_skipped,
        planning_elapsed_ms,
        execution_elapsed_ms,
        processes_spawned: metrics.processes_spawned,
        max_concurrent_processes: metrics.max_concurrent_processes,
        process_spawn_failures: metrics.process_spawn_failures,
        git_calls: 0,
        files_read: 0,
        files_hashed: 0,
        elapsed_ms: planning_elapsed_ms.saturating_add(execution_elapsed_ms),
        passed: metrics.passed && protected_nodes_skipped == 0,
        plan_receipt: None,
        cost_observation: None,
    })
}

pub(super) struct SchedulerState {
    pub(super) ready: VecDeque<String>,
    pub(super) commands: BTreeMap<String, VerificationCommand>,
    pub(super) remaining_dependencies: BTreeMap<String, usize>,
    pub(super) dependents: BTreeMap<String, Vec<String>>,
    pub(super) blocked: BTreeSet<String>,
    pub(super) completed: usize,
    pub(super) total: usize,
    pub(super) resource_budget: usize,
    pub(super) reserved_resources: usize,
    order_full_budget_reservations: bool,
    pub(super) cleanup_uncertain: bool,
    #[cfg(target_os = "linux")]
    pub(super) admission_trace: Option<SchedulerTrace>,
    pub(super) metrics: RuntimeMetrics,
}

impl SchedulerState {
    pub(super) fn new(commands: Vec<VerificationCommand>, resource_budget: usize) -> Self {
        let executed_ids = commands
            .iter()
            .map(|command| command.id.clone())
            .collect::<BTreeSet<_>>();
        let mut by_id = BTreeMap::new();
        let mut remaining_dependencies = BTreeMap::new();
        let mut dependents: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for command in commands {
            let execution_dependencies = command
                .dependencies
                .iter()
                .filter(|dependency| executed_ids.contains(*dependency))
                .cloned()
                .collect::<Vec<_>>();
            remaining_dependencies.insert(command.id.clone(), execution_dependencies.len());
            for dependency in execution_dependencies {
                dependents
                    .entry(dependency)
                    .or_default()
                    .push(command.id.clone());
            }
            by_id.insert(command.id.clone(), command);
        }
        let ready = remaining_dependencies
            .iter()
            .filter_map(|(id, count)| (*count == 0).then_some(id.clone()))
            .collect::<VecDeque<_>>();
        let total = by_id.len();
        Self {
            ready,
            commands: by_id,
            remaining_dependencies,
            dependents,
            blocked: BTreeSet::new(),
            completed: 0,
            total,
            resource_budget,
            reserved_resources: 0,
            order_full_budget_reservations: false,
            cleanup_uncertain: false,
            #[cfg(target_os = "linux")]
            admission_trace: None,
            metrics: RuntimeMetrics::new(),
        }
    }

    #[cfg(test)]
    pub(super) fn take_ready(&mut self) -> Option<VerificationCommand> {
        self.take_ready_for_worker(0)
    }

    pub(super) fn take_ready_for_worker(&mut self, worker: usize) -> Option<VerificationCommand> {
        #[cfg(not(target_os = "linux"))]
        let _ = worker;
        if self.cleanup_uncertain {
            #[cfg(target_os = "linux")]
            if let Some(trace) = &mut self.admission_trace {
                trace.record(
                    worker,
                    Decision::CleanupUncertain,
                    self.reserved_resources,
                    None,
                );
            }
            return None;
        }
        let available = self.resource_budget.saturating_sub(self.reserved_resources);
        let mut position = None;
        #[cfg(target_os = "linux")]
        let mut first_blocked = None;
        for (index, id) in self.ready.iter().enumerate() {
            let Some(command) = self.commands.get(id) else {
                continue;
            };
            let (reserve, drain) = full_budget_admission!(
                self.order_full_budget_reservations,
                command.resource_weight,
                available,
                self.resource_budget
            );
            if reserve {
                position = Some(index);
                break;
            }
            if drain {
                #[cfg(target_os = "linux")]
                if let Some(trace) = &mut self.admission_trace {
                    trace.record(
                        worker,
                        Decision::OrderedDrain,
                        self.reserved_resources,
                        Some((id, command.resource_weight)),
                    );
                }
                return None;
            }
            #[cfg(target_os = "linux")]
            if self.admission_trace.is_some() {
                first_blocked = first_blocked.or(Some((id.as_str(), command.resource_weight)));
            }
        }
        let Some(position) = position else {
            #[cfg(target_os = "linux")]
            if let Some(trace) = &mut self.admission_trace {
                let decision = if first_blocked.is_some() {
                    Decision::ResourceBlocked
                } else {
                    Decision::NoReady
                };
                trace.record(worker, decision, self.reserved_resources, first_blocked);
            }
            return None;
        };
        let id = self.ready.remove(position)?;
        let command = self.commands.remove(&id)?;
        self.reserved_resources = self
            .reserved_resources
            .saturating_add(command.resource_weight);
        self.metrics.active_processes = self.metrics.active_processes.saturating_add(1);
        self.metrics.max_concurrent_processes = self
            .metrics
            .max_concurrent_processes
            .max(self.metrics.active_processes);
        #[cfg(target_os = "linux")]
        if let Some(trace) = &mut self.admission_trace {
            trace.record(
                worker,
                Decision::Admitted,
                self.reserved_resources,
                Some((&command.id, command.resource_weight)),
            );
        }
        Some(command)
    }

    pub(super) fn complete(
        &mut self,
        id: &str,
        protected: bool,
        resource_weight: usize,
        outcome: ExecutionOutcome,
    ) {
        self.completed += 1;
        self.reserved_resources = self.reserved_resources.saturating_sub(resource_weight);
        self.metrics.active_processes = self.metrics.active_processes.saturating_sub(1);
        self.metrics.nodes_executed += 1;
        if outcome.spawned {
            self.metrics.processes_spawned += 1;
        } else {
            self.metrics.process_spawn_failures += 1;
        }
        if protected && outcome.spawned {
            self.metrics.protected_nodes_executed += 1;
        }
        let cleanup_uncertain = outcome.cleanup_uncertain.is_some();
        if !outcome.passed {
            self.metrics.passed = false;
        }
        let passed = outcome.passed;
        self.metrics.outcomes.insert(id.into(), outcome);
        if cleanup_uncertain {
            self.cleanup_uncertain = true;
            let pending = self.commands.keys().cloned().collect::<Vec<_>>();
            self.completed = self.completed.saturating_add(pending.len());
            self.blocked.extend(pending);
            self.commands.clear();
            self.remaining_dependencies.clear();
            self.ready.clear();
            return;
        }
        if self.cleanup_uncertain {
            return;
        }
        let dependents = self.dependents.get(id).cloned().unwrap_or_default();
        if passed {
            for dependent in dependents {
                if self.blocked.contains(&dependent) {
                    continue;
                }
                let remaining = self
                    .remaining_dependencies
                    .get_mut(&dependent)
                    .expect("planned dependent exists");
                *remaining -= 1;
                if *remaining == 0 {
                    self.ready.push_back(dependent);
                }
            }
        } else {
            for dependent in dependents {
                self.block(dependent);
            }
        }
    }

    fn block(&mut self, id: String) {
        if !self.blocked.insert(id.clone()) {
            return;
        }
        self.ready.retain(|ready_id| ready_id != &id);
        self.commands.remove(&id);
        self.remaining_dependencies.remove(&id);
        self.completed += 1;
        let dependents = self.dependents.get(&id).cloned().unwrap_or_default();
        for dependent in dependents {
            self.block(dependent);
        }
    }
}

#[derive(Clone)]
pub(super) struct RuntimeMetrics {
    pub(super) active_processes: usize,
    pub(super) max_concurrent_processes: usize,
    pub(super) nodes_executed: usize,
    pub(super) processes_spawned: usize,
    pub(super) process_spawn_failures: usize,
    pub(super) protected_nodes_executed: usize,
    pub(super) passed: bool,
    pub(super) outcomes: BTreeMap<String, ExecutionOutcome>,
}

impl RuntimeMetrics {
    pub(super) fn new() -> Self {
        Self {
            active_processes: 0,
            max_concurrent_processes: 0,
            nodes_executed: 0,
            processes_spawned: 0,
            process_spawn_failures: 0,
            protected_nodes_executed: 0,
            passed: true,
            outcomes: BTreeMap::new(),
        }
    }
}
