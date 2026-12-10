use super::*;

pub fn new_composition_run_nonce() -> String {
    let sequence = NEXT_COMPOSITION_PARENT_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    Digest::sha256_bytes(
        format!("{}:{}:{sequence}", std::process::id(), now_unix_nanos()).as_bytes(),
    )
    .to_string()
}

pub fn new_supervised_composition_attempt_id(input: &CompositionInput, run_nonce: &str) -> String {
    let identity = serde_json::to_vec(&(&input.binding, &input.identity, run_nonce))
        .expect("composition attempt identity always serializes to JSON");
    format!("composition-{}", Digest::sha256_bytes(&identity))
}

pub(super) fn persist_owner_interruption(
    state_dir: &Path,
    attempt: &mut CompositionAttempt,
    signal: i32,
) -> Result<(), CompositionError> {
    attempt.owner_termination_signal = Some(signal);
    attempt.passed = false;
    attempt.failure = Some(format!("composition_interrupted:owner_signal={signal}"));
    persist_attempt(state_dir, attempt)
}

pub(super) fn reconciliation_trace(message: &str) {
    if std::env::var("AI_COCKPIT_COMPOSITION_RECONCILE_TRACE").as_deref() == Ok("1") {
        eprintln!("composition_reconcile_trace {message}");
    }
}

pub(super) fn reconciliation_error_category(error: &str) -> &'static str {
    let error = error
        .strip_prefix("verifier_process_state_unknown:")
        .unwrap_or(error);
    if let Some(rest) = error.strip_prefix("cannot inspect process pid=") {
        let top_level = rest
            .split_once(" identity_before=")
            .map_or(rest, |(top_level, _)| top_level);
        let error_kind = top_level
            .split_whitespace()
            .find_map(|field| field.strip_prefix("error_kind="));
        return if error_kind == Some("PermissionDenied") {
            "permission_denied"
        } else {
            "proc_observation_error"
        };
    }
    if error.contains("error_kind=PermissionDenied")
        || error.contains("Permission denied")
        || error.starts_with("cannot inspect process ")
    {
        "permission_denied"
    } else if error.contains("digest changed") || error.contains("attempt changed") {
        "attempt_changed"
    } else if error.contains("cannot parse current composition attempt") {
        "attempt_parse_error"
    } else if error.contains("time budget") || error.contains("deadline") {
        "deadline"
    } else if error.contains("entry budget") {
        "entry_budget"
    } else if error.contains("directory race") {
        "directory_race"
    } else if error.contains("cannot enumerate proc root") {
        "proc_enumeration_error"
    } else if error.contains("could not read") {
        "stat_read_error"
    } else if error.contains("could not parse") {
        "stat_parse_error"
    } else if error.contains("disappeared") {
        "stat_disappeared"
    } else if error.contains("inconsistent") {
        "identity_inconsistent"
    } else {
        "other"
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(super) static LINUX_PROCESS_OBSERVATION_TEST_LOCK: std::sync::Mutex<()> =
    std::sync::Mutex::new(());

pub(super) fn reconciliation_known_observer_error(error: &str) -> String {
    let error = error
        .strip_prefix("verifier_process_state_unknown:")
        .unwrap_or(error);
    if let Some(rest) = error.strip_prefix("cannot inspect process pid=") {
        let Some((process_id, fields)) = rest.split_once(' ') else {
            return "opaque".into();
        };
        let field = |name: &str| {
            fields
                .split_whitespace()
                .find_map(|part| part.strip_prefix(name))
        };
        if let (Some(phase), Some(errno), Some(identity_state)) =
            (field("phase="), field("errno="), field("identity_state="))
        {
            return format!(
                "pid={process_id} phase={phase} errno={errno} identity_state={identity_state}"
            );
        }
        return "opaque".into();
    }
    let Some(rest) = error.strip_prefix("cannot inspect process ") else {
        return "opaque".into();
    };
    for suffix in [" working directory", " file descriptors", " open files"] {
        if let Some(pid) = rest.strip_suffix(suffix)
            && let Ok(pid) = pid.parse::<u32>()
        {
            return format!("pid={pid} area={}", suffix.trim());
        }
    }
    "opaque".into()
}

pub(super) fn reconcile_abandoned_attempt_with_observer(
    repository_root: &Path,
    state_dir: &Path,
    previous: Option<CompositionAttempt>,
    observe_worktree_process: &dyn Fn(&Path) -> Result<Option<u32>, String>,
) -> Result<Option<CompositionAttempt>, CompositionError> {
    let Some(mut attempt) = previous else {
        return Ok(None);
    };
    reconciliation_trace(&format!(
        "stage=loaded attempt={} schema={} owner_pid={:?} observation_schema={} group_id={:?} leader={:?} owned_tree_unknown={}",
        attempt.attempt_id,
        attempt.schema_version,
        attempt.owner_pid,
        attempt.process_observation_schema_version,
        attempt.active_process_group_id,
        attempt.active_process_group_identity,
        attempt.owned_tree_termination_unknown,
    ));
    if !attempt.isolated_worktree.is_empty()
        && (attempt.owned_tree_termination_unknown
            || (attempt.cleanup_disposition == CompositionCleanupDisposition::Retained
                && attempt.execution_outcome == CompositionExecutionOutcome::Unknown
                && attempt
                    .failure
                    .as_deref()
                    .is_some_and(|failure| failure.starts_with("verifier_process_state_unknown:")))
            || attempt.supervisor_receipt.as_ref().is_some_and(|receipt| {
                receipt.backend == CompositionSupervisorBackend::LinuxSubreaper
                    && !receipt.descendants_reaped_to_echild
            }))
    {
        reconciliation_trace("stage=prior_owned_termination_unknown");
        return Err(CompositionError::UnknownAttemptOwner {
            attempt_id: attempt.attempt_id,
        });
    }
    let cleanup_pending = attempt.failure.as_deref() == Some("in_progress")
        || attempt
            .cleanup
            .as_ref()
            .is_some_and(|cleanup| !cleanup.removed)
        || (!attempt.isolated_worktree.is_empty() && attempt.cleanup.is_none());
    if !cleanup_pending {
        return Ok(Some(attempt));
    }
    let Some(owner_pid) = attempt.owner_pid else {
        reconciliation_trace("stage=missing_owner_pid");
        return Err(CompositionError::UnknownAttemptOwner {
            attempt_id: attempt.attempt_id,
        });
    };
    #[cfg(unix)]
    let (owner_alive, owner_probe_result, owner_probe_errno) = process_liveness_probe(owner_pid);
    #[cfg(unix)]
    reconciliation_trace(&format!(
        "stage=owner_probe owner_pid={owner_pid} kill_result={owner_probe_result} errno={owner_probe_errno:?} alive={owner_alive}"
    ));
    #[cfg(windows)]
    let owner_alive = process_is_alive(owner_pid);
    if owner_alive {
        return Err(CompositionError::ActiveAttempt {
            attempt_id: attempt.attempt_id,
            owner_pid,
        });
    }

    if attempt.failure.as_deref() == Some("in_progress")
        && attempt.process_observation_schema_version < PROCESS_OBSERVATION_SCHEMA_VERSION
    {
        reconciliation_trace("stage=legacy_observation_schema");
        return Err(CompositionError::UnknownAttemptOwner {
            attempt_id: attempt.attempt_id,
        });
    }

    #[cfg(target_os = "linux")]
    let mut attempt_digest_before_group_cleanup = None;
    match (
        attempt.active_execution_node.as_deref(),
        attempt.active_process_group_id,
    ) {
        (Some(_), Some(process_group_id)) => {
            #[cfg(target_os = "linux")]
            {
                match observe_linux_process_group_for_recovery(
                    state_dir,
                    &attempt,
                    process_group_id,
                ) {
                    Ok((LinuxProcessGroupLiveness::Active, _)) => {
                        return Err(CompositionError::ActiveVerifierProcessGroup {
                            attempt_id: attempt.attempt_id,
                            process_group_id,
                        });
                    }
                    Ok((LinuxProcessGroupLiveness::Exited, digest)) => {
                        attempt_digest_before_group_cleanup = Some(digest);
                    }
                    Ok((LinuxProcessGroupLiveness::Unknown, _)) => {
                        reconciliation_trace("stage=group_observation_unknown");
                        return Err(CompositionError::UnknownAttemptOwner {
                            attempt_id: attempt.attempt_id,
                        });
                    }
                    Err(error) => {
                        reconciliation_trace(&format!(
                            "stage=group_observation_error category={}",
                            reconciliation_error_category(&error)
                        ));
                        return Err(CompositionError::UnknownAttemptOwner {
                            attempt_id: attempt.attempt_id,
                        });
                    }
                }
            }
            #[cfg(not(target_os = "linux"))]
            if process_group_is_alive(process_group_id) {
                return Err(CompositionError::ActiveVerifierProcessGroup {
                    attempt_id: attempt.attempt_id,
                    process_group_id,
                });
            }
            attempt.active_execution_node = None;
            attempt.active_process_group_id = None;
            attempt.active_process_group_identity = None;
        }
        (Some(_), None) | (None, Some(_)) => {
            reconciliation_trace("stage=incomplete_active_group_fields");
            return Err(CompositionError::UnknownAttemptOwner {
                attempt_id: attempt.attempt_id,
            });
        }
        (None, None) => {}
    }

    let validated_paths = if attempt.isolated_worktree.is_empty() {
        None
    } else {
        Some(
            validated_composition_paths(&attempt, owner_pid).ok_or_else(|| {
                CompositionError::Serialization(format!(
                    "interrupted composition path is outside its owned temporary namespace: {}",
                    attempt.isolated_worktree
                ))
            })?,
        )
    };
    if let Some((worktree, _)) = &validated_paths {
        match observe_worktree_process(worktree) {
            Ok(Some(process_id)) => {
                return Err(CompositionError::ActiveVerifierDescendant {
                    attempt_id: attempt.attempt_id,
                    process_id,
                });
            }
            Err(error) => {
                reconciliation_trace(&format!(
                    "stage=worktree_observer_error category={} detail={}",
                    reconciliation_error_category(&error),
                    reconciliation_known_observer_error(&error)
                ));
                return Err(CompositionError::UnknownAttemptOwner {
                    attempt_id: attempt.attempt_id,
                });
            }
            Ok(None) => {}
        }
    }
    #[cfg(target_os = "linux")]
    if let Some(expected_digest) = attempt_digest_before_group_cleanup
        && require_attempt_digest_unchanged(state_dir, &attempt.attempt_id, &expected_digest)
            .is_err()
    {
        reconciliation_trace("stage=attempt_digest_changed_after_group_observation");
        return Err(CompositionError::UnknownAttemptOwner {
            attempt_id: attempt.attempt_id,
        });
    }
    let cleanup = if let Some((worktree, parent)) = validated_paths {
        let registered = worktree_is_registered(repository_root, &worktree)?;
        cleanup_worktree(repository_root, &worktree, &parent, registered)
    } else {
        CompositionCleanup {
            attempted: false,
            removed: true,
            error: None,
        }
    };
    if !cleanup.removed {
        return Err(CompositionError::Serialization(format!(
            "interrupted composition cleanup could not be proven complete: {}",
            cleanup.error.as_deref().unwrap_or("unknown cleanup error")
        )));
    }
    attempt.cleanup = Some(cleanup);
    set_cleanup_disposition(&mut attempt);
    if let Some(signal) = attempt.owner_termination_signal {
        attempt.failure = Some(format!("interrupted_owner_terminated:signal={signal}"));
    } else if attempt.failure.as_deref() == Some("in_progress") {
        attempt.failure = Some("interrupted_owner_terminated".into());
    }
    persist_attempt(state_dir, &attempt)?;
    Ok(Some(attempt))
}

#[cfg(target_os = "linux")]
pub(super) fn current_attempt_file_digest(
    state_dir: &Path,
    attempt_id: &str,
) -> Result<Digest, String> {
    Ok(Digest::sha256_bytes(&attempt_file_bytes(
        state_dir, attempt_id,
    )?))
}

#[cfg(target_os = "linux")]
pub(super) fn require_attempt_digest_unchanged(
    state_dir: &Path,
    attempt_id: &str,
    expected: &Digest,
) -> Result<(), String> {
    if &current_attempt_file_digest(state_dir, attempt_id)? == expected {
        Ok(())
    } else {
        Err("latest composition attempt digest changed".into())
    }
}

#[cfg(target_os = "linux")]
pub(super) fn observe_linux_process_group_for_recovery(
    state_dir: &Path,
    attempt: &CompositionAttempt,
    process_group_id: u32,
) -> Result<(LinuxProcessGroupLiveness, Digest), String> {
    let total_deadline = Instant::now() + MAX_LINUX_PROC_GROUP_OBSERVATION_DURATION;
    let initial_bytes = attempt_file_bytes(state_dir, &attempt.attempt_id)?;
    let stored_attempt: CompositionAttempt = serde_json::from_slice(&initial_bytes)
        .map_err(|error| format!("cannot parse current composition attempt: {error}"))?;
    if stored_attempt != *attempt
        || stored_attempt.active_process_group_id != Some(process_group_id)
    {
        reconciliation_trace("stage=initial_attempt_fields_changed");
        return Err(
            "latest composition attempt changed before process-group reconciliation".into(),
        );
    }
    let initial_digest = Digest::sha256_bytes(&initial_bytes);
    let validate_attempt = || -> Result<(), String> {
        let current_bytes =
            attempt_file_bytes(state_dir, &attempt.attempt_id).inspect_err(|error| {
                reconciliation_trace(&format!(
                    "stage=attempt_validation_read_error category={}",
                    reconciliation_error_category(error)
                ));
            })?;
        if Digest::sha256_bytes(&current_bytes) != initial_digest {
            reconciliation_trace("stage=attempt_validation_digest_changed");
            return Err("latest composition attempt digest changed".into());
        }
        let current_attempt: CompositionAttempt = serde_json::from_slice(&current_bytes)
            .map_err(|error| format!("cannot parse current composition attempt: {error}"))?;
        if current_attempt != *attempt
            || current_attempt.active_process_group_id != Some(process_group_id)
        {
            reconciliation_trace("stage=attempt_validation_fields_changed");
            return Err(
                "latest composition attempt changed during process-group observation".into(),
            );
        }
        Ok(())
    };
    let liveness = observe_linux_process_group_with_retries(
        process_group_id,
        attempt.active_process_group_identity.as_ref(),
        total_deadline,
        |scan_deadline| {
            scan_linux_process_group_once(
                Path::new("/proc"),
                process_group_id,
                MAX_LINUX_PROC_SCAN_ENTRIES,
                scan_deadline,
            )
        },
        validate_attempt,
        std::thread::sleep,
        Instant::now,
    );
    Ok((liveness?, initial_digest))
}

#[cfg(target_os = "linux")]
pub(super) fn verifier_process_using_worktree(worktree: &Path) -> Result<Option<u32>, String> {
    verifier_process_using_worktree_with_filter(worktree, |_| true)
}
