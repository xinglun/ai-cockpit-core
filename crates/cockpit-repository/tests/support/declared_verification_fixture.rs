use super::repository::{
    DeclaredVerificationPreflightInput, DeclaredVerificationPurpose,
    FrozenDeclaredVerificationPlan, LocalVerificationRequestSchedule, ObserverError,
    RepositoryVerificationPolicy, RepositoryVerificationRequest, RepositoryVerificationRun,
    VerificationCommandExecutionInput, VerificationCommandExecutionMode,
    check_declared_verification_preconditions, execute_verification_command,
    resolve_declared_verification_commands, resolve_verification_route,
    schedule_local_verification_request,
};
use cockpit_git::{GitRepository, RepositorySnapshot};
use cockpit_protocol::{RuntimeContext, TaskAuthorizationCaller, VerificationStage};
use std::path::Path;

fn fixture_snapshot(root: &Path) -> RepositorySnapshot {
    GitRepository::discover(root)
        .expect("discover fixture repository")
        .snapshot()
        .expect("capture fixture snapshot")
}

pub fn declared_base_revision(root: &Path, work_item_id: &str) -> Option<String> {
    resolve_verification_route(
        root,
        work_item_id,
        VerificationStage::Task,
        "local",
        &fixture_snapshot(root),
    )
    .expect("resolve fixture verification route")
    .base_revision
}

pub fn declared_verification_request(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> RepositoryVerificationRequest {
    let commands = resolve_declared_verification_commands(root, work_item_id, false)
        .expect("resolve declared fixture command")
        .commands;
    let [command] = commands.as_slice() else {
        panic!("fixture must declare exactly one verification command");
    };
    let base_revision = declared_base_revision(root, work_item_id);
    schedule_local_verification_request(
        command.clone(),
        0,
        LocalVerificationRequestSchedule {
            stage: Some(VerificationStage::Task),
            runtime_digest: &runtime.runtime_digest.to_string(),
            base_commit: base_revision.as_deref(),
            workers: 1,
            work_item_id: Some(work_item_id),
            timeout_seconds: None,
            policy: &RepositoryVerificationPolicy::NeverReuse,
        },
    )
}

pub fn freeze_declared_plan(
    root: &Path,
    inventory: &[RepositoryVerificationRequest],
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
) -> Result<FrozenDeclaredVerificationPlan, ObserverError> {
    check_declared_verification_preconditions(
        DeclaredVerificationPreflightInput {
            purpose: DeclaredVerificationPurpose::Execute,
            root,
            work_item_id: inventory
                .first()
                .and_then(|request| request.work_item_id.as_deref())
                .expect("declared fixture request names its Work Item"),
            runtime,
            snapshot: &fixture_snapshot(root),
            caller,
        },
        inventory,
    )
    .map_err(|refusal| refusal.error)?
    .freeze()
}

pub fn run_in_declared_plan<F>(
    root: &Path,
    frozen_plan: &FrozenDeclaredVerificationPlan,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    process_observer: F,
) -> Result<RepositoryVerificationRun, ObserverError>
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    execute_verification_command(VerificationCommandExecutionInput {
        root,
        request,
        runtime,
        caller,
        frozen_plan,
        mode: VerificationCommandExecutionMode::TaskAuthorized,
        process_observer,
    })
    .into_result()
}

pub fn run_declared_request<F>(
    root: &Path,
    request: &RepositoryVerificationRequest,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
    process_observer: F,
) -> Result<RepositoryVerificationRun, ObserverError>
where
    F: Fn(&str, u32, bool) -> Result<(), String> + Send + Sync + 'static,
{
    let frozen_plan = freeze_declared_plan(root, std::slice::from_ref(request), runtime, caller)?;
    run_in_declared_plan(
        root,
        &frozen_plan,
        request,
        runtime,
        caller,
        process_observer,
    )
}

pub fn run_declared_verification(
    root: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
    caller: Option<&TaskAuthorizationCaller>,
) -> RepositoryVerificationRun {
    let request = declared_verification_request(root, work_item_id, runtime);
    run_declared_request(root, &request, runtime, caller, |_, _, _| Ok(()))
        .expect("execute declared fixture command")
}
