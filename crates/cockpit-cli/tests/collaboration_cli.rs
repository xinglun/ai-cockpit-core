#[path = "support/pinned_fixture_cli.rs"]
mod pinned_fixture_cli;
#[path = "support/stable_fixture_cli.rs"]
mod stable_fixture_cli;

use cockpit_core::Digest;
use cockpit_git::GitRepository;
use cockpit_protocol::{
    CollaborationDeclaration, CoordinationEvent, CoordinationEventKind,
    ENVIRONMENT_DRIFT_CAPABILITY, IntegrationResponsibility, OutcomeStage, ProvidedOutcome,
    RuntimeCapabilityBinding, WorktreeRegistration,
};
use serde_json::Value;
use sha2::{Digest as ShaDigest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use cockpit_repository::{
    WorkItemStartOptions, attach, repository_id, start_work_item_with_options,
};

fn run_git(root: &Path, args: &[&str]) {
    assert!(
        Command::new("git")
            .args(args)
            .current_dir(root)
            .status()
            .expect("git command")
            .success()
    );
}

fn repository() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("tempdir");
    run_git(root.path(), &["init", "-q"]);
    run_git(
        root.path(),
        &["config", "user.email", "test@example.invalid"],
    );
    run_git(root.path(), &["config", "user.name", "Test"]);
    fs::write(root.path().join("README.md"), "initial\n").expect("write");
    run_git(root.path(), &["add", "."]);
    run_git(root.path(), &["commit", "-qm", "initial"]);
    root
}

fn candidate_runtime() -> RuntimeCapabilityBinding {
    let executable = PathBuf::from(crate::stable_fixture_cli::path());
    let bytes = fs::read(executable).expect("read candidate executable");
    let digest = format!("sha256:{:x}", Sha256::digest(bytes))
        .parse::<Digest>()
        .expect("runtime digest");
    RuntimeCapabilityBinding {
        schema_version: 1,
        runtime_version: env!("CARGO_PKG_VERSION").into(),
        runtime_digest: digest,
        capability: ENVIRONMENT_DRIFT_CAPABILITY.into(),
    }
}

fn registration(root: &Path) -> WorktreeRegistration {
    let topology = GitRepository::discover(root)
        .expect("discover repository")
        .topology()
        .expect("repository topology");
    let contract_path = root.join(".ai/work-items/active/WI-CLI.contract.json");
    let contract: Value = serde_json::from_slice(&fs::read(&contract_path).expect("contract"))
        .expect("contract JSON");
    WorktreeRegistration {
        schema_version: 1,
        repository_id: repository_id(root),
        work_item_id: "WI-CLI".into(),
        contract_digest: cockpit_protocol::digest_json(&contract).expect("contract digest"),
        worktree_path: topology.repository_root.to_string_lossy().into_owned(),
        branch: topology.branch.expect("branch"),
        head: topology.head.expect("head"),
        generation: 1,
        declaration: CollaborationDeclaration {
            integration_responsibility: IntegrationResponsibility {
                responsible_work_item_id: "WI-CLI".into(),
                target_branch: "main".into(),
                composition_order: vec!["WI-CLI".into()],
                rationale: "CLI test".into(),
            },
            ..Default::default()
        },
        runtime: candidate_runtime(),
        environment: None,
    }
}

fn invoke(args: &[&str]) -> std::process::Output {
    invoke_with_binary(&crate::stable_fixture_cli::path(), args)
}

fn invoke_with_binary(binary: &str, args: &[&str]) -> std::process::Output {
    Command::new(binary)
        .args(args)
        .output()
        .expect("candidate CLI")
}

fn coordination_snapshot(root: &Path) -> Option<BTreeMap<PathBuf, Vec<u8>>> {
    let directory = root.join(".git/.ai-cockpit/coordination");
    if !directory.exists() {
        return None;
    }

    fn collect_files(directory: &Path, current: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
        for entry in fs::read_dir(current).expect("read coordination directory") {
            let entry = entry.expect("coordination entry");
            let path = entry.path();
            let kind = entry.file_type().expect("coordination entry type");
            assert!(!kind.is_symlink(), "coordination store contains a symlink");
            if kind.is_dir() {
                collect_files(directory, &path, files);
            } else {
                assert!(kind.is_file(), "unexpected coordination entry: {path:?}");
                files.insert(
                    path.strip_prefix(directory)
                        .expect("entry beneath coordination directory")
                        .to_owned(),
                    fs::read(path).expect("coordination record bytes"),
                );
            }
        }
    }

    let mut files = BTreeMap::new();
    collect_files(&directory, &directory, &mut files);
    Some(files)
}

fn invoke_mcp(root: &Path, name: &str, arguments: Value) -> Value {
    let response = invoke_mcp_response(root, name, arguments);
    assert_ne!(
        response["result"]["isError"], true,
        "MCP response: {response}"
    );
    response
}

fn invoke_mcp_response(root: &Path, name: &str, arguments: Value) -> Value {
    invoke_mcp_response_with_binary(&crate::stable_fixture_cli::path(), root, name, arguments)
}

fn invoke_mcp_response_with_binary(
    binary: &str,
    root: &Path,
    name: &str,
    arguments: Value,
) -> Value {
    let request = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments}
    });
    let mut child = Command::new(binary)
        .args(["mcp", "--repo"])
        .arg(root)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("candidate MCP stdio server");
    let mut stdin = child.stdin.take().expect("MCP stdin");
    let mut request_bytes = serde_json::to_vec(&request).expect("MCP request JSON");
    request_bytes.push(b'\n');
    stdin.write_all(&request_bytes).expect("write MCP request");
    drop(stdin);

    let output = child.wait_with_output().expect("MCP response");
    assert!(
        output.status.success(),
        "MCP stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("MCP response JSON")
}

#[test]
fn coordination_cli_and_mcp_queries_preserve_store_bytes_across_processes() {
    let root = repository();
    run_git(root.path(), &["checkout", "-qb", "codex/wi-cli"]);
    attach(root.path()).expect("attach repository");
    start_work_item_with_options(
        root.path(),
        "WI-CLI",
        "CLI coordination test",
        "bind registration to observed facts",
        &[".ai/**".into(), "README.md".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["registration is fact-bound".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start Work Item");

    assert_eq!(coordination_snapshot(root.path()), None);
    let output = invoke(&[
        "work-item",
        "coordination",
        "inspect",
        "--repo",
        root.path().to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let first: Value = serde_json::from_slice(&output.stdout).expect("projection JSON");
    assert_eq!(coordination_snapshot(root.path()), None);

    let repo_path = root.path().to_str().unwrap();
    for (label, args) in [
        (
            "CLI status",
            vec![
                "work-item",
                "status",
                "--repo",
                repo_path,
                "--id",
                "WI-CLI",
                "--json",
            ],
        ),
        (
            "CLI Outcome",
            vec![
                "work-item",
                "outcome",
                "--repo",
                repo_path,
                "--id",
                "WI-CLI",
                "--json",
            ],
        ),
    ] {
        let output = invoke(&args);
        assert!(
            output.status.success(),
            "{label}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let _: Value = serde_json::from_slice(&output.stdout).expect("projection JSON");
        assert_eq!(
            coordination_snapshot(root.path()),
            None,
            "{label} created a store"
        );
    }

    for (name, arguments) in [
        (
            "work_item_coordination",
            serde_json::json!({"action":"inspect"}),
        ),
        (
            "work_item_status",
            serde_json::json!({"workItemId":"WI-CLI"}),
        ),
        (
            "work_item_outcome",
            serde_json::json!({"workItemId":"WI-CLI"}),
        ),
    ] {
        let response = invoke_mcp(root.path(), name, arguments);
        assert!(
            !response["result"]["structuredContent"].is_null(),
            "{name} returned no structured projection: {response}"
        );
        assert_eq!(
            coordination_snapshot(root.path()),
            None,
            "{name} created a store"
        );
    }

    let input = root.path().join("registration.json");
    fs::write(
        &input,
        serde_json::to_vec_pretty(&registration(root.path())).unwrap(),
    )
    .unwrap();
    let output = invoke(&[
        "work-item",
        "coordination",
        "register",
        "--repo",
        root.path().to_str().unwrap(),
        "--input",
        input.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let written: Value = serde_json::from_slice(&output.stdout).expect("write result JSON");
    assert!(written.get("projection").is_some());
    let registered_snapshot = coordination_snapshot(root.path())
        .expect("explicit registration creates a durable coordination store");

    let output = invoke(&["work-item", "coordination", "inspect", "--repo", repo_path]);
    assert!(output.status.success());
    let second: Value = serde_json::from_slice(&output.stdout).expect("projection JSON");
    assert_eq!(first["events"], second["events"]);
    assert_eq!(second["registrations"].as_array().unwrap().len(), 1);
    assert_eq!(
        coordination_snapshot(root.path()),
        Some(registered_snapshot.clone())
    );

    for (label, args) in [
        (
            "CLI status",
            vec![
                "work-item",
                "status",
                "--repo",
                repo_path,
                "--id",
                "WI-CLI",
                "--json",
            ],
        ),
        (
            "CLI Outcome",
            vec![
                "work-item",
                "outcome",
                "--repo",
                repo_path,
                "--id",
                "WI-CLI",
                "--json",
            ],
        ),
    ] {
        let output = invoke(&args);
        assert!(
            output.status.success(),
            "{label}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let _: Value = serde_json::from_slice(&output.stdout).expect("projection JSON");
        assert_eq!(
            coordination_snapshot(root.path()),
            Some(registered_snapshot.clone()),
            "{label} rewrote, consumed, or appended to the coordination store"
        );
    }

    for (name, arguments) in [
        (
            "work_item_coordination",
            serde_json::json!({"action":"inspect"}),
        ),
        (
            "work_item_status",
            serde_json::json!({"workItemId":"WI-CLI"}),
        ),
        (
            "work_item_outcome",
            serde_json::json!({"workItemId":"WI-CLI"}),
        ),
    ] {
        let response = invoke_mcp(root.path(), name, arguments);
        assert!(
            !response["result"]["structuredContent"].is_null(),
            "{name} returned no structured projection: {response}"
        );
        assert_eq!(
            coordination_snapshot(root.path()),
            Some(registered_snapshot.clone()),
            "{name} rewrote, consumed, or appended to the coordination store"
        );
    }

    let event = CoordinationEvent {
        schema_version: 1,
        event_id: "impact-WI-CLI-1".into(),
        repository_id: repository_id(root.path()),
        work_item_id: "WI-CLI".into(),
        generation: 1,
        kind: CoordinationEventKind::Impact,
        source: "explicit CLI impact report".into(),
        evidence_refs: Vec::new(),
        evidence_digests: Default::default(),
        outcome_ids: Vec::new(),
        environment_change: None,
    };
    let event_path = root.path().join("impact.json");
    fs::write(&event_path, serde_json::to_vec_pretty(&event).unwrap()).unwrap();
    let output = invoke(&[
        "work-item",
        "coordination",
        "report-impact",
        "--repo",
        repo_path,
        "--input",
        event_path.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let reported_snapshot = coordination_snapshot(root.path()).expect("reported event store");
    assert_ne!(reported_snapshot, registered_snapshot);

    let fresh_process_projection = invoke_mcp(
        root.path(),
        "work_item_coordination",
        serde_json::json!({"action":"inspect"}),
    )["result"]["structuredContent"]
        .clone();
    assert_eq!(
        fresh_process_projection["events"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        fresh_process_projection["events"][0]["eventId"],
        "impact-WI-CLI-1"
    );
    assert_eq!(coordination_snapshot(root.path()), Some(reported_snapshot));
}

#[test]
fn publish_outcome_cli_binds_selected_generation_to_exact_evidence_bytes() {
    let root = repository();
    run_git(root.path(), &["checkout", "-qb", "codex/wi-cli-publish"]);
    attach(root.path()).expect("attach repository");
    start_work_item_with_options(
        root.path(),
        "WI-CLI",
        "CLI outcome publication test",
        "bind a published outcome to observed evidence bytes",
        &[
            ".ai/**".into(),
            "README.md".into(),
            "target/api.json".into(),
        ],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["publication binds exact evidence bytes".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start Work Item");

    let evidence_reference = "target/api.json";
    let evidence_bytes = b"{\"api\":1}\n";
    fs::create_dir_all(root.path().join("target")).expect("target directory");
    fs::write(root.path().join(evidence_reference), evidence_bytes).expect("write evidence");
    let mut registration = registration(root.path());
    registration
        .declaration
        .provided_outcomes
        .push(ProvidedOutcome {
            outcome_id: "api".into(),
            interface_contract: "api-v1".into(),
            behavior_contract: "stable response".into(),
            published_head: registration.head.clone(),
            stage: OutcomeStage::ComposableHead,
            evidence_refs: vec![evidence_reference.into()],
        });
    let input = root.path().join("registration.json");
    fs::write(&input, serde_json::to_vec_pretty(&registration).unwrap()).unwrap();
    let registered = invoke(&[
        "work-item",
        "coordination",
        "register",
        "--repo",
        root.path().to_str().unwrap(),
        "--input",
        input.to_str().unwrap(),
    ]);
    assert!(
        registered.status.success(),
        "{}",
        String::from_utf8_lossy(&registered.stderr)
    );

    let published = invoke(&[
        "work-item",
        "coordination",
        "publish-outcome",
        "--repo",
        root.path().to_str().unwrap(),
        "--id",
        "WI-CLI",
        "--generation",
        "1",
        "--outcome-id",
        "api",
    ]);
    assert!(
        published.status.success(),
        "{}",
        String::from_utf8_lossy(&published.stderr)
    );
    let response: Value = serde_json::from_slice(&published.stdout).expect("publication JSON");
    assert_eq!(response["result"]["kind"], "outcome_published");
    assert_eq!(response["result"]["outcomeIds"], serde_json::json!(["api"]));
    assert_eq!(
        response["result"]["evidenceDigests"][evidence_reference],
        Digest::sha256_bytes(evidence_bytes).to_string()
    );
}

#[cfg(target_os = "linux")]
#[test]
fn contended_outcome_publication_explains_how_to_retry_after_verification() {
    let root = repository();
    let repo = root.path().to_str().unwrap();
    run_git(root.path(), &["checkout", "-qb", "codex/wi-cli-publish"]);
    attach(root.path()).expect("attach repository");
    start_work_item_with_options(
        root.path(),
        "WI-CLI",
        "Check coordination publication contention",
        "Keep committed verification evidence stable during publication",
        &["README.md".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["local check succeeds".into()],
            required_evidence_classes: vec!["verification".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start Work Item");
    let contract = root
        .path()
        .join(".ai/work-items/active/WI-CLI.contract.json");
    for args in [
        vec![
            "preflight",
            "--repo",
            repo,
            "--contract",
            contract.to_str().unwrap(),
        ],
        vec!["checkpoint", "--repo", repo, "--id", "WI-CLI"],
        vec![
            "verify",
            "--repo",
            repo,
            "--work-item",
            "WI-CLI",
            "--command",
            "true",
        ],
    ] {
        let output = invoke(&args);
        assert!(output.status.success(), "{args:?}: {output:?}");
    }
    let verification = ".ai/evidence/WI-CLI.verification.json";
    assert!(root.path().join(verification).is_file());
    let mut registration = registration(root.path());
    registration
        .declaration
        .provided_outcomes
        .push(ProvidedOutcome {
            outcome_id: "api".into(),
            interface_contract: "api-v1".into(),
            behavior_contract: "verified response".into(),
            published_head: registration.head.clone(),
            stage: OutcomeStage::ComposableHead,
            evidence_refs: vec![verification.into()],
        });
    let input = tempfile::NamedTempFile::new().unwrap();
    fs::write(input.path(), serde_json::to_vec(&registration).unwrap()).unwrap();
    let registered = invoke(&[
        "work-item",
        "coordination",
        "register",
        "--repo",
        repo,
        "--input",
        input.path().to_str().unwrap(),
    ]);
    assert!(registered.status.success(), "{registered:?}");
    let args = [
        "work-item",
        "coordination",
        "publish-outcome",
        "--repo",
        repo,
        "--id",
        "WI-CLI",
        "--generation",
        "1",
        "--outcome-id",
        "api",
    ];
    let before = coordination_snapshot(root.path()).unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(root.path().join(".ai/locks/WI-CLI.lifecycle.lock"))
        .unwrap();
    held.lock().unwrap();
    let blocked = invoke(&args);
    let mcp = invoke_mcp_response(
        root.path(),
        "work_item_coordination",
        serde_json::json!({
            "action": "publish-outcome",
            "providerWorkItemId": "WI-CLI",
            "providerGeneration": 1,
            "outcomeId": "api"
        }),
    );
    assert_eq!(coordination_snapshot(root.path()).unwrap(), before);
    assert_eq!(blocked.status.code(), Some(1), "{blocked:?}");
    assert_eq!(mcp["result"]["isError"], true, "{mcp}");
    held.unlock().unwrap();
    let retried = invoke(&args);
    assert!(retried.status.success(), "{retried:?}");
    let response: Value = serde_json::from_slice(&retried.stdout).unwrap();
    assert_eq!(response["result"]["kind"], "outcome_published");

    let stderr = String::from_utf8_lossy(&blocked.stderr);
    for diagnostic in [stderr.as_ref(), &mcp.to_string()] {
        assert!(
            diagnostic.contains("verification_publication_busy"),
            "{diagnostic}"
        );
        assert!(
            diagnostic.contains("retry Outcome publication"),
            "{diagnostic}"
        );
    }
}

#[test]
fn legacy_resource_quarantine_is_visible_in_cli_and_mcp_without_releasing() {
    use cockpit_protocol::{ResourceClaim, ResourceClaimMode, ResourceReservation};
    use cockpit_repository::{CoordinationStore, reserve_resources};

    let fixture = repository();
    let root = fixture.path();
    run_git(root, &["checkout", "-qb", "codex/wi-cli"]);
    attach(root).expect("attach repository");
    start_work_item_with_options(
        root,
        "WI-CLI",
        "Quarantined legacy occupancy",
        "Verify both read-only entrypoints retain the same occupation",
        &["src/**".into(), "README.md".into()],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            acceptance_criteria: vec!["old occupation remains byte-preserved".into()],
            ..WorkItemStartOptions::default()
        },
    )
    .expect("start Work Item");
    let git = GitRepository::discover(root).expect("discover repository");
    let store = CoordinationStore::open(&git, candidate_runtime()).expect("open fixture store");
    store.register(registration(root)).expect("generation one");
    let held = ResourceReservation {
        schema_version: 1,
        repository_id: repository_id(root),
        reservation_id: "fixture-legacy-occupancy".into(),
        work_item_id: "WI-CLI".into(),
        generation: 1,
        resources: vec![ResourceClaim {
            resource_id: "src/./held".into(),
            mode: ResourceClaimMode::Exclusive,
            serial: true,
        }],
    };
    reserve_resources(&store, held.clone()).expect("reserve legacy resource");

    fs::write(root.join("README.md"), "generation two\n").expect("edit fixture");
    run_git(root, &["add", "README.md"]);
    run_git(root, &["commit", "-qm", "generation two"]);
    let mut newer = registration(root);
    newer.generation = 2;
    store.register(newer).expect("generation two");
    let before = coordination_snapshot(root).expect("legacy store bytes");

    let output = invoke(&[
        "work-item",
        "coordination",
        "inspect",
        "--repo",
        root.to_str().unwrap(),
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let cli: Value = serde_json::from_slice(&output.stdout).expect("CLI projection");
    assert_eq!(coordination_snapshot(root).as_ref(), Some(&before));

    let mcp = invoke_mcp(
        root,
        "work_item_coordination",
        serde_json::json!({"action": "inspect"}),
    );
    assert_eq!(mcp["result"]["structuredContent"], cli);
    let unresolved = cli["unresolvedResourceReservations"].as_array().unwrap();
    assert_eq!(unresolved.len(), 1);
    let report = &unresolved[0];
    assert_eq!(report["disposition"], "quarantined");
    assert_eq!(report["liveness"], "unknown");
    assert_eq!(report["resourceIdentity"], "opaque_legacy");
    assert_eq!(
        report["stopEvidenceAvailability"],
        "unavailable_for_legacy_reservation"
    );
    assert_eq!(report["code"], "resource_stop_evidence_required");
    assert_eq!(report["heldGeneration"], 1);
    assert_eq!(report["currentGeneration"], 2);
    assert_eq!(report["resourceIds"], serde_json::json!(["src/./held"]));
    let human = &report["requiresHumanDecision"];
    assert_eq!(human["confirmationUnavailable"], true);
    assert_eq!(
        human["subject"]["repositoryId"],
        serde_json::json!(held.repository_id)
    );
    assert_eq!(
        human["subject"]["reservationId"],
        held.reservation_id.as_str()
    );
    assert_eq!(human["subject"]["workItemId"], held.work_item_id.as_str());
    assert_eq!(
        human["subject"]["heldReservationDigest"],
        serde_json::json!(cockpit_protocol::digest_json(&held).unwrap())
    );
    let foreign = ResourceReservation {
        work_item_id: "WI-OTHER".into(),
        generation: 2,
        ..held.clone()
    };
    assert_ne!(
        human["subject"]["heldReservationDigest"],
        serde_json::json!(cockpit_protocol::digest_json(&foreign).unwrap())
    );
    assert_eq!(human["subject"]["heldGeneration"], held.generation);
    assert_eq!(human["subject"]["currentGeneration"], 2);
    assert_eq!(
        human["subject"]["resourceIds"],
        serde_json::json!(["src/./held"])
    );
    let choices = human["choices"]
        .as_array()
        .expect("human choices are described");
    assert_eq!(choices.len(), 2);
    assert_eq!(choices[0]["action"], "keep_isolated");
    assert!(
        choices[0]["consequence"]
            .as_str()
            .unwrap()
            .contains("unavailable")
    );
    assert_eq!(choices[1]["action"], "retire_logical_identity");
    assert!(
        choices[1]["consequence"]
            .as_str()
            .unwrap()
            .contains("do not release")
    );
    assert!(human.get("approvalId").is_none());
    assert!(human.get("proofHandle").is_none());

    assert!(
        report["nextOptions"][0]
            .as_str()
            .unwrap()
            .starts_with("Do not reuse"),
        "{report}"
    );
    let retained = report["nextOptions"][2].as_str().unwrap();
    assert!(retained.contains("cannot verify cessation"), "{report}");
    assert!(
        retained.contains("not establish this occupation has stopped"),
        "{report}"
    );
    assert!(cli["blockers"].as_object().unwrap().is_empty(), "{cli}");
    assert_eq!(coordination_snapshot(root).as_ref(), Some(&before));
    assert_eq!(store.inspect().unwrap().reservations, vec![held]);
}

#[cfg(unix)]
#[test]
fn committed_coordination_registration_survives_projection_io_failure_in_cli_and_mcp() {
    use std::os::unix::fs::PermissionsExt;

    for surface in ["cli", "mcp"] {
        let fixture = repository();
        let root = fixture.path();
        run_git(root, &["checkout", "-qb", "codex/wi-cli"]);
        attach(root).expect("attach repository");
        start_work_item_with_options(
            root,
            "WI-CLI",
            "Commit before projection",
            "Do not hide a committed registration when projection cannot read",
            &["README.md".into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                acceptance_criteria: vec!["durable registration remains visible".into()],
                ..WorkItemStartOptions::default()
            },
        )
        .expect("start Work Item");
        let git = GitRepository::discover(root).expect("discover repository");
        let store = cockpit_repository::CoordinationStore::open(&git, candidate_runtime())
            .expect("open fixture store");
        let request_dir = store.root().join("requests");
        let registration_file = store.registration_path("WI-CLI");
        let registration = registration(root);
        let input = root.join("projection-io-registration.json");
        fs::write(&input, serde_json::to_vec(&registration).unwrap()).unwrap();
        let before = coordination_snapshot(root).expect("baseline coordination bytes");
        let mode = fs::metadata(&request_dir).unwrap().permissions().mode();
        assert!(!registration_file.exists());

        struct RestorePermissions<'a>(&'a Path, u32);

        impl Drop for RestorePermissions<'_> {
            fn drop(&mut self) {
                fs::set_permissions(self.0, fs::Permissions::from_mode(self.1))
                    .expect("restore synthetic request directory");
            }
        }

        let restore = RestorePermissions(&request_dir, mode);
        fs::set_permissions(&request_dir, fs::Permissions::from_mode(0o100)).unwrap();
        assert_eq!(
            fs::read_dir(&request_dir).unwrap_err().kind(),
            std::io::ErrorKind::PermissionDenied
        );

        let mut foreign = registration.clone();
        foreign.repository_id = Digest::sha256_bytes(b"foreign repository");
        if surface == "cli" {
            fs::write(&input, serde_json::to_vec(&foreign).unwrap()).unwrap();
            let denied = invoke(&[
                "work-item",
                "coordination",
                "register",
                "--repo",
                root.to_str().unwrap(),
                "--input",
                input.to_str().unwrap(),
            ]);
            assert!(!denied.status.success(), "{denied:?}");
            assert!(denied.stdout.is_empty(), "{denied:?}");
            assert!(
                String::from_utf8_lossy(&denied.stderr).contains("identit"),
                "{denied:?}"
            );
            fs::write(&input, serde_json::to_vec(&registration).unwrap()).unwrap();
        } else {
            let denied = invoke_mcp_response(
                root,
                "work_item_coordination",
                serde_json::json!({"action":"register","registration":foreign}),
            );
            assert_eq!(denied["result"]["isError"], true, "{denied}");
            assert!(denied["result"].get("structuredContent").is_none());
            assert!(
                denied["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap()
                    .contains("identit"),
                "{denied}"
            );
        }
        assert!(
            !registration_file.exists(),
            "{surface} declined before commit"
        );

        let (successful, value) = if surface == "cli" {
            let output = invoke(&[
                "work-item",
                "coordination",
                "register",
                "--repo",
                root.to_str().unwrap(),
                "--input",
                input.to_str().unwrap(),
            ]);
            (
                output.status.success(),
                serde_json::from_slice::<Value>(&output.stdout).unwrap_or_else(
                    |_| serde_json::json!({"stderr": String::from_utf8_lossy(&output.stderr)}),
                ),
            )
        } else {
            let response = invoke_mcp_response(
                root,
                "work_item_coordination",
                serde_json::json!({"action":"register","registration":registration}),
            );
            (
                response["result"]["isError"] == false,
                response["result"]
                    .get("structuredContent")
                    .cloned()
                    .unwrap_or(response),
            )
        };
        drop(restore);
        let authoritative_bytes = fs::read(&registration_file).expect("mutation committed");
        let authoritative: Value = serde_json::from_slice(&authoritative_bytes).unwrap();
        assert_eq!(authoritative["workItemId"], "WI-CLI");
        assert!(
            successful,
            "{surface} lost a committed registration: {value:#}"
        );
        assert_eq!(value["result"], authoritative, "{surface}: {value:#}");
        assert_eq!(value["projection"], Value::Null, "{surface}: {value:#}");
        let status = &value["projectionStatus"];
        assert_eq!(status["state"], "unavailable");
        assert_eq!(status["nextAction"], "inspect_coordination");
        assert_eq!(status["resendMutation"], false);
        assert!(status["diagnostic"].as_str().unwrap().contains("requests"));

        let after = coordination_snapshot(root).expect("committed coordination store");
        assert!(
            before
                .iter()
                .all(|(key, bytes)| after.get(key) == Some(bytes))
        );
        assert_eq!(
            after
                .keys()
                .filter(|path| path.starts_with("v1/registrations"))
                .count(),
            1
        );
        let observed = invoke_mcp(
            root,
            "work_item_coordination",
            serde_json::json!({"action":"inspect"}),
        );
        assert_eq!(
            observed["result"]["structuredContent"]["registrations"],
            serde_json::json!([authoritative])
        );
        assert_eq!(coordination_snapshot(root).as_ref(), Some(&after));
    }
}

#[test]
fn quarantined_parallel_slot_does_not_hide_healthy_inspection_or_authorize_acquire() {
    use cockpit_protocol::ConcurrencyBoundary;
    use serde_json::json;
    let repo = repository();
    let root = repo.path();
    let root_arg = root.to_str().unwrap();
    attach(root).unwrap();
    for (id, path) in [
        ("WI-BAD", "src/bad.rs"),
        ("WI-GOOD", "src/good.rs"),
        ("WI-NEXT", "src/next.rs"),
    ] {
        start_work_item_with_options(
            root,
            id,
            id,
            "parallel fixture",
            &[path.into()],
            &WorkItemStartOptions {
                authority: "authorized".into(),
                ..Default::default()
            },
        )
        .unwrap();
        cockpit_repository::set_work_item_intelligence(root, id, vec![], vec![], true).unwrap();
        cockpit_repository::set_work_item_concurrency_boundary(
            root,
            id,
            ConcurrencyBoundary {
                schema_version: 1,
                implementation_paths: vec![path.into()],
                generated_evidence_paths: vec![format!(".ai/evidence/{id}")],
                verification_output_paths: vec![format!("target/{id}")],
                serialized_projection_paths: vec![format!(".ai/work-items/{id}")],
                max_workers: 2,
                reason: "parallel quarantine fixture".into(),
            },
        )
        .unwrap();
    }
    let slot = |action, id| invoke(&["work-item", "slot", action, "--repo", root_arg, "--id", id]);
    let acquire = |id| {
        let result = slot("acquire", id);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        serde_json::from_slice::<Value>(&result.stdout).unwrap()
    };
    let bad = acquire("WI-BAD");
    let good = acquire("WI-GOOD");
    let leases = root.join(".git/.ai-cockpit/parallel-slots/v1/leases");
    let bad_path = leases.join(format!("slot-{}.json", bad["slotId"]));
    let good_path = leases.join(format!("slot-{}.json", good["slotId"]));
    let bad_bytes = fs::read(&bad_path).unwrap();
    let good_bytes = fs::read(&good_path).unwrap();
    fs::write(&bad_path, b"synthetic damaged slot").unwrap();

    let cli = invoke(&[
        "work-item",
        "inspect",
        "--repo",
        root_arg,
        "--id",
        "WI-GOOD",
    ]);
    assert!(
        cli.status.success(),
        "{}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let cli: Value = serde_json::from_slice(&cli.stdout).unwrap();
    let mcp = invoke_mcp(
        root,
        "work_item_parallel",
        json!({"action":"inspect","workItemId":"WI-GOOD"}),
    )["result"]["structuredContent"]
        .clone();
    assert_eq!(cli["compatibility"], mcp["compatibility"]);
    assert!(cli["compatibility"].is_object());
    assert_eq!(cli["parallelSlots"], json!([good]));
    assert_eq!(mcp["leases"], cli["parallelSlots"]);
    assert_eq!(cli["parallelSlotInventory"], mcp["parallelSlotInventory"]);
    assert_eq!(cli["parallelSlotInventory"]["status"], "quarantined");
    assert_eq!(cli["parallelSlotInventory"]["quarantinedRecords"], 1);
    assert!(!slot("acquire", "WI-NEXT").status.success());
    assert_eq!(
        invoke_mcp_response(
            root,
            "work_item_parallel",
            json!({"action":"acquire","workItemId":"WI-NEXT"})
        )["result"]["isError"],
        true
    );
    assert_eq!(fs::read(&bad_path).unwrap(), b"synthetic damaged slot");
    assert_eq!(fs::read(&good_path).unwrap(), good_bytes);

    fs::write(&bad_path, bad_bytes).unwrap();
    let restored = invoke_mcp(
        root,
        "work_item_parallel",
        json!({"action":"inspect","workItemId":"WI-GOOD"}),
    )["result"]["structuredContent"]
        .clone();
    assert_eq!(restored["parallelSlotInventory"]["status"], "complete");
    assert_eq!(restored["leases"], json!([bad, good]));
}

fn scope_fixture(root: &Path, id: &str, implementation_path: &str) {
    use cockpit_protocol::ConcurrencyBoundary;
    start_work_item_with_options(
        root,
        id,
        id,
        "parallel scope fixture",
        &[format!("legacy/{id}.rs")],
        &WorkItemStartOptions {
            authority: "authorized".into(),
            ..Default::default()
        },
    )
    .unwrap();
    let repo = root.to_str().unwrap();
    let declare = invoke(&[
        "work-item",
        "declare",
        "--repo",
        repo,
        "--id",
        id,
        "--parallelizable",
    ]);
    assert!(
        declare.status.success(),
        "{}",
        String::from_utf8_lossy(&declare.stderr)
    );
    let declaration = tempfile::NamedTempFile::new().unwrap();
    fs::write(
        declaration.path(),
        serde_json::to_vec(&ConcurrencyBoundary {
            schema_version: 1,
            implementation_paths: vec![implementation_path.into()],
            generated_evidence_paths: vec![format!(".ai/evidence/{id}")],
            verification_output_paths: vec![format!("target/{id}")],
            serialized_projection_paths: vec![format!(".ai/work-items/{id}")],
            max_workers: 3,
            reason: "parallel scope fixture".into(),
        })
        .unwrap(),
    )
    .unwrap();
    let boundary = invoke(&[
        "work-item",
        "boundary",
        "--repo",
        repo,
        "--id",
        id,
        "--file",
        declaration.path().to_str().unwrap(),
    ]);
    assert!(
        boundary.status.success(),
        "{}",
        String::from_utf8_lossy(&boundary.stderr)
    );
}

fn inspect_parallel_cli(root: &Path, id: &str) -> Value {
    let response = invoke(&[
        "work-item",
        "inspect",
        "--repo",
        root.to_str().unwrap(),
        "--id",
        id,
    ]);
    assert!(
        response.status.success(),
        "{}",
        String::from_utf8_lossy(&response.stderr)
    );
    serde_json::from_slice::<Value>(&response.stdout).unwrap()
}

#[test]
fn parallel_inspect_distinguishes_native_case_aliases_from_distinct_files() {
    let repository = repository();
    let root = repository.path();
    attach(root).unwrap();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/CasePair.rs"), b"first synthetic file").unwrap();
    let alias = root.join("src/casepair.rs");
    let aliases = alias.exists();
    if !aliases {
        fs::write(&alias, b"second synthetic file").unwrap();
    }
    run_git(root, &["add", "src"]);
    run_git(root, &["commit", "-qm", "tracked case fixture"]);
    scope_fixture(root, "WI-CASE-A", "src/CasePair.rs");
    scope_fixture(root, "WI-CASE-B", "src/casepair.rs");
    let cli = inspect_parallel_cli(root, "WI-CASE-A");
    let mcp = invoke_mcp(
        root,
        "work_item_parallel",
        serde_json::json!({"action":"inspect","workItemId":"WI-CASE-A"}),
    );
    assert_eq!(
        cli["compatibility"],
        mcp["result"]["structuredContent"]["compatibility"]
    );
    assert_eq!(cli["compatibility"]["compatible"], !aliases);
    let expects = if aliases {
        serde_json::json!(["WI-CASE-B"])
    } else {
        serde_json::json!([])
    };
    assert_eq!(cli["compatibility"]["conflicts"], expects);
}

#[test]
fn parallel_inspect_keeps_proven_conflicts_and_marks_an_unreadable_sibling_unknown() {
    let repository = repository();
    let root = repository.path();
    attach(root).unwrap();
    scope_fixture(root, "WI-TARGET", "src/shared.rs");
    scope_fixture(root, "WI-CONFLICT", "src/shared.rs");
    scope_fixture(root, "WI-UNREADABLE", "src/other.rs");
    let corrupt = root.join(".ai/work-items/active/WI-UNREADABLE.contract.json");
    let original = fs::read(&corrupt).unwrap();
    fs::write(&corrupt, b"synthetic damaged sibling Contract").unwrap();
    let cli = inspect_parallel_cli(root, "WI-TARGET");
    let mcp = invoke_mcp(
        root,
        "work_item_parallel",
        serde_json::json!({"action":"inspect","workItemId":"WI-TARGET"}),
    );
    assert_eq!(
        cli["compatibility"],
        mcp["result"]["structuredContent"]["compatibility"]
    );
    assert_eq!(cli["compatibility"]["compatible"], false);
    assert_eq!(
        cli["compatibility"]["conflicts"],
        serde_json::json!(["WI-CONFLICT"])
    );
    let reasons = cli["compatibility"]["reasons"].as_array().unwrap();
    assert!(
        reasons
            .iter()
            .any(|reason| reason == "parallel_compatibility_unknown:WI-UNREADABLE")
    );
    assert_eq!(
        fs::read(&corrupt).unwrap(),
        b"synthetic damaged sibling Contract"
    );
    fs::write(&corrupt, original).unwrap();
    let restored = inspect_parallel_cli(root, "WI-TARGET");
    assert!(
        restored["compatibility"]["reasons"]
            .as_array()
            .unwrap()
            .iter()
            .all(|reason| reason != "parallel_compatibility_unknown:WI-UNREADABLE")
    );
}

#[test]
fn parallel_declare_rejects_malformed_reference_ids_without_replacing_existing_declaration() {
    let repository = repository();
    let root = repository.path();
    attach(root).unwrap();
    scope_fixture(root, "WI-VALID", "src/valid.rs");
    let existing = root.join(".ai/work-items/active/WI-VALID.intelligence.json");
    let bytes = fs::read(&existing).unwrap();
    for flag in ["--depends-on", "--conflicts-with"] {
        let refused = invoke(&[
            "work-item",
            "declare",
            "--repo",
            root.to_str().unwrap(),
            "--id",
            "WI-VALID",
            flag,
            "invalid identity",
            "--parallelizable",
        ]);
        assert!(!refused.status.success());
        assert!(String::from_utf8_lossy(&refused.stderr).contains("invalid work item id"));
        assert_eq!(fs::read(&existing).unwrap(), bytes);
    }
}

#[test]
fn parallel_slot_concurrent_overlap_is_rejected_and_only_the_holder_blocks_refill() {
    use serde_json::json;
    use std::sync::Barrier;
    let repository = repository();
    let root = repository.path();
    let repo = root.to_str().unwrap();
    attach(root).unwrap();
    scope_fixture(root, "WI-RACE-CLI", "src/shared.rs");
    scope_fixture(root, "WI-RACE-MCP", "src/shared.rs");
    scope_fixture(root, "WI-UNRELATED", "src/independent.rs");
    let start = Barrier::new(2);
    let pinned_executable = crate::stable_fixture_cli::path();
    let (cli, mcp) = std::thread::scope(|threads| {
        let cli = threads.spawn(|| {
            start.wait();
            invoke_with_binary(
                &pinned_executable,
                &[
                    "work-item",
                    "slot",
                    "acquire",
                    "--repo",
                    repo,
                    "--id",
                    "WI-RACE-CLI",
                ],
            )
        });
        let mcp = threads.spawn(|| {
            start.wait();
            invoke_mcp_response_with_binary(
                &pinned_executable,
                root,
                "work_item_parallel",
                json!({"action":"acquire","workItemId":"WI-RACE-MCP"}),
            )
        });
        (cli.join().unwrap(), mcp.join().unwrap())
    });
    let cli_succeeded = cli.status.success();
    let mcp_succeeded = mcp["result"]["isError"] == false;
    assert_ne!(
        cli_succeeded,
        mcp_succeeded,
        "CLI stdout: {}, CLI stderr: {}; MCP: {mcp}",
        String::from_utf8_lossy(&cli.stdout),
        String::from_utf8_lossy(&cli.stderr)
    );
    let (winner, waiting, original) = if cli_succeeded {
        (
            "WI-RACE-CLI",
            "WI-RACE-MCP",
            serde_json::from_slice::<Value>(&cli.stdout).unwrap(),
        )
    } else {
        (
            "WI-RACE-MCP",
            "WI-RACE-CLI",
            mcp["result"]["structuredContent"].clone(),
        )
    };
    let unaffected = invoke_mcp(
        root,
        "work_item_parallel",
        json!({"action":"acquire","workItemId":"WI-UNRELATED"}),
    );
    assert_eq!(
        unaffected["result"]["structuredContent"]["workItemId"],
        "WI-UNRELATED"
    );
    let old_lease = original["leaseId"].as_str().unwrap();

    let pending_declare = invoke(&[
        "work-item",
        "declare",
        "--repo",
        repo,
        "--id",
        winner,
        "--conflicts-with",
        "WI-UNRELATED",
        "--parallelizable",
    ]);
    assert!(!pending_declare.status.success());
    assert!(
        String::from_utf8_lossy(&pending_declare.stderr)
            .contains("parallel_scope_change_requires_release")
    );
    let incorrect_release = invoke_mcp_response(
        root,
        "work_item_parallel",
        json!({"action":"release","workItemId":waiting,"leaseId":old_lease}),
    );
    assert_eq!(incorrect_release["result"]["isError"], true);
    let exact = invoke_mcp(
        root,
        "work_item_parallel",
        json!({"action":"release","workItemId":winner,"leaseId":old_lease}),
    );
    assert_eq!(exact["result"]["structuredContent"]["leaseId"], old_lease);
    let replacement = invoke(&[
        "work-item",
        "slot",
        "acquire",
        "--repo",
        repo,
        "--id",
        waiting,
    ]);
    assert!(
        replacement.status.success(),
        "{}",
        String::from_utf8_lossy(&replacement.stderr)
    );
    let fresh: Value = serde_json::from_slice(&replacement.stdout).unwrap();
    assert_eq!(fresh["slotId"], original["slotId"]);
    assert_ne!(fresh["leaseId"], original["leaseId"]);
    let late_old = invoke_mcp_response(
        root,
        "work_item_parallel",
        json!({"action":"release","workItemId":winner,"leaseId":old_lease}),
    );
    assert_eq!(late_old["result"]["isError"], true);
    let new_lease = fresh["leaseId"].as_str().unwrap();
    let exact_new = invoke_mcp(
        root,
        "work_item_parallel",
        json!({"action":"release","workItemId":waiting,"leaseId":new_lease}),
    );
    assert_eq!(
        exact_new["result"]["structuredContent"]["leaseId"],
        new_lease
    );
    let renewed = invoke_mcp(
        root,
        "work_item_parallel",
        json!({"action":"acquire","workItemId":winner}),
    );
    let renewed = &renewed["result"]["structuredContent"];
    assert_eq!(renewed["slotId"], original["slotId"]);
    assert_ne!(renewed["leaseId"], original["leaseId"]);
    let delayed_same_owner = invoke_mcp_response(
        root,
        "work_item_parallel",
        json!({"action":"release","workItemId":winner,"leaseId":old_lease}),
    );
    assert_eq!(delayed_same_owner["result"]["isError"], true);
    let exact_renewed = invoke_mcp(
        root,
        "work_item_parallel",
        json!({"action":"release","workItemId":winner,"leaseId":renewed["leaseId"]}),
    );
    assert_eq!(
        exact_renewed["result"]["structuredContent"]["leaseId"],
        renewed["leaseId"]
    );
    let declaration = invoke(&[
        "work-item",
        "declare",
        "--repo",
        repo,
        "--id",
        winner,
        "--conflicts-with",
        "WI-UNRELATED",
        "--parallelizable",
    ]);
    assert!(
        declaration.status.success(),
        "{}",
        String::from_utf8_lossy(&declaration.stderr)
    );
}

#[test]
fn parallel_dependency_requires_the_exact_successfully_closed_archive_before_refill() {
    use serde_json::json;
    let repository = repository();
    let root = repository.path();
    let repo = root.to_str().unwrap();
    attach(root).unwrap();
    scope_fixture(root, "WI-DOWNSTREAM", "src/downstream.rs");
    let declared = invoke(&[
        "work-item",
        "declare",
        "--repo",
        repo,
        "--id",
        "WI-DOWNSTREAM",
        "--depends-on",
        "WI-PREDECESSOR",
        "--parallelizable",
    ]);
    assert!(
        declared.status.success(),
        "{}",
        String::from_utf8_lossy(&declared.stderr)
    );

    cockpit_repository::start_work_item(
        root,
        "WI-PREDECESSOR",
        "prerequisite",
        "finish the prerequisite",
        &[".ai/**".into()],
    )
    .unwrap();
    let acquire = || {
        invoke_mcp_response(
            root,
            "work_item_parallel",
            json!({"action":"acquire","workItemId":"WI-DOWNSTREAM"}),
        )
    };
    assert_eq!(acquire()["result"]["isError"], true);
    let committed = root.join(".ai/work-items/active/WI-PREDECESSOR.contract.json");
    let preflight = cockpit_repository::preflight_work_item(root, &committed).unwrap();
    assert_ne!(
        preflight.state,
        cockpit_core::DecisionState::Red,
        "{preflight:?}"
    );
    cockpit_repository::checkpoint_work_item(root, "WI-PREDECESSOR").unwrap();
    cockpit_repository::record_verification(
        root,
        "WI-PREDECESSOR",
        &json!({"passed":true,"nodesPlanned":1}),
        "0.2.23",
        &Digest::sha256_bytes(b"runtime"),
    )
    .unwrap();
    cockpit_repository::finish_work_item(root, "WI-PREDECESSOR").unwrap();
    cockpit_repository::archive_work_item(root, "WI-PREDECESSOR").unwrap();
    assert_eq!(
        acquire()["result"]["isError"],
        true,
        "archived without an accepted Close is not completed"
    );
    cockpit_repository::close_work_item_with_decision(root, "WI-PREDECESSOR", "approved").unwrap();
    let inspected = inspect_parallel_cli(root, "WI-DOWNSTREAM");
    assert_eq!(
        inspected["compatibility"]["dependenciesSatisfied"], true,
        "{inspected}"
    );
    let admitted = acquire();
    assert_eq!(admitted["result"]["isError"], false, "{admitted}");
    let lease_id = admitted["result"]["structuredContent"]["leaseId"]
        .as_str()
        .unwrap();
    let released = invoke_mcp_response(
        root,
        "work_item_parallel",
        json!({"action":"release","workItemId":"WI-DOWNSTREAM","leaseId":lease_id}),
    );
    assert_eq!(released["result"]["isError"], false, "{released}");
    let close = root.join(".ai/decisions/WI-PREDECESSOR.close.json");
    fs::write(close, b"damaged close for the exact predecessor").unwrap();
    let denied = acquire();
    assert_eq!(
        denied["result"]["isError"], true,
        "damaged Close cannot unlock the successor: {denied}"
    );
}

#[test]
fn killed_slot_restore_stays_quarantined_and_does_not_erase_an_independent_exact_release() {
    use serde_json::json;
    use std::time::{Duration, Instant};
    const WORKER: &str = "COCKPIT_PARALLEL_RESTORE_FIXTURE";
    const CUT_BYTES: &str = "COCKPIT_PARALLEL_RESTORE_CUT_BYTES";
    if let Some(directory) = std::env::var_os(WORKER) {
        let directory = PathBuf::from(directory);
        let pending = fs::read(directory.join("original")).unwrap();
        let damaged = fs::read_to_string(directory.join("lease-path")).unwrap();
        let mut output = fs::File::create(damaged.trim()).unwrap();
        let cut: usize = std::env::var(CUT_BYTES).unwrap().parse().unwrap();
        output.write_all(&pending[..cut]).unwrap();
        output.sync_all().unwrap();
        fs::write(
            directory.join("ready"),
            b"only half of the original lease was written",
        )
        .unwrap();
        std::thread::sleep(Duration::from_secs(60));
        panic!("restore fixture should have been interrupted");
    }

    let repository = repository();
    let root = repository.path();
    attach(root).unwrap();
    scope_fixture(root, "WI-REPAIR", "src/repair.rs");
    scope_fixture(root, "WI-INDEPENDENT", "src/independent.rs");
    scope_fixture(root, "WI-REPLACEMENT", "src/replacement.rs");
    let acquire = |id| {
        invoke_mcp_response(
            root,
            "work_item_parallel",
            json!({"action":"acquire","workItemId":id}),
        )
    };
    let bad = acquire("WI-REPAIR");
    let good = acquire("WI-INDEPENDENT");
    assert_eq!(bad["result"]["isError"], false, "{bad}");
    assert_eq!(good["result"]["isError"], false, "{good}");
    let damaged = root
        .join(".git/.ai-cockpit/parallel-slots/v1/leases")
        .join(format!(
            "slot-{}.json",
            bad["result"]["structuredContent"]["slotId"]
        ));
    let original = fs::read(&damaged).unwrap();
    fs::write(&damaged, b"initial synthetic damage").unwrap();
    let staging = tempfile::tempdir().unwrap();
    fs::write(staging.path().join("original"), &original).unwrap();
    fs::write(staging.path().join("lease-path"), damaged.to_str().unwrap()).unwrap();
    let cut_restore = |cut: usize| {
        let ready_path = staging.path().join("ready");
        if ready_path.exists() {
            fs::remove_file(&ready_path).unwrap();
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "killed_slot_restore_stays_quarantined_and_does_not_erase_an_independent_exact_release",
            ])
            .env(WORKER, staging.path())
            .env(CUT_BYTES, cut.to_string())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let timer = Instant::now();
        while !ready_path.is_file() && timer.elapsed() < Duration::from_secs(10) {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let ready = ready_path.is_file();
        let _ = child.kill();
        assert!(!child.wait().unwrap().success());
        assert!(
            ready,
            "the fixture must reach the real partial write before interruption"
        );
        assert_eq!(fs::read(&damaged).unwrap(), &original[..cut]);
    };
    let first_cut = original.len() / 2;
    cut_restore(first_cut);

    let inspected = inspect_parallel_cli(root, "WI-INDEPENDENT");
    assert_eq!(inspected["parallelSlotInventory"]["status"], "quarantined");
    assert_eq!(
        inspected["parallelSlots"],
        json!([good["result"]["structuredContent"]])
    );
    let released = invoke_mcp(
        root,
        "work_item_parallel",
        json!({
            "action":"release", "workItemId":"WI-INDEPENDENT",
            "leaseId":good["result"]["structuredContent"]["leaseId"],
        }),
    );
    assert_eq!(
        released["result"]["structuredContent"],
        good["result"]["structuredContent"]
    );
    assert_eq!(acquire("WI-REPLACEMENT")["result"]["isError"], true);
    assert_eq!(fs::read(&damaged).unwrap(), &original[..first_cut]);
    let second_cut = 3 * original.len() / 4;
    cut_restore(second_cut);
    let second_inspect = inspect_parallel_cli(root, "WI-REPLACEMENT");
    assert_eq!(
        second_inspect["parallelSlotInventory"]["status"],
        "quarantined"
    );
    assert_eq!(second_inspect["parallelSlots"], json!([]));
    assert_eq!(acquire("WI-REPLACEMENT")["result"]["isError"], true);
    assert_eq!(fs::read(&damaged).unwrap(), &original[..second_cut]);

    fs::write(&damaged, original).unwrap();
    let replacement = acquire("WI-REPLACEMENT");
    assert_eq!(replacement["result"]["isError"], false, "{replacement}");
    assert_eq!(
        replacement["result"]["structuredContent"]["slotId"],
        good["result"]["structuredContent"]["slotId"]
    );
    assert_ne!(
        replacement["result"]["structuredContent"]["leaseId"],
        good["result"]["structuredContent"]["leaseId"]
    );
}

#[test]
fn withdrawn_parallel_grant_cannot_reserve_or_rebind_but_exact_release_and_unrelated_work_continue()
{
    use serde_json::json;
    let repository = repository();
    let root = repository.path();
    let repo = root.to_str().unwrap();
    const ID: &str = "WI-PROTECTED";
    attach(root).unwrap();
    scope_fixture(root, ID, "src/protected.rs");
    scope_fixture(root, "WI-UNRELATED", "src/unrelated.rs");
    let runtime_binding = candidate_runtime();
    let runtime = cockpit_protocol::RuntimeContext {
        runtime_version: runtime_binding.runtime_version,
        protocol_version: cockpit_protocol::PROTOCOL_VERSION,
        runtime_digest: runtime_binding.runtime_digest,
    };
    let contract_path = root.join(format!(".ai/work-items/active/{ID}.contract.json"));
    let read_json =
        |path: &Path| serde_json::from_slice::<Value>(&fs::read(path).unwrap()).unwrap();
    let original = read_json(&contract_path);
    let grant = json!({
        "schemaVersion":1, "changeId":"explicit-parallel-task-grant",
        "expectedContractDigest":cockpit_protocol::digest_json(&original).unwrap(),
        "reason":"synthetic explicit owner-bound reserve action",
        "changes":[{"path":"/governanceProfile","operation":"set","value":{
            "taskAuthorization":{
                "schemaVersion":1,"agentActor":"agent:parallel-fixture","authoritySource":"conversation:fixture-owner",
                "allowedActions":["reserve_parallel_slot","run_preflight"],"closeoutActions":[],
                "expiresAt":"2099-01-01T00:00:00Z","publicTarget":null
            }
        }}]
    });
    cockpit_repository::amend_work_item_contract_with_runtime(
        root,
        ID,
        &grant,
        "synthetic explicit owner-bound reserve action",
        &runtime,
    )
    .unwrap();
    cockpit_repository::preflight_work_item_with_runtime_report(root, &contract_path, &runtime)
        .unwrap();
    let contract = read_json(&contract_path);
    let summary = read_json(&root.join(format!(".ai/work-items/active/{ID}.summary.json")));
    cockpit_repository::record_work_item_governance_controls_with_runtime(root, ID, &json!({
        "decisionEvidence":{
            "schemaVersion":1, "decisionId":"contract-preflight-review","decision":"confirm_review",
            "workItemId":ID,"repositoryId":repository_id(root),
            "contractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
            "preflightDecisionDigest":summary["preflightDecisionDigest"],
            "repositorySnapshotDigest":summary["preflightRepositorySnapshotDigest"],
            "recordedAt":chrono::Utc::now().to_rfc3339(),"recordedBy":"agent:parallel-fixture-recorder",
            "reason":"synthetic isolated owner decision, not real identity authentication"
        }
    }), &runtime).unwrap();
    let status = || {
        let output = invoke(&["work-item", "status", "--repo", repo, "--id", ID, "--json"]);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let active = status();
    assert_eq!(active["taskAuthorization"]["state"], "active", "{active}");
    let caller = json!({
        "schemaVersion":1,"actor":"agent:parallel-fixture","authoritySource":"conversation:fixture-owner",
        "assurance":"self_declared"
    });
    let unbound = invoke_mcp_response(
        root,
        "work_item_parallel",
        json!({"action":"acquire","workItemId":ID}),
    );
    assert_eq!(unbound["result"]["isError"], true, "{unbound}");
    let mut foreign = caller.clone();
    foreign["actor"] = "agent:other-wi".into();
    let wrong = invoke_mcp_response(
        root,
        "work_item_parallel",
        json!({"action":"acquire","workItemId":ID,"taskCaller":foreign}),
    );
    assert_eq!(wrong["result"]["isError"], true, "{wrong}");
    let caller_path = tempfile::NamedTempFile::new().unwrap();
    fs::write(caller_path.path(), serde_json::to_vec(&caller).unwrap()).unwrap();
    let cli_acquire = || {
        invoke(&[
            "work-item",
            "slot",
            "acquire",
            "--repo",
            repo,
            "--id",
            ID,
            "--task-caller",
            caller_path.path().to_str().unwrap(),
        ])
    };
    let cli_lease = cli_acquire();
    assert!(
        cli_lease.status.success(),
        "{}",
        String::from_utf8_lossy(&cli_lease.stderr)
    );
    let cli_lease: Value = serde_json::from_slice(&cli_lease.stdout).unwrap();
    let cli_release = invoke_mcp(
        root,
        "work_item_parallel",
        json!({"action":"release","workItemId":ID,"leaseId":cli_lease["leaseId"]}),
    );
    assert_eq!(cli_release["result"]["structuredContent"], cli_lease);

    let admitted = invoke_mcp(
        root,
        "work_item_parallel",
        json!({"action":"acquire","workItemId":ID,"taskCaller":caller}),
    );
    let old = &admitted["result"]["structuredContent"];
    assert_eq!(old["workItemId"], ID);
    assert_ne!(old["leaseId"], cli_lease["leaseId"]);
    let old_bytes = fs::read(
        root.join(".git/.ai-cockpit/parallel-slots/v1/leases")
            .join(format!("slot-{}.json", old["slotId"])),
    )
    .unwrap();

    let before = fs::read(&contract_path).unwrap();
    let scope_change = tempfile::NamedTempFile::new().unwrap();
    fs::write(
        scope_change.path(),
        serde_json::to_vec(&json!({
            "schemaVersion":1,"changeId":"attempt-scope-change-while-held",
            "expectedContractDigest":cockpit_protocol::digest_json(&contract).unwrap(),
            "reason":"hold the existing parallel scope until exact release",
            "changes":[
                {"path":"/scope","operation":"replace","value":["src/next.rs"]},
                {"path":"/concurrencyBoundary","operation":"clear"}
            ]
        }))
        .unwrap(),
    )
    .unwrap();
    let amended = invoke(&[
        "work-item",
        "amend",
        "--repo",
        repo,
        "--id",
        ID,
        "--request",
        scope_change.path().to_str().unwrap(),
    ]);
    assert!(!amended.status.success());
    assert!(
        String::from_utf8_lossy(&amended.stderr).contains("parallel_scope_change_requires_release"),
        "{}",
        String::from_utf8_lossy(&amended.stderr)
    );
    assert_eq!(fs::read(&contract_path).unwrap(), before);

    let termination = tempfile::NamedTempFile::new().unwrap();
    fs::write(termination.path(),serde_json::to_vec(&json!({
        "taskAuthorizationTermination":{
            "schemaVersion":1,"grantId":active["taskAuthorization"]["grantId"],"decision":"withdrawn",
            "caller":caller,"reason":"withdraw only this exact fixture Work Item grant"
        }
    })).unwrap()).unwrap();
    let withdrawn = invoke(&[
        "work-item",
        "controls",
        "--repo",
        repo,
        "--id",
        ID,
        "--input",
        termination.path().to_str().unwrap(),
    ]);
    assert!(
        withdrawn.status.success(),
        "{}",
        String::from_utf8_lossy(&withdrawn.stderr)
    );
    assert_eq!(status()["taskAuthorization"]["state"], "withdrawn");
    assert_eq!(
        fs::read(
            root.join(".git/.ai-cockpit/parallel-slots/v1/leases")
                .join(format!("slot-{}.json", old["slotId"]))
        )
        .unwrap(),
        old_bytes
    );
    let independent = invoke_mcp(
        root,
        "work_item_parallel",
        json!({"action":"acquire","workItemId":"WI-UNRELATED"}),
    );
    assert_eq!(
        independent["result"]["structuredContent"]["workItemId"],
        "WI-UNRELATED"
    );
    let released = invoke_mcp(
        root,
        "work_item_parallel",
        json!({"action":"release","workItemId":ID,"leaseId":old["leaseId"]}),
    );
    assert_eq!(released["result"]["structuredContent"], *old);

    let after = invoke_mcp_response(
        root,
        "work_item_parallel",
        json!({"action":"acquire","workItemId":ID,"taskCaller":caller}),
    );
    assert_eq!(after["result"]["isError"], true, "{after}");
    assert!(
        after["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("task_authorization_withdrawn"),
        "{after}"
    );
    let after_cli = cli_acquire();
    assert!(!after_cli.status.success());
    assert!(String::from_utf8_lossy(&after_cli.stderr).contains("task_authorization_withdrawn"));
    assert_eq!(status()["taskAuthorization"]["state"], "withdrawn");
}
