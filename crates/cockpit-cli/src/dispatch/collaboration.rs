use super::*;

pub(super) fn collaboration_runtime(runtime: &RuntimeContext) -> RuntimeCapabilityBinding {
    RuntimeCapabilityBinding {
        schema_version: cockpit_protocol::COLLABORATION_SCHEMA_VERSION,
        runtime_version: runtime.runtime_version.clone(),
        runtime_digest: runtime.runtime_digest.clone(),
        capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
    }
}

pub(super) fn collaboration_store(
    repo: &Path,
    runtime: &RuntimeContext,
    write: bool,
) -> Result<cockpit_repository::CoordinationStore> {
    let git = GitRepository::discover(repo).context("discover repository topology")?;
    let binding = collaboration_runtime(runtime);
    let store = if write {
        cockpit_repository::CoordinationStore::open(&git, binding)
    } else {
        cockpit_repository::CoordinationStore::open_read_only(&git, binding)
    }
    .context("open candidate collaboration store")?;
    Ok(store)
}

pub(super) fn read_json_file<T: DeserializeOwned>(path: &Path, description: &str) -> Result<T> {
    serde_json::from_slice(&fs::read(path).with_context(|| format!("read {description}"))?)
        .with_context(|| format!("parse {description}"))
}

pub(super) fn coordination_output(
    store: &cockpit_repository::CoordinationStore,
    result: serde_json::Value,
) -> Result<()> {
    let response = cockpit_repository::coordination_mutation_response(store, result)
        .context("encode coordination mutation result")?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    Ok(())
}

pub(super) fn run_coordination_command(
    command: WorkItemCoordinationCommand,
    runtime: &RuntimeContext,
) -> Result<()> {
    match command {
        WorkItemCoordinationCommand::Inspect { repo } => {
            let store = collaboration_store(&repo, runtime, false)?;
            let projection = cockpit_repository::collaboration_projection(&store)
                .context("inspect collaboration projection")?;
            println!("{}", serde_json::to_string_pretty(&projection)?);
        }
        WorkItemCoordinationCommand::Register { repo, input } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let registration: WorktreeRegistration = read_json_file(&input, "registration")?;
            let result = store.register(registration).context("register Work Item")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::ReportImpact { repo, input } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let event: CoordinationEvent = read_json_file(&input, "impact event")?;
            let result = cockpit_repository::report_impact(&store, event)
                .context("report collaboration impact")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::PublishOutcome {
            repo,
            id,
            generation,
            outcome_id,
        } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let result = cockpit_repository::publish_outcome(&store, &id, generation, &outcome_id)
                .context("publish current Work Item outcome")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::RequestPause { repo, input } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let request: CoordinationRequest = read_json_file(&input, "coordination request")?;
            let result = cockpit_repository::request_safe_pause(&store, request)
                .context("request safe pause")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::PauseUnknownComposition { repo, id, attempt } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let result = cockpit_repository::pause_unknown_composition(&store, &id, &attempt)
                .context("pause Work Item and preserve the unknown composition result")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::TrackUnknownComposition { repo, id, attempt } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let result = cockpit_repository::track_unknown_composition(&store, &id, &attempt)
                .context("track unresolved composition without claiming a stop")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::Acknowledge {
            repo,
            request_id,
            state,
        } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let state: CoordinationRequestState =
                serde_json::from_value(serde_json::Value::String(state))
                    .context("parse coordination request state")?;
            let result = cockpit_repository::acknowledge_pause(&store, &request_id, state)
                .context("acknowledge safe pause")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::Resume {
            repo,
            id,
            generation,
        } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let result = cockpit_repository::resume_and_re_evaluate(&store, &id, generation)
                .context("resume and re-evaluate Work Item")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::Recover {
            repo,
            event_id,
            consumer_work_item_id,
            consumer_generation,
        } => {
            let store = collaboration_store(&repo, runtime, true)?;
            let result = cockpit_repository::recover_impact(
                &store,
                &event_id,
                &consumer_work_item_id,
                consumer_generation,
            )
            .context("consume recovered impact")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
        WorkItemCoordinationCommand::CheckEnvironmentDrift { repo, input } => {
            let request: cockpit_protocol::EnvironmentDriftRequest =
                read_json_file(&input, "environment drift request")?;
            let git = GitRepository::discover(&repo).context("discover repository topology")?;
            let store = cockpit_repository::CoordinationStore::open_read_only(
                &git,
                collaboration_runtime(runtime),
            )
            .context("open candidate environment drift store read-only")?;
            let pending = store
                .environment_drift_pending(&request)
                .context("check Runtime-observed environment drift")?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({"pending": pending}))?
            );
        }
        WorkItemCoordinationCommand::RecordEnvironmentDrift { repo, input } => {
            let request: cockpit_protocol::EnvironmentDriftRequest =
                read_json_file(&input, "environment drift request")?;
            let git = GitRepository::discover(&repo).context("discover repository topology")?;
            let store =
                cockpit_repository::CoordinationStore::open(&git, collaboration_runtime(runtime))
                    .context("open candidate environment drift store for writing")?;
            let result = store
                .record_environment_drift(&request)
                .context("persist Runtime-observed environment drift")?;
            coordination_output(&store, serde_json::to_value(result)?)?;
        }
    }
    Ok(())
}

pub(super) fn run_composition_command(
    repo: PathBuf,
    work_item_id: String,
    generation: u64,
    input_path: PathBuf,
    retry_attempt: Option<&str>,
    runtime: &RuntimeContext,
) -> Result<()> {
    let mut input: cockpit_verification::CompositionInput =
        read_json_file(&input_path, "composition input")?;
    let candidate = collaboration_runtime(runtime);
    if !input.binding.verifier.same_identity(&candidate) {
        anyhow::bail!(
            "unsupported_runtime_capability: composition verifier identity differs from current candidate"
        )
    }
    input.repository_root = repo.clone();
    let store = collaboration_store(&repo, runtime, true)?;
    let attempt = match cockpit_repository::run_admitted_composition_with_retry(
        &store,
        &work_item_id,
        generation,
        input,
        retry_attempt,
    ) {
        Ok(attempt) => attempt,
        Err(error) => {
            if let Some(response) =
                cockpit_repository::composition_scope_conflict_response(&error, &work_item_id)
            {
                println!("{}", serde_json::to_string_pretty(&response)?);
                anyhow::bail!(
                    "composition did not start: the occupying Work Item is identified in the structured report"
                );
            }
            if let Some(kind) =
                cockpit_cli::cross_wi_acceptance::refusal_diagnostic::RefusalKind::from_error(
                    &error,
                )
            {
                use std::io::Write as _;
                let _ = writeln!(std::io::stderr().lock(), "{}", kind.child_frame());
            }
            return Err(error).context("run admitted composition");
        }
    };
    let response =
        cockpit_repository::composition_mutation_response(&store, &attempt, &work_item_id)
            .context("encode composition invocation result")?;
    println!("{}", serde_json::to_string_pretty(&response)?);
    if cockpit_repository::composition_invocation_refused(&response) {
        anyhow::bail!(
            "composition refused before verifier execution; the audit attempt was returned above. Use work-item outcome --repo {:?} --id {} --json to inspect it. Do not repeat this invocation automatically.",
            repo,
            work_item_id
        );
    }
    Ok(())
}

#[cfg(test)]
pub(super) fn record_ordinary_cleanup_command(
    repo: &Path,
    work_item_id: &str,
    runtime: &RuntimeContext,
) -> Result<serde_json::Value> {
    let receipt =
        cockpit_repository::record_ordinary_cleanup_with_runtime(repo, work_item_id, runtime)
            .context("record ordinary cleanup")?;
    serde_json::to_value(receipt).context("encode ordinary cleanup receipt")
}

pub(super) const LOCAL_CLEANUP_DISCOVERY: &str = "__refresh-local-cleanup-discovery";

pub(super) fn schedule_local_cleanup_discovery(repo: &std::path::Path) {
    spawn_cleanup_worker(repo, None);
}

pub(super) fn schedule_prepared_cleanup(
    repo: &std::path::Path,
    current_work_item: &str,
    caller: Option<&cockpit_protocol::TaskAuthorizationCaller>,
) {
    let request = cockpit_protocol::CleanupWorkerRequest {
        current_work_item: current_work_item.to_owned(),
        caller: caller.cloned(),
    };
    let body = serde_json::to_vec(&request)
        .ok()
        .filter(|body| body.len() as u64 <= cockpit_protocol::CLEANUP_WORKER_REQUEST_LIMIT);
    spawn_cleanup_worker(repo, body);
}

fn spawn_cleanup_worker(repo: &std::path::Path, prepared: Option<Vec<u8>>) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let mut child = std::process::Command::new(exe);
    child
        .arg(LOCAL_CLEANUP_DISCOVERY)
        .arg(repo)
        .arg(if prepared.is_some() {
            "--observe-prepared"
        } else {
            "--observe"
        })
        .stdin(if prepared.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .env_clear();
    for key in ["PATH", "SystemRoot", "WINDIR", "TMPDIR", "TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(key) {
            child.env(key, value);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        child.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        child.creation_flags(0x08000000);
    }
    if prepared.is_some() {
        for key in [
            "HOME",
            "USERPROFILE",
            "GH_CONFIG_DIR",
            "GLAB_CONFIG_DIR",
            "SSH_AUTH_SOCK",
        ] {
            if let Some(value) = std::env::var_os(key) {
                child.env(key, value);
            }
        }
    }
    if let Ok(mut child) = child.spawn() {
        if let Some(body) = prepared {
            use std::io::Write;
            if let Some(mut input) = child.stdin.take() {
                let _ = input.write_all(&body);
            }
        }
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}
