use super::*;

pub fn capability_truth_registry(root: &Path) -> Result<CapabilityTruthRegistry, ObserverError> {
    capability_truth_registry_internal(root, None)
}

pub fn capability_truth_registry_with_runtime(
    root: &Path,
    runtime: &RuntimeContext,
) -> Result<CapabilityTruthRegistry, ObserverError> {
    capability_truth_registry_internal(root, Some(runtime))
}

fn capability_truth_registry_internal(
    root: &Path,
    runtime: Option<&RuntimeContext>,
) -> Result<CapabilityTruthRegistry, ObserverError> {
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    let (observation, pinned) =
        super::repository_profile::observe_with_profile_root(&root, &snapshot)?;
    let profile_path = root.join(".ai/project.json");
    let profile_bytes = legacy_closeout_source::read_profile_artifact(&pinned, "project.json");
    let expected_repository_id = repository_id(&root).to_string();
    let (profile, profile_unknown) = match profile_bytes {
        Ok(None) => (None, Some("project_profile_missing".to_string())),
        Ok(Some(bytes)) => match parse_governance_json(&profile_path, &bytes)
            .ok()
            .and_then(|value| serde_json::from_value::<AttachedProfile>(value).ok())
        {
            Some(profile) if profile.repository_id == expected_repository_id => {
                (Some(profile), None)
            }
            Some(_) => (None, Some("project_profile_repository_mismatch".into())),
            None => (None, Some("project_profile_invalid".into())),
        },
        Err(_) => (None, Some("project_profile_invalid".into())),
    };
    let snapshot_ref = snapshot_digest(&snapshot)?.to_string();
    let mut capabilities = Vec::new();
    for language in &observation.languages {
        let capability = format!("language:{language:?}").to_ascii_lowercase();
        capabilities.push(CapabilityTruth {
            capability,
            state: TruthState::Observed,
            confidence: CapabilityConfidence::High,
            source: FactOrigin::Observed,
            evidence_refs: vec![format!("repository-snapshot:{snapshot_ref}")],
            verification: None,
            unknowns: Vec::new(),
        });
    }
    for build_system in &observation.build_systems {
        let capability = format!("build:{build_system:?}").to_ascii_lowercase();
        capabilities.push(CapabilityTruth {
            capability,
            state: TruthState::Observed,
            confidence: CapabilityConfidence::High,
            source: FactOrigin::Observed,
            evidence_refs: vec![format!("repository-snapshot:{snapshot_ref}")],
            verification: None,
            unknowns: Vec::new(),
        });
    }
    for command in &observation.quality_commands {
        let key = format!(
            "verification:{} {}",
            command.program,
            command.args.join(" ")
        );
        let confirmed = profile
            .as_ref()
            .is_some_and(|profile| profile.tests.iter().any(|test| test == command));
        capabilities.push(CapabilityTruth {
            capability: key,
            state: if confirmed {
                TruthState::Verified
            } else {
                TruthState::Observed
            },
            confidence: if confirmed {
                CapabilityConfidence::High
            } else {
                CapabilityConfidence::Medium
            },
            source: if confirmed {
                FactOrigin::Declared
            } else {
                FactOrigin::Observed
            },
            evidence_refs: vec![
                ".ai/project.json".into(),
                format!("repository-snapshot:{snapshot_ref}"),
            ],
            verification: confirmed.then(|| "project-profile-confirmed".into()),
            unknowns: if confirmed {
                Vec::new()
            } else if let Some(unknown) = &profile_unknown {
                vec![unknown.clone()]
            } else {
                vec!["command_not_profile_confirmed".into()]
            },
        });
    }
    capabilities.sort_by(|left, right| left.capability.cmp(&right.capability));
    capabilities.dedup_by(|left, right| left.capability == right.capability);
    let unknown_runtime_digest = Digest::sha256_bytes(b"runtime_identity_not_supplied");
    let runtime_version = runtime
        .map(|value| value.runtime_version.clone())
        .unwrap_or_else(|| "unknown".into());
    let runtime_digest = runtime
        .map(|value| value.runtime_digest.clone())
        .unwrap_or_else(|| unknown_runtime_digest.clone());
    let interface_path = root.join(".ai/agent-interface.json");
    let (interface_valid, interface_unknown) =
        match legacy_closeout_source::read_profile_artifact(&pinned, "agent-interface.json") {
            Ok(None) => (false, Some("agent_interface_missing".to_string())),
            Ok(Some(bytes)) => match parse_governance_json(&interface_path, &bytes)
                .ok()
                .and_then(|value| serde_json::from_value::<AgentInterfaceManifest>(value).ok())
            {
                Some(manifest) if manifest.repository_id != expected_repository_id => {
                    (false, Some("agent_interface_repository_mismatch".into()))
                }
                Some(manifest)
                    if manifest.protocol_version != cockpit_protocol::PROTOCOL_VERSION
                        || manifest.root_binding.binding_type != "manifest-parent"
                        || !manifest.interfaces.cli.available =>
                {
                    (false, Some("agent_interface_invalid".into()))
                }
                Some(_) => (true, None),
                None => (false, Some("agent_interface_invalid".into())),
            },
            Err(_) => (false, Some("agent_interface_invalid".into())),
        };
    let state = if runtime.is_some() && interface_valid {
        AdopterCapabilityState::RepositoryBound
    } else {
        AdopterCapabilityState::Unknown
    };
    let runtime_ref = format!("runtime:{runtime_digest}");
    let mut adopter_unknowns = if runtime.is_some() {
        Vec::new()
    } else {
        vec!["runtime_identity_not_supplied".into()]
    };
    if let Some(unknown) = interface_unknown {
        adopter_unknowns.push(unknown);
    }
    adopter_unknowns.sort();
    adopter_unknowns.dedup();
    let mut registry_unknowns = adopter_unknowns.clone();
    if let Some(unknown) = profile_unknown {
        registry_unknowns.push(unknown);
    }
    registry_unknowns.sort();
    registry_unknowns.dedup();
    let mut adopter_capabilities = [
        "capability_manifest",
        "governance_cost_metrics",
        "implementation_knowledge_query",
        "implementation_knowledge_reports",
        "repository_observe",
        "repository_status",
        "work_item_status_aggregation",
        "work_item_status_interface",
    ]
    .into_iter()
    .map(|id| AdopterCapabilityTruth {
        id: id.into(),
        state: state.clone(),
        ownership: CapabilityOwnership::Runtime,
        adopter_facing: true,
        evidence_refs: vec![runtime_ref.clone(), ".ai/agent-interface.json".into()],
        unknowns: adopter_unknowns.clone(),
    })
    .collect::<Vec<_>>();
    adopter_capabilities.sort_by(|left, right| left.id.cmp(&right.id));
    let mut exclusions = [
        ("codeql", CapabilityOwnership::ExternalProvider),
        (
            "digital_signing",
            CapabilityOwnership::AdopterOrReleaseDomain,
        ),
        (
            "enterprise_iam",
            CapabilityOwnership::AdopterOrReleaseDomain,
        ),
        ("external_audit", CapabilityOwnership::ExternalProvider),
        ("hosted_ci", CapabilityOwnership::ExternalProvider),
        (
            "production_sandbox",
            CapabilityOwnership::AdopterOrReleaseDomain,
        ),
        ("provenance", CapabilityOwnership::AdopterOrReleaseDomain),
        ("sbom", CapabilityOwnership::AdopterOrReleaseDomain),
    ]
    .into_iter()
    .map(|(id, ownership)| CapabilityExclusion {
        id: id.into(),
        ownership,
        reason: "External evidence is not proven by this repository-local Runtime projection."
            .into(),
    })
    .collect::<Vec<_>>();
    exclusions.sort_by(|left, right| left.id.cmp(&right.id));
    Ok(CapabilityTruthRegistry {
        schema_version: 1,
        repository_id: repository_id(&root).to_string(),
        snapshot_digest: snapshot_digest(&snapshot)?,
        runtime_version,
        runtime_digest,
        capabilities,
        adopter_capabilities,
        exclusions,
        unknowns: registry_unknowns,
        project_governance: Some(project_governance_projection(&root, &snapshot)?),
    })
}

pub fn performance_diagnosis(
    root: &Path,
    work_item_id: Option<&str>,
) -> Result<PerformanceDiagnosis, ObserverError> {
    let total_start = Instant::now();
    let root = fs::canonicalize(root).map_err(|source| ObserverError::Read {
        path: root.into(),
        source,
    })?;
    let mut phases = Vec::new();
    let identity_start = Instant::now();
    let repository = repository_id(&root);
    phases.push(PerformancePhase {
        name: "identity".into(),
        elapsed_ns: identity_start.elapsed().as_nanos(),
        measurement: "runtime_internal".into(),
        parent: None,
    });
    let git_start = Instant::now();
    let git =
        cockpit_git::GitRepository::discover(&root).map_err(|error| ObserverError::State {
            path: root.clone(),
            message: error.to_string(),
        })?;
    let snapshot = git.snapshot().map_err(|error| ObserverError::State {
        path: root.clone(),
        message: error.to_string(),
    })?;
    phases.push(PerformancePhase {
        name: "git_snapshot".into(),
        elapsed_ns: git_start.elapsed().as_nanos(),
        measurement: "runtime_internal".into(),
        parent: None,
    });
    let mut cost = GovernanceCost {
        snapshot_git_calls: snapshot.git_calls,
        snapshot_files_read: snapshot.files_read,
        snapshot_files_hashed: snapshot.files_hashed,
        verification_runs: 0,
        verification_nodes_executed: 0,
        verification_nodes_reused: 0,
        elapsed_ms: 0,
    };
    let mut evidence_refs = vec!["repository-snapshot".into()];
    let mut unknowns = Vec::new();
    let mut read_bytes = snapshot.bytes_read;
    let mut hashed_bytes = snapshot.bytes_hashed;
    let read_hash_start = Instant::now();
    let mut evidence_bytes = None;
    if let Some(work_item_id) = work_item_id {
        let path = root
            .join(".ai/evidence")
            .join(format!("{work_item_id}.verification.json"));
        match read_governance_bytes(&path) {
            Ok(bytes) => {
                let digest = Digest::sha256_bytes(&bytes);
                read_bytes = read_bytes.saturating_add(bytes.len() as u64);
                hashed_bytes = hashed_bytes.saturating_add(bytes.len() as u64);
                evidence_bytes = Some((bytes, digest));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                unknowns.push("verification_receipt_missing".into())
            }
            Err(_) => unknowns.push("verification_receipt_unreadable".into()),
        }
    } else {
        unknowns.push("work_item_not_selected".into());
    }
    phases.push(PerformancePhase {
        name: "read_hash".into(),
        elapsed_ns: read_hash_start.elapsed().as_nanos(),
        measurement: "runtime_internal".into(),
        parent: None,
    });
    let parse_start = Instant::now();
    if let (Some((bytes, _digest)), Some(work_item_id)) = (evidence_bytes.as_ref(), work_item_id) {
        match serde_json::from_slice::<serde_json::Value>(bytes) {
            Ok(evidence) => {
                cost.verification_runs = 1;
                let receipt = evidence.get("receipt").unwrap_or(&evidence);
                cost.verification_nodes_executed =
                    receipt["nodesExecuted"].as_u64().unwrap_or(0) as usize;
                cost.verification_nodes_reused =
                    receipt["nodesReused"].as_u64().unwrap_or(0) as usize;
                cost.elapsed_ms = receipt["elapsedMs"].as_u64().unwrap_or(0) as u128;
                evidence_refs.push(format!(".ai/evidence/{work_item_id}.verification.json"));
            }
            Err(_) => unknowns.push("verification_receipt_invalid".into()),
        }
    }
    phases.push(PerformancePhase {
        name: "parse".into(),
        elapsed_ns: parse_start.elapsed().as_nanos(),
        measurement: "runtime_internal".into(),
        parent: None,
    });
    let governance_start = Instant::now();
    let mut projected_outcome = None;
    if let Some(work_item_id) = work_item_id {
        if validate_work_item_governance_controls(&root, work_item_id).is_err() {
            unknowns.push("governance_projection_unavailable".into());
        }
        if let Ok(snapshot_digest) = snapshot_digest(&snapshot) {
            match outcome_v2_internal_with_snapshot(
                &root,
                work_item_id,
                None,
                Some((&snapshot, &snapshot_digest)),
            ) {
                Ok(outcome) => projected_outcome = Some(outcome),
                Err(_) => unknowns.push("outcome_projection_unavailable".into()),
            }
        } else {
            unknowns.push("snapshot_digest_unavailable".into());
        }
    }
    phases.push(PerformancePhase {
        name: "governance".into(),
        elapsed_ns: governance_start.elapsed().as_nanos(),
        measurement: "runtime_internal".into(),
        parent: None,
    });
    let projection_start = Instant::now();
    if let Some(outcome) = projected_outcome.as_ref()
        && serde_json::to_vec(outcome).is_err()
    {
        unknowns.push("outcome_serialization_failed".into());
    }
    if serde_json::to_vec(&snapshot).is_err() {
        unknowns.push("snapshot_serialization_failed".into());
    }
    phases.push(PerformancePhase {
        name: "projection_serialization".into(),
        elapsed_ns: projection_start.elapsed().as_nanos(),
        measurement: "runtime_internal".into(),
        parent: None,
    });
    unknowns.push("child_process_count_unavailable_runtime_internal".into());
    let total_elapsed_ns = total_start.elapsed().as_nanos();
    for phase in &mut phases {
        phase.parent = Some("runtime_total".into());
    }
    phases.push(PerformancePhase {
        name: "runtime_total".into(),
        elapsed_ns: total_elapsed_ns,
        measurement: "runtime_internal".into(),
        parent: None,
    });
    let mut bottlenecks = Vec::new();
    if cost.snapshot_files_hashed > 1000 {
        bottlenecks.push("snapshot_hashing".into());
    }
    if cost.verification_nodes_executed > 0 && cost.verification_nodes_reused == 0 {
        bottlenecks.push("verification_reuse_not_observed".into());
    }
    let state = if unknowns.is_empty() {
        DiagnosisState::Known
    } else {
        DiagnosisState::Unknown
    };
    Ok(PerformanceDiagnosis {
        schema_version: 1,
        repository_id: repository.to_string(),
        work_item_id: work_item_id.map(str::to_owned),
        state,
        cost,
        bottlenecks,
        unknowns,
        evidence_refs,
        phases,
        counters: PerformanceCounters {
            read_bytes: Some(read_bytes),
            hashed_bytes: Some(hashed_bytes),
            git_calls: Some(snapshot.git_calls.saturating_add(1)),
            child_processes: None,
        },
        measurement_scope: format!(
            "runtime_internal; total_elapsed_ms={}",
            total_elapsed_ns / 1_000_000
        ),
    })
}
