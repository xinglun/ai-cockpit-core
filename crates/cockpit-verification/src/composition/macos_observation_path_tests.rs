use super::*;
use cockpit_protocol::{COLLABORATION_CAPABILITY, RuntimeCapabilityBinding};
use std::os::unix::process::ExitStatusExt;
use std::process::{ExitStatus, Output};
use std::sync::Arc;

const NATIVE_TEST_HARNESS: &str = "./cockpit-native-test-harness";
const RELATIVE_CHECK: &str = "./tools/check";

fn read_bound_fixture(root: &Path, path: &Path) -> Result<Vec<u8>, String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;

    let metadata = fs::symlink_metadata(path).map_err(|error| error.to_string())?;
    let canonical_root = fs::canonicalize(root).map_err(|error| error.to_string())?;
    let canonical_path = fs::canonicalize(path).map_err(|error| error.to_string())?;
    if !metadata.is_file()
        || metadata.file_type().is_symlink()
        || !canonical_path.starts_with(canonical_root)
    {
        return Err("controlled fixture executable mismatch".into());
    }
    let mut bytes = Vec::new();
    fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .and_then(|mut file| file.read_to_end(&mut bytes))
        .map_err(|error| error.to_string())?;
    Ok(bytes)
}

fn fixture_compiler() -> PathBuf {
    PathBuf::from(
        std::env::var_os("COCKPIT_MAC_TEST_FIXTURE_COMPILER").expect("native fixture compiler"),
    )
}

const EXIT17_ARGS: [&str; 4] = [
    "--exact",
    "composition::macos_observation_path_tests::native_exit_17",
    "--ignored",
    "--nocapture",
];
const FLAVOR_ARGS: [&str; 4] = [
    "--exact",
    "composition::macos_observation_path_tests::native_flavor",
    "--ignored",
    "--nocapture",
];

#[test]
#[ignore = "Runs as the exact native child of the Mac composition fixture"]
fn native_exit_17() {
    if std::env::args().skip(1).eq(EXIT17_ARGS) {
        std::process::exit(17);
    }
}

#[test]
#[ignore = "Runs as the exact native child of the Mac composition fixture"]
fn native_flavor() {
    if std::env::args().skip(1).eq(FLAVOR_ARGS) {
        let is_one = std::env::var("COMPOSITION_FLAVOR").as_deref() == Ok("one");
        std::process::exit(i32::from(!is_one));
    }
}

fn install_native_harness(repository: &Fixture, input: &mut CompositionInput, args: &[&str]) {
    fs::copy(
        std::env::current_exe().expect("native fixture test executable"),
        repository.0.join(NATIVE_TEST_HARNESS),
    )
    .expect("install native fixture");
    repository.git(&["add", "-f", "--", NATIVE_TEST_HARNESS]);
    repository.git(&["commit", "-qm", "native fixture"]);
    let head = repository.git(&["rev-parse", "HEAD"]);
    input.binding.target_sha = head.clone();
    input.binding.participant_heads = vec![head.clone(), head];
    input.commands[0].program = NATIVE_TEST_HARNESS.into();
    input.commands[0].args = args.iter().map(|arg| (*arg).into()).collect();
}

static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);
struct Fixture(PathBuf, bool);

impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "cockpit-mac-observation-{}-{}-{}",
            std::process::id(),
            now_unix_nanos(),
            NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).expect("create isolated fixture");
        Self(path, false)
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .current_dir(&self.0)
            .args(args)
            .output()
            .expect("run fixture git");
        assert!(output.status.success(), "fixture git failed: {args:?}");
        String::from_utf8(output.stdout)
            .expect("git output")
            .trim()
            .into()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if !self.1 && !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

fn case() -> (Fixture, Fixture, CompositionInput) {
    let fixture = Fixture::new();
    fixture.git(&["init", "-q"]);
    fixture.git(&["config", "user.email", "test@example.invalid"]);
    fixture.git(&["config", "user.name", "Test"]);
    fs::write(fixture.0.join("README.md"), "fixture\n").expect("write fixture");
    fixture.git(&["add", "README.md"]);
    fixture.git(&["commit", "-qm", "fixture"]);
    fixture.git(&["branch", "-M", "main"]);
    let head = fixture.git(&["rev-parse", "HEAD"]);
    let state = Fixture::new();
    let command = CompositionCommand {
        node_id: "safe-noop".into(),
        program: "true".into(),
        args: Vec::new(),
        depends_on: Vec::new(),
        environment: Default::default(),
        input_paths: Vec::new(),
        covered_scenarios: Vec::new(),
        covered_constraints: Vec::new(),
    };
    let input = CompositionInput {
        repository_root: fixture.0.clone(),
        state_dir: state.0.clone(),
        binding: CompositionBinding {
            schema_version: 1,
            repository_id: Digest::sha256_bytes(b"mac fixture repository"),
            binding_id: "mac-partial-lsof".into(),
            target_branch: "main".into(),
            target_sha: head.clone(),
            participant_work_items: vec!["WI-TEST-A".into(), "WI-TEST-B".into()],
            participant_heads: vec![head.clone(), head],
            contract_digests: vec![
                Digest::sha256_bytes(b"test contract a"),
                Digest::sha256_bytes(b"test contract b"),
            ],
            verifier: RuntimeCapabilityBinding {
                schema_version: 1,
                runtime_version: "test".into(),
                runtime_digest: Digest::sha256_bytes(b"test runtime"),
                capability: COLLABORATION_CAPABILITY.into(),
            },
        },
        identity: CompositionIdentity::default(),
        reusable_node_ids: Vec::new(),
        commands: vec![command],
        preconditions: vec![CompositionPrecondition::satisfied("bound")],
        timeout_seconds: 30,
    };
    (fixture, state, input)
}

fn observe_only_completed_fixture(
    state: &Path,
    attempt_id: &str,
    worktree: &Path,
) -> Result<Option<u32>, String> {
    let bytes =
        fs::read(attempt_record_path(state, attempt_id)).map_err(|error| error.to_string())?;
    let attempt: CompositionAttempt =
        serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    if attempt.attempt_id != attempt_id
        || Path::new(&attempt.isolated_worktree) != worktree
        || attempt.active_execution_node.is_some()
        || attempt.active_process_group_id.is_some()
        || attempt.active_process_group_identity.is_some()
        || attempt.owned_tree_termination_unknown
        || attempt.processes_spawned
            != attempt
                .execution_records
                .iter()
                .filter(|record| record.spawned)
                .count()
        || attempt.execution_records.iter().any(|record| {
            record.spawned
                && (record.reused
                    || record.timed_out
                    || record.exit_code.is_some() == record.termination_signal.is_some())
        })
    {
        return Err("controlled fixture cannot prove direct child termination".into());
    }
    Ok(None)
}

#[test]
fn owned_supervisor_child() {
    let (Ok(input_path), Ok(output_path)) = (
        std::env::var("COCKPIT_MAC_TEST_INPUT"),
        std::env::var("COCKPIT_MAC_TEST_OUTPUT"),
    ) else {
        return;
    };
    if let Ok(expected) = std::env::var("COCKPIT_MAC_TEST_EXPECTED_FLAVOR") {
        assert_eq!(
            std::env::var("COMPOSITION_EXTERNAL_FLAVOR").as_deref(),
            Ok(expected.as_str())
        );
        fs::write(format!("{output_path}.environment-observed"), b"matched")
            .expect("write environment observation");
    }
    if let Some(expected) = std::env::var_os("COCKPIT_MAC_TEST_EXPECTED_HOME") {
        assert_eq!(std::env::var_os("HOME"), Some(expected));
        assert!(std::env::var_os("CARGO_HOME").is_none());
        assert!(std::env::var_os("RUSTUP_HOME").is_none());
        fs::write(format!("{output_path}.home-observed"), b"matched").expect("home observation");
    }
    if let Some(expected) = std::env::var_os("COCKPIT_MAC_TEST_EXPECTED_HOSTILE_PATH") {
        assert_eq!(std::env::var_os("PATH"), Some(expected));
        assert_eq!(
            std::env::var("RUSTUP_TOOLCHAIN").as_deref(),
            Ok("missing-runtime-toolchain")
        );
        assert_eq!(
            std::env::var("RUSTFLAGS").as_deref(),
            Ok("--runtime-must-not-inherit-this")
        );
        fs::write(format!("{output_path}.hostile-observed"), b"matched")
            .expect("hostile environment observation");
    }
    let input: CompositionInput =
        serde_json::from_slice(&fs::read(input_path).expect("read child input"))
            .expect("decode child input");
    let canonical_tmp = fs::canonicalize(std::env::temp_dir()).expect("canonical temp root");
    for path in [&input.repository_root, &input.state_dir] {
        let canonical = fs::canonicalize(path).expect("canonical fixture path");
        assert!(canonical.starts_with(&canonical_tmp));
        assert!(
            canonical
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("cockpit-mac-observation-"))
        );
    }
    for command in &input.commands {
        let args = command.args.iter().map(String::as_str).collect::<Vec<_>>();
        let safe = match command.program.as_str() {
            "true" | "false" | "env" => args.is_empty(),
            "cat" => {
                args.len() == 1
                    && (args[0] == "api.txt" || args[0] == "linked/input.txt" || {
                        let path = Path::new(args[0]);
                        path.file_name().is_some_and(|name| name == "source.txt")
                            && path
                                .parent()
                                .and_then(|parent| fs::canonicalize(parent).ok())
                                .is_some_and(|parent| {
                                    parent.starts_with(&canonical_tmp)
                                        && parent
                                            .file_name()
                                            .and_then(|name| name.to_str())
                                            .is_some_and(|name| {
                                                name.starts_with("cockpit-mac-observation-")
                                            })
                                })
                            && fs::symlink_metadata(path).is_ok_and(|metadata| {
                                metadata.is_file() && !metadata.file_type().is_symlink()
                            })
                    })
            }
            NATIVE_TEST_HARNESS => {
                let committed = Command::new("/usr/bin/git")
                    .current_dir(&input.repository_root)
                    .args([
                        "show",
                        &format!("{}:cockpit-native-test-harness", input.binding.target_sha),
                    ])
                    .output();
                let known_invocation = if args == FLAVOR_ARGS {
                    command.environment.len() == 1
                        && matches!(
                            command
                                .environment
                                .get("COMPOSITION_FLAVOR")
                                .map(String::as_str),
                            Some("one" | "two")
                        )
                } else {
                    (args == crate::macos_native_test_process::SIGINT_ARGS || args == EXIT17_ARGS)
                        && command.environment.is_empty()
                };
                known_invocation
                    && input
                        .binding
                        .participant_heads
                        .iter()
                        .all(|head| head == &input.binding.target_sha)
                    && committed.is_ok_and(|output| {
                        output.status.success()
                            && std::env::current_exe()
                                .and_then(fs::read)
                                .is_ok_and(|bytes| bytes == output.stdout)
                            && fs::read(input.repository_root.join(NATIVE_TEST_HARNESS))
                                .is_ok_and(|bytes| bytes == output.stdout)
                    })
            }
            RELATIVE_CHECK => {
                use native_composition_fixtures::{Action, build};
                let committed = Command::new("/usr/bin/git")
                    .current_dir(&input.repository_root)
                    .args(["show", &format!("{}:tools/check", input.binding.target_sha)])
                    .output();
                args.is_empty()
                    && command.environment.is_empty()
                    && input
                        .binding
                        .participant_heads
                        .iter()
                        .all(|head| head == &input.binding.target_sha)
                    && committed.is_ok_and(|output| {
                        output.status.success()
                            && read_bound_fixture(
                                &input.repository_root,
                                &input.repository_root.join(RELATIVE_CHECK),
                            )
                            .is_ok_and(|bytes| bytes == output.stdout)
                            && [Action::Success, Action::Failure]
                                .into_iter()
                                .any(|action| output.stdout == build(&fixture_compiler(), action))
                    })
            }
            "cargo" => {
                use native_composition_fixtures::{Action, build};
                let trusted = std::env::var_os("COCKPIT_MAC_TEST_EXPECTED_HOME").map(PathBuf::from);
                args == ["--version"]
                    && std::env::var_os("COCKPIT_MAC_TEST_EXPECTED_HOSTILE_PATH").is_some()
                    && trusted.is_some_and(|home| {
                        read_bound_fixture(&home, &home.join(".cargo/bin/cargo")).is_ok_and(
                            |bytes| {
                                bytes
                                    == build(
                                        &fixture_compiler(),
                                        Action::TrustedCargo(input.state_dir.join("trusted-ran")),
                                    )
                            },
                        )
                    })
            }
            _ => false,
        };
        assert!(safe, "unsupported command in controlled Mac fixture");
        if let Some(environment) = controlled_command_environment(command) {
            let resolved =
                resolve_executable(&input.repository_root, &command.program, &environment)
                    .expect("controlled fixture executable binding");
            let expected = match command.program.as_str() {
                NATIVE_TEST_HARNESS => input.repository_root.join(NATIVE_TEST_HARNESS),
                RELATIVE_CHECK => input.repository_root.join(RELATIVE_CHECK),
                "cargo" => PathBuf::from(
                    std::env::var_os("COCKPIT_MAC_TEST_EXPECTED_HOME").expect("isolated home"),
                )
                .join(".cargo/bin/cargo"),
                "cat" => PathBuf::from("/bin/cat"),
                program => PathBuf::from("/usr/bin").join(program),
            };
            assert_eq!(
                resolved.identity_path,
                fs::canonicalize(expected).expect("canonical expected executable")
            );
        } else {
            assert_eq!(command.program, "cargo");
            assert_eq!(
                command
                    .environment
                    .get("RUSTUP_TOOLCHAIN")
                    .map(String::as_str),
                Some("missing-runtime-toolchain")
            );
        }
    }
    let backend = initialize_composition_supervisor_backend().expect("initialize supervisor");
    let identity = current_composition_process_identity().expect("supervisor identity");
    assert_eq!(identity.process_id, std::process::id());
    let nonce = new_composition_run_nonce();
    let attempt_id = new_supervised_composition_attempt_id(&input, &nonce);
    let observed_attempt_id = attempt_id.clone();
    let observed_state = input.state_dir.clone();
    let observe_completed = |worktree: &Path| {
        observe_only_completed_fixture(&observed_state, &observed_attempt_id, worktree)
    };
    let relative_nodes = input
        .commands
        .iter()
        .filter(|command| command.program == RELATIVE_CHECK)
        .map(|command| command.node_id.clone())
        .collect::<Vec<_>>();
    let approved_bytes = (!relative_nodes.is_empty()).then(|| {
        read_bound_fixture(
            &input.repository_root,
            &input.repository_root.join(RELATIVE_CHECK),
        )
        .expect("admitted relative fixture")
    });
    let gate_state = input.state_dir.clone();
    let gate_attempt_id = attempt_id.clone();
    let start_gate: ProcessStartGate = Arc::new(move |node, spawn| {
        if relative_nodes
            .iter()
            .any(|relative_node| relative_node == node)
        {
            let bytes = fs::read(attempt_record_path(&gate_state, &gate_attempt_id))
                .map_err(|error| error.to_string())?;
            let attempt: CompositionAttempt =
                serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
            let worktree = PathBuf::from(&attempt.isolated_worktree);
            if read_bound_fixture(&worktree, &worktree.join(RELATIVE_CHECK))?
                != *approved_bytes
                    .as_ref()
                    .ok_or("missing fixture executable")?
            {
                return Err("controlled fixture executable mismatch".into());
            }
        }
        spawn()
    });
    let snapshot = composition_target_snapshot_digest(&input).expect("target snapshot");
    let receipt = CompositionSupervisorReceipt {
        schema_version: 1,
        backend,
        attempt_id: attempt_id.clone(),
        run_nonce: nonce,
        generation: 1,
        registered_scope: None,
        owner: identity.clone(),
        supervisor: identity,
        linux_boot_id: composition_linux_boot_id().expect("boot identity"),
        environment_digest: Digest::sha256_bytes(b"test supervisor environment"),
        runtime_version: input.binding.verifier.runtime_version.clone(),
        runtime_digest: input.binding.verifier.runtime_digest.clone(),
        repository_id: input.binding.repository_id.clone(),
        target_sha: input.binding.target_sha.clone(),
        snapshot_digest: snapshot,
        command_plan_digest: composition_commands_digest(&input.commands),
        input_environment_digest: composition_input_environment_digest(&input),
        execution_records_digest: execution_records_digest(&[]),
        descendants_reaped_to_echild: false,
    };
    let result = run_composition_inner_with_observer(
        input,
        Some(std::sync::Arc::new(|_, accept| accept())),
        Some(start_gate),
        Some(receipt),
        Some(attempt_id),
        CompositionObservationHooks {
            parent_catalog_loader: None,
            observe_worktree_process: &observe_completed,
            reap_owned_descendants: &reap_composition_supervisor_descendants,
            final_observation: FinalWorktreeObservation::Real,
        },
    )
    .map_err(|error| error.to_string());
    fs::write(
        output_path,
        serde_json::to_vec(&result).expect("encode result"),
    )
    .expect("write child result");
}

fn supervised_seed(input: &CompositionInput) -> CompositionAttempt {
    supervised_seed_with_environment(input, None)
}

fn supervised_seed_with_environment(
    input: &CompositionInput,
    flavor: Option<&str>,
) -> CompositionAttempt {
    let attempt = supervised_run_with_environment(input, flavor);
    assert!(
        is_reusable_terminal_attempt(&attempt),
        "seed must be reusable"
    );
    attempt
}

fn supervised_run_with_environment(
    input: &CompositionInput,
    flavor: Option<&str>,
) -> CompositionAttempt {
    supervised_run_with_options(input, flavor, None, None)
}

fn supervised_run_with_options(
    input: &CompositionInput,
    flavor: Option<&str>,
    home: Option<&Path>,
    hostile_path: Option<&Path>,
) -> CompositionAttempt {
    let io = Fixture::new();
    let input_path = io.0.join("input.json");
    let output_path = io.0.join("output.json");
    fs::write(
        &input_path,
        serde_json::to_vec(input).expect("encode input"),
    )
    .expect("write child input");
    let mut command = Command::new(std::env::current_exe().expect("test executable"));
    command
        .args([
            "--exact",
            "composition::macos_observation_path_tests::owned_supervisor_child",
        ])
        .env("COCKPIT_MAC_TEST_INPUT", &input_path)
        .env("COCKPIT_MAC_TEST_OUTPUT", &output_path);
    if input
        .commands
        .iter()
        .any(|command| matches!(command.program.as_str(), RELATIVE_CHECK | "cargo"))
    {
        command.env(
            "COCKPIT_MAC_TEST_FIXTURE_COMPILER",
            native_composition_fixtures::compiler(),
        );
    }
    if let Some(flavor) = flavor {
        command.env("COMPOSITION_EXTERNAL_FLAVOR", flavor);
        command.env("COCKPIT_MAC_TEST_EXPECTED_FLAVOR", flavor);
    }
    if let Some(home) = home {
        command
            .env("HOME", home)
            .env("COCKPIT_MAC_TEST_EXPECTED_HOME", home)
            .env_remove("CARGO_HOME")
            .env_remove("RUSTUP_HOME");
    }
    if let Some(hostile_path) = hostile_path {
        command
            .env("PATH", hostile_path)
            .env("COCKPIT_MAC_TEST_EXPECTED_HOSTILE_PATH", hostile_path)
            .env("RUSTUP_TOOLCHAIN", "missing-runtime-toolchain")
            .env("RUSTFLAGS", "--runtime-must-not-inherit-this");
    }
    let mut child = command.spawn().expect("spawn owned supervisor");
    let deadline = Instant::now() + Duration::from_secs(60);
    let status = loop {
        match child.try_wait().expect("wait for owned supervisor") {
            Some(status) => break status,
            None if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            None => {
                child.kill().expect("stop exact owned supervisor");
                child.wait().expect("reap exact owned supervisor");
                panic!("owned supervisor exceeded deadline");
            }
        }
    };
    assert!(status.success(), "owned supervisor failed: {status}");
    if flavor.is_some() {
        assert_eq!(
            fs::read(output_path.with_extension("json.environment-observed"))
                .expect("child observed the inherited environment"),
            b"matched"
        );
    }
    if home.is_some() {
        assert_eq!(
            fs::read(output_path.with_extension("json.home-observed"))
                .expect("child observed isolated home"),
            b"matched"
        );
    }
    if hostile_path.is_some() {
        assert_eq!(
            fs::read(output_path.with_extension("json.hostile-observed"))
                .expect("child observed hostile environment"),
            b"matched"
        );
    }
    let result: Result<CompositionAttempt, String> =
        serde_json::from_slice(&fs::read(output_path).expect("child result"))
            .expect("decode result");
    result.expect("supervised attempt")
}

#[test]
fn coherent_receipt_requires_complete_untampered_attempt() {
    let (_repository, _state, input) = case();
    let attempt = supervised_seed(&input);
    assert!(attempt.is_coherent_successful_terminal());
    let mut missing = attempt.clone();
    missing.supervisor_receipt = None;
    assert!(!missing.is_coherent_successful_terminal());
    let mut deferred = attempt.clone();
    deferred.cleanup_disposition = CompositionCleanupDisposition::Deferred;
    assert!(!deferred.is_coherent_successful_terminal());
    let mut tampered = attempt;
    tampered.execution_records[0].stdout.push_str("tampered");
    assert!(!tampered.is_coherent_successful_terminal());
}

#[test]
fn controlled_observer_rejects_unproved_child_or_other_worktree() {
    let (_repository, _state, input) = case();
    let first = supervised_seed(&input);
    let synthetic_state = Fixture::new();
    let path = attempt_record_path(&synthetic_state.0, &first.attempt_id);
    let mut incomplete = first.clone();
    incomplete.execution_records[0].exit_code = None;
    incomplete.execution_records[0].termination_signal = None;
    fs::write(
        &path,
        serde_json::to_vec(&incomplete).expect("synthetic attempt"),
    )
    .expect("write synthetic attempt");
    assert!(
        observe_only_completed_fixture(
            &synthetic_state.0,
            &first.attempt_id,
            Path::new(&first.isolated_worktree)
        )
        .is_err()
    );
    fs::write(
        &path,
        serde_json::to_vec(&first).expect("completed attempt"),
    )
    .expect("write completed attempt");
    assert!(
        observe_only_completed_fixture(
            &synthetic_state.0,
            &first.attempt_id,
            Path::new("/different-worktree")
        )
        .is_err()
    );
    let mut timed_out = first.clone();
    timed_out.execution_records[0].timed_out = true;
    fs::write(
        &path,
        serde_json::to_vec(&timed_out).expect("timed-out attempt"),
    )
    .expect("write timed-out attempt");
    assert!(
        observe_only_completed_fixture(
            &synthetic_state.0,
            &first.attempt_id,
            Path::new(&first.isolated_worktree)
        )
        .is_err()
    );
    let mut contradictory = first.clone();
    contradictory.execution_records[0].termination_signal = Some(2);
    fs::write(
        &path,
        serde_json::to_vec(&contradictory).expect("contradictory exit"),
    )
    .expect("write record");
    assert!(
        observe_only_completed_fixture(
            &synthetic_state.0,
            &first.attempt_id,
            Path::new(&first.isolated_worktree)
        )
        .is_err()
    );
    let mut reused_and_spawned = first.clone();
    reused_and_spawned.execution_records[0].reused = true;
    fs::write(
        &path,
        serde_json::to_vec(&reused_and_spawned).expect("contradictory reuse"),
    )
    .expect("write record");
    assert!(
        observe_only_completed_fixture(
            &synthetic_state.0,
            &first.attempt_id,
            Path::new(&first.isolated_worktree)
        )
        .is_err()
    );
    let mut wrong_count = first.clone();
    wrong_count.processes_spawned += 1;
    fs::write(
        &path,
        serde_json::to_vec(&wrong_count).expect("wrong count"),
    )
    .expect("write record");
    assert!(
        observe_only_completed_fixture(
            &synthetic_state.0,
            &first.attempt_id,
            Path::new(&first.isolated_worktree)
        )
        .is_err()
    );
    let mut unknown = first.clone();
    unknown.owned_tree_termination_unknown = true;
    fs::write(
        &path,
        serde_json::to_vec(&unknown).expect("unknown cleanup"),
    )
    .expect("write record");
    assert!(
        observe_only_completed_fixture(
            &synthetic_state.0,
            &first.attempt_id,
            Path::new(&first.isolated_worktree)
        )
        .is_err()
    );
}

#[test]
fn inherited_environment_is_excluded_across_supervisor_reuse() {
    let (_repository, state, mut input) = case();
    input.commands[0].input_paths = vec!["README.md".into()];
    input.commands[0].program = "env".into();
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_seed_with_environment(&input, Some("one"));
    let second = supervised_seed_with_environment(&input, Some("two"));
    assert_eq!(first.processes_spawned, 1);
    assert_eq!(second.processes_spawned, 0);
    assert!(second.execution_records[0].reused);
    assert_ne!(
        first
            .supervisor_receipt
            .as_ref()
            .expect("first receipt")
            .run_nonce,
        second
            .supervisor_receipt
            .as_ref()
            .expect("second receipt")
            .run_nonce,
    );
    for attempt in [&first, &second] {
        assert!(
            !attempt.execution_records[0]
                .stdout
                .contains("COMPOSITION_EXTERNAL_FLAVOR")
        );
        let persisted: CompositionAttempt = serde_json::from_slice(
            &fs::read(attempt_record_path(&state.0, &attempt.attempt_id)).expect("attempt record"),
        )
        .expect("decode attempt");
        assert_eq!(&persisted, attempt);
    }
}

#[test]
fn identical_inputs_reuse_the_recorded_predecessor() {
    let (_repository, _state, mut input) = case();
    input.commands[0].input_paths = vec!["README.md".into()];
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_seed(&input);
    let second = supervised_seed(&input);
    assert_eq!(first.processes_spawned, 1);
    assert_eq!(second.processes_spawned, 0);
    assert!(!second.execution_records[0].spawned);
    assert!(second.execution_records[0].reused);
    assert_eq!(
        second.execution_records[0]
            .predecessor_attempt_id
            .as_deref(),
        Some(first.attempt_id.as_str())
    );
}

#[test]
fn classification_stays_unknown_without_runtime_observation() {
    let (_repository, _state, mut input) = case();
    input.commands[0].input_paths = vec!["README.md".into()];
    input.reusable_node_ids.push("safe-noop".into());
    let attempt = supervised_seed(&input);
    assert_eq!(
        classify_reuse(&attempt, &input).kind,
        ReuseDecisionKind::Unknown
    );
    input.commands[0].program = "false".into();
    input.identity.command_digest = composition_commands_digest(&input.commands);
    assert_eq!(
        classify_reuse(&attempt, &input).kind,
        ReuseDecisionKind::Unknown
    );
}

#[test]
fn changed_admission_denies_reuse_without_starting_a_process() {
    let (_repository, state, mut input) = case();
    input.commands[0].input_paths = vec!["README.md".into()];
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_seed(&input);
    assert_eq!(first.processes_spawned, 1);
    let checked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let checked_by_gate = Arc::clone(&checked);
    let admission: ProcessAdmissionCheck = Arc::new(move |_, _| {
        checked_by_gate.store(true, Ordering::SeqCst);
        Err("coordination_safely_paused:late-request".into())
    });
    let start: ProcessStartGate = Arc::new(|_, _| Err("reused node must not start".into()));
    let attempt_id = new_attempt_id(&input, now_unix_nanos());
    let observe = |worktree: &Path| observe_only_completed_fixture(&state.0, &attempt_id, worktree);
    let blocked = run_composition_inner_with_observer(
        input,
        Some(admission),
        Some(start),
        None,
        Some(attempt_id.clone()),
        CompositionObservationHooks {
            parent_catalog_loader: None,
            observe_worktree_process: &observe,
            reap_owned_descendants: &|| panic!("no supervisor receipt"),
            final_observation: FinalWorktreeObservation::Real,
        },
    )
    .expect("persist denied reuse");
    assert!(checked.load(Ordering::SeqCst));
    assert!(!blocked.passed);
    assert_eq!(blocked.processes_spawned, 0);
    assert!(blocked.execution_records.is_empty());
    assert_eq!(
        blocked.failure.as_deref(),
        Some("composition_reuse_not_admitted:safe-noop:coordination_safely_paused:late-request")
    );
}

#[test]
fn changed_command_only_reexecutes_the_changed_node() {
    let (_repository, _state, mut input) = case();
    input.commands[0].input_paths = vec!["README.md".into()];
    let mut changed = input.commands[0].clone();
    changed.node_id = "changed".into();
    input.commands.push(changed);
    input.reusable_node_ids = vec!["safe-noop".into(), "changed".into()];
    let first = supervised_seed(&input);
    assert_eq!(first.processes_spawned, 2);
    input.commands[1].program = "false".into();
    let second = supervised_run_with_environment(&input, None);
    assert!(!second.passed);
    assert_eq!(second.processes_spawned, 1);
    assert!(second.execution_records[0].reused);
    assert!(second.execution_records[1].spawned);
    assert!(!second.execution_records[1].passed);
    assert_eq!(second.execution_records[1].exit_code, Some(1));
    assert!(!second.execution_records[1].timed_out);
    assert_eq!(second.execution_records[1].termination_signal, None);
}

#[test]
fn command_environment_change_invalidates_reuse() {
    let (repository, _state, mut input) = case();
    install_native_harness(&repository, &mut input, &FLAVOR_ARGS);
    input.commands[0].input_paths = vec!["README.md".into()];
    input.commands[0]
        .environment
        .insert("COMPOSITION_FLAVOR".into(), "one".into());
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_seed(&input);
    assert_eq!(first.processes_spawned, 1);
    input.commands[0]
        .environment
        .insert("COMPOSITION_FLAVOR".into(), "two".into());
    let second = supervised_run_with_environment(&input, None);
    assert!(!second.passed);
    assert_eq!(second.processes_spawned, 1);
    assert!(second.execution_records[0].spawned);
    assert!(!second.execution_records[0].reused);
    assert!(!second.execution_records[0].passed);
    assert_eq!(second.execution_records[0].exit_code, Some(1));
    assert!(!second.execution_records[0].timed_out);
    assert_eq!(second.execution_records[0].termination_signal, None);
}

#[test]
fn historical_schema_is_preserved_but_not_reused() {
    let (_repository, state, mut input) = case();
    input.commands[0].input_paths = vec!["README.md".into()];
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_seed(&input);
    let path = attempt_record_path(&state.0, &first.attempt_id);
    let mut legacy: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("seed")).expect("seed JSON");
    legacy["schemaVersion"] = serde_json::json!(1);
    let old_bytes = serde_json::to_vec_pretty(&legacy).expect("legacy JSON");
    fs::write(&path, &old_bytes).expect("write legacy record");
    let second = supervised_seed(&input);
    assert_eq!(second.processes_spawned, 1);
    assert!(!second.execution_records[0].reused);
    assert_eq!(fs::read(path).expect("preserved legacy record"), old_bytes);
}

#[test]
fn failed_attempts_are_append_only_and_not_reused() {
    let (repository, state, mut input) = case();
    install_native_harness(&repository, &mut input, &EXIT17_ARGS);
    input.commands[0].input_paths = vec!["README.md".into()];
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_run_with_environment(&input, None);
    assert!(!first.passed);
    assert_eq!(first.execution_outcome, CompositionExecutionOutcome::Failed);
    assert_eq!(
        first.cleanup_disposition,
        CompositionCleanupDisposition::Cleaned
    );
    assert!(!first.owned_tree_termination_unknown);
    assert_eq!(first.execution_records[0].exit_code, Some(17));
    assert!(!first.execution_records[0].timed_out);
    assert_eq!(first.execution_records[0].termination_signal, None);
    let first_path = attempt_record_path(&state.0, &first.attempt_id);
    let first_bytes = fs::read(&first_path).expect("first attempt");
    let second = supervised_run_with_environment(&input, None);
    assert_eq!(second.execution_records[0].exit_code, Some(17));
    assert_ne!(first.attempt_id, second.attempt_id);
    assert_eq!(
        fs::read(first_path).expect("preserved first attempt"),
        first_bytes
    );
    assert!(attempt_record_path(&state.0, &second.attempt_id).is_file());
    assert_eq!(
        classify_reuse(&first, &input).kind,
        ReuseDecisionKind::Unknown
    );
    input.identity.interface_digest = Digest::sha256_bytes(b"changed interface");
    assert_eq!(
        classify_reuse(&first, &input).kind,
        ReuseDecisionKind::Unknown
    );
    assert_eq!(second.processes_spawned, 1);
    assert!(!second.execution_records[0].reused);
}

#[test]
fn tampered_failed_attempt_cannot_become_reusable() {
    let (_repository, state, mut input) = case();
    input.commands[0].program = "false".into();
    input.commands[0].input_paths = vec!["README.md".into()];
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_run_with_environment(&input, None);
    assert!(!first.passed);
    assert_eq!(first.execution_outcome, CompositionExecutionOutcome::Failed);
    assert_eq!(
        first.cleanup_disposition,
        CompositionCleanupDisposition::Cleaned
    );
    assert!(!first.owned_tree_termination_unknown);
    assert_eq!(first.execution_records[0].exit_code, Some(1));
    assert!(!first.execution_records[0].timed_out);
    assert_eq!(first.execution_records[0].termination_signal, None);
    let path = attempt_record_path(&state.0, &first.attempt_id);
    let mut persisted: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("first attempt")).expect("attempt JSON");
    persisted["executionRecords"][0]["passed"] = serde_json::json!(true);
    fs::write(
        &path,
        serde_json::to_vec_pretty(&persisted).expect("tampered JSON"),
    )
    .expect("tamper fixture");
    let second = supervised_run_with_environment(&input, None);
    assert!(!second.passed);
    assert_eq!(second.processes_spawned, 1);
    assert!(second.execution_records[0].spawned);
    assert!(!second.execution_records[0].reused);
    assert_eq!(second.execution_records[0].exit_code, Some(1));
}

#[test]
fn controlled_observation_preserves_signal_and_cleanup_evidence() {
    let (repository, state, mut input) = case();
    install_native_harness(
        &repository,
        &mut input,
        &crate::macos_native_test_process::SIGINT_ARGS,
    );
    input.commands[0].input_paths = vec!["README.md".into()];
    let attempt = supervised_run_with_environment(&input, None);
    assert!(!attempt.passed);
    assert_eq!(
        attempt.execution_outcome,
        CompositionExecutionOutcome::Failed
    );
    assert!(attempt.execution_evidence_complete);
    assert_eq!(
        attempt.failure.as_deref(),
        Some("command_interrupted:signal=2")
    );
    assert_eq!(attempt.processes_spawned, 1);
    assert_eq!(attempt.execution_records[0].termination_signal, Some(2));
    assert!(!attempt.execution_records[0].reused);
    let receipt = attempt
        .supervisor_receipt
        .as_ref()
        .expect("supervisor receipt");
    assert_eq!(receipt.attempt_id, attempt.attempt_id);
    assert_eq!(attempt.owner_pid, Some(receipt.supervisor.process_id));
    assert_eq!(receipt.owner, receipt.supervisor);
    assert!(!attempt.owned_tree_termination_unknown);
    assert_eq!(
        attempt.cleanup_disposition,
        CompositionCleanupDisposition::Cleaned
    );
    assert!(
        attempt
            .cleanup
            .as_ref()
            .is_some_and(|cleanup| cleanup.attempted && cleanup.removed && cleanup.error.is_none())
    );
    assert!(!Path::new(&attempt.isolated_worktree).exists());
    let durable: CompositionAttempt = serde_json::from_slice(
        &fs::read(attempt_record_path(&state.0, &attempt.attempt_id)).expect("durable attempt"),
    )
    .expect("decode attempt");
    assert_eq!(durable, attempt);
}

#[test]
fn missing_schema_is_preserved_but_not_reused() {
    let (_repository, state, mut input) = case();
    input.commands[0].input_paths = vec!["README.md".into()];
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_seed(&input);
    let path = attempt_record_path(&state.0, &first.attempt_id);
    let mut old: serde_json::Value =
        serde_json::from_slice(&fs::read(&path).expect("seed")).expect("seed JSON");
    old.as_object_mut()
        .expect("record object")
        .remove("schemaVersion");
    let old_bytes = serde_json::to_vec_pretty(&old).expect("historical JSON");
    fs::write(&path, &old_bytes).expect("write historical record");
    let second = supervised_seed(&input);
    assert_eq!(second.processes_spawned, 1);
    assert!(!second.execution_records[0].reused);
    assert_eq!(
        fs::read(path).expect("preserved historical record"),
        old_bytes
    );
}

#[test]
fn legacy_filename_remains_readable_and_preserved() {
    let (_repository, state, mut input) = case();
    input.commands[0].input_paths = vec!["README.md".into()];
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_seed(&input);
    let portable = attempt_record_path(&state.0, &first.attempt_id);
    let legacy = state.0.join(format!("{}.json", first.attempt_id));
    let old_bytes = fs::read(&portable).expect("seed bytes");
    fs::rename(portable, &legacy).expect("rename to historical filename");
    let second = supervised_seed(&input);
    assert_eq!(second.processes_spawned, 0);
    assert!(second.execution_records[0].reused);
    assert_eq!(
        fs::read(legacy).expect("preserved legacy record"),
        old_bytes
    );
    assert!(attempt_record_path(&state.0, &second.attempt_id).is_file());
}

#[test]
fn symlinked_parent_read_set_is_not_reused() {
    use std::os::unix::fs::symlink;
    let (repository, _state, mut input) = case();
    let external = Fixture::new();
    fs::write(external.0.join("input.txt"), "external bytes\n").expect("external input");
    symlink(&external.0, repository.0.join("linked")).expect("linked parent");
    repository.git(&["add", "linked"]);
    repository.git(&["commit", "-qm", "add linked input"]);
    let head = repository.git(&["rev-parse", "HEAD"]);
    input.binding.target_sha = head.clone();
    input.binding.participant_heads = vec![head.clone(), head];
    input.commands[0].program = "cat".into();
    input.commands[0].args = vec!["linked/input.txt".into()];
    input.commands[0].input_paths = vec!["linked/input.txt".into()];
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_seed(&input);
    let second = supervised_seed(&input);
    assert_eq!(first.processes_spawned, 1);
    assert_eq!(second.processes_spawned, 1);
    assert!(second.execution_records[0].spawned);
    assert!(!second.execution_records[0].reused);
}

#[test]
fn unbounded_read_reexecutes_while_independent_node_reuses() {
    let (_repository, _state, mut input) = case();
    let external = Fixture::new();
    let source = external.0.join("source.txt");
    fs::write(&source, "version-one\n").expect("external input");
    input.commands[0].program = "cat".into();
    input.commands[0].args = vec![source.to_str().expect("UTF-8 path").into()];
    input.commands[0].input_paths = vec!["README.md".into()];
    let mut independent = input.commands[0].clone();
    independent.node_id = "independent".into();
    independent.program = "true".into();
    independent.args.clear();
    input.commands.push(independent);
    input.reusable_node_ids = vec!["safe-noop".into(), "independent".into()];
    let unchanged = serde_json::to_vec(&input).expect("input JSON");
    let first = supervised_seed(&input);
    fs::write(source, "version-two\n").expect("change external input");
    assert_eq!(serde_json::to_vec(&input).expect("input JSON"), unchanged);
    let second = supervised_seed(&input);
    assert_eq!(first.processes_spawned, 2);
    assert_eq!(second.processes_spawned, 1);
    assert!(second.execution_records[0].spawned);
    assert!(!second.execution_records[0].reused);
    assert_eq!(first.execution_records[0].stdout, "version-one\n");
    assert_eq!(second.execution_records[0].stdout, "version-two\n");
    assert!(second.execution_records[1].reused);
    assert_eq!(second.execution_records[1].node_id, "independent");
}

#[test]
fn relative_executable_identity_tracks_isolated_worktree_bytes() {
    use native_composition_fixtures::{Action, install};
    let (repository, _state, mut input) = case();
    let executable = repository.0.join(RELATIVE_CHECK);
    fs::create_dir_all(executable.parent().expect("tools directory")).expect("mkdir");
    install(&executable, Action::Success);
    let linked = executable.with_extension("link");
    std::os::unix::fs::symlink(&executable, &linked).expect("same-bytes executable symlink");
    assert!(read_bound_fixture(&repository.0, &linked).is_err());
    fs::remove_file(linked).expect("remove private executable symlink");
    repository.git(&["add", "--", RELATIVE_CHECK]);
    repository.git(&["commit", "-qm", "add executable"]);
    let head = repository.git(&["rev-parse", "HEAD"]);
    input.binding.target_sha = head.clone();
    input.binding.participant_heads = vec![head.clone(), head];
    input.commands[0].program = RELATIVE_CHECK.into();
    input.commands[0].input_paths = vec!["README.md".into()];
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_seed(&input);
    assert_ne!(
        first.identity.toolchain_digest,
        CompositionIdentity::default().toolchain_digest
    );
    install(&executable, Action::Failure);
    repository.git(&["add", "--", RELATIVE_CHECK]);
    repository.git(&["commit", "-qm", "change executable"]);
    let head = repository.git(&["rev-parse", "HEAD"]);
    input.binding.target_sha = head.clone();
    input.binding.participant_heads = vec![head.clone(), head];
    let second = supervised_run_with_environment(&input, None);
    assert!(!second.passed);
    assert_eq!(second.processes_spawned, 1);
    assert_eq!(second.execution_records[0].exit_code, Some(19));
    assert!(!second.execution_records[0].timed_out);
    assert_eq!(second.execution_records[0].termination_signal, None);
    assert_ne!(
        second.identity.toolchain_digest,
        first.identity.toolchain_digest
    );
}

#[test]
fn installed_toolchain_change_reexecutes_without_changing_input() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let (_repository, _state, mut input) = case();
    let home = Fixture::new();
    let proxy_dir = home.0.join(".cargo/bin");
    fs::create_dir_all(&proxy_dir).expect("proxy directory");
    let rustup = proxy_dir.join("rustup");
    fs::write(&rustup, "#!/bin/sh\nexit 0\n").expect("rustup proxy");
    fs::set_permissions(&rustup, fs::Permissions::from_mode(0o755)).expect("chmod proxy");
    symlink("rustup", proxy_dir.join("cargo")).expect("cargo proxy");
    let name = "stable-x86_64-unknown-linux-gnu";
    let toolchain = home.0.join(".rustup/toolchains").join(name);
    fs::create_dir_all(toolchain.join("bin")).expect("toolchain bin");
    fs::write(toolchain.join("bin/cargo"), b"cargo-v1").expect("cargo identity");
    fs::write(toolchain.join("bin/rustc"), b"rustc-v1").expect("rustc identity");
    let rustlib = toolchain.join("lib/rustlib");
    fs::create_dir_all(&rustlib).expect("rustlib");
    fs::write(rustlib.join("components"), b"rustc\nrust-std\n").expect("components");
    fs::write(rustlib.join(format!("manifest-{name}")), b"toolchain-v1").expect("manifest");
    fs::write(home.0.join(".rustup/settings.toml"), "default_host_tuple = \"x86_64-unknown-linux-gnu\"\ndefault_toolchain = \"stable\"\n[overrides]\n").expect("settings");
    input.commands[0].input_paths = vec!["README.md".into()];
    input.reusable_node_ids.push("safe-noop".into());
    let unchanged = serde_json::to_vec(&input).expect("input JSON");
    let first = supervised_run_with_options(&input, None, Some(&home.0), None);
    assert!(is_reusable_terminal_attempt(&first));
    assert_eq!(first.processes_spawned, 1);
    fs::write(toolchain.join("bin/rustc"), b"rustc-v2").expect("change rustc");
    assert_eq!(serde_json::to_vec(&input).expect("input JSON"), unchanged);
    let second = supervised_run_with_options(&input, None, Some(&home.0), None);
    assert!(is_reusable_terminal_attempt(&second));
    assert_eq!(second.processes_spawned, 1);
    assert!(second.execution_records[0].spawned);
    assert!(second.execution_records[0].passed);
    assert_eq!(second.execution_records[0].exit_code, Some(0));
    assert!(!second.execution_records[0].timed_out);
    assert_eq!(second.execution_records[0].termination_signal, None);
    assert!(!second.execution_records[0].reused);
    assert_ne!(
        first.identity.toolchain_digest,
        second.identity.toolchain_digest
    );
}

#[test]
fn inherited_path_cannot_replace_trusted_cargo() {
    use native_composition_fixtures::{Action, install};
    let (_repository, state, mut input) = case();
    let home = Fixture::new();
    let fake_bin = Fixture::new();
    let trusted_bin = home.0.join(".cargo/bin");
    fs::create_dir_all(&trusted_bin).expect("trusted bin");
    let fake_marker = state.0.join("fake-ran");
    let trusted_marker = state.0.join("trusted-ran");
    let fake = fake_bin.0.join("cargo");
    install(&fake, Action::ForgedCargo(fake_marker.clone()));
    assert!(Command::new(&fake).status().expect("probe fake").success());
    assert!(fake_marker.exists());
    assert_eq!(fs::read(&fake_marker).expect("forged bytes"), b"forged");
    fs::remove_file(&fake_marker).expect("reset fake marker");
    let trusted = trusted_bin.join("cargo");
    install(&trusted, Action::TrustedCargo(trusted_marker.clone()));
    for (key, exit_code) in [("RUSTUP_TOOLCHAIN", 41), ("RUSTFLAGS", 42)] {
        assert_eq!(
            Command::new(&trusted)
                .env_remove("RUSTUP_TOOLCHAIN")
                .env_remove("RUSTFLAGS")
                .env(key, "")
                .status()
                .expect("probe trusted cargo environment check")
                .code(),
            Some(exit_code)
        );
        assert!(!trusted_marker.exists());
    }
    let mut paths = vec![fake_bin.0.clone()];
    paths.extend(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    ));
    let hostile = std::env::join_paths(paths).expect("hostile path");
    input.commands[0].program = "cargo".into();
    input.commands[0].args = vec!["--version".into()];
    input.commands[0].input_paths = vec!["README.md".into()];
    let accepted =
        supervised_run_with_options(&input, None, Some(&home.0), Some(Path::new(&hostile)));
    assert!(accepted.passed);
    assert_eq!(accepted.processes_spawned, 1);
    assert!(trusted_marker.exists());
    assert_eq!(
        fs::read(&trusted_marker).expect("trusted bytes"),
        b"trusted"
    );
    assert!(!fake_marker.exists());
    fs::remove_file(&trusted_marker).expect("reset trusted marker");
    input.commands[0].environment.insert(
        "RUSTUP_TOOLCHAIN".into(),
        "missing-runtime-toolchain".into(),
    );
    let rejected =
        supervised_run_with_options(&input, None, Some(&home.0), Some(Path::new(&hostile)));
    assert!(!rejected.passed);
    assert_eq!(
        rejected.failure.as_deref(),
        Some("unbound_runtime_environment_override")
    );
    assert_eq!(rejected.processes_spawned, 0);
    assert!(!trusted_marker.exists());
    assert!(!fake_marker.exists());
}

#[test]
fn cache_acceptance_excludes_concurrent_pause_write() {
    use std::sync::{Arc, mpsc};
    let (_repository, state, mut input) = case();
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_seed(&input);
    assert_eq!(first.processes_spawned, 1);
    let attempt_id = new_attempt_id(&input, now_unix_nanos());
    let record_path = attempt_record_path(&state.0, &attempt_id);
    let events = Arc::new(Mutex::new(Vec::new()));
    let acceptance_events = Arc::clone(&events);
    let paused = Arc::new(Mutex::new(false));
    let check_paused = Arc::clone(&paused);
    let (checked_tx, checked_rx) = mpsc::channel();
    let (resume_tx, resume_rx) = mpsc::channel();
    let resume_rx = Mutex::new(resume_rx);
    let admission: ProcessAdmissionCheck = Arc::new(move |_, accept| {
        let pause_state = check_paused.lock().expect("pause state");
        if *pause_state {
            return Err("coordination_safely_paused:late-request".into());
        }
        checked_tx.send(()).expect("signal checked admission");
        resume_rx
            .lock()
            .expect("resume lock")
            .recv_timeout(Duration::from_secs(30))
            .expect("resume");
        accept()?;
        let durable: CompositionAttempt =
            serde_json::from_slice(&fs::read(&record_path).map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?;
        if !durable.execution_records.iter().any(|record| record.reused) {
            return Err("accepted reuse was not persisted while admission was held".into());
        }
        acceptance_events.lock().expect("events").push("accepted");
        Ok(())
    });
    let gate: ProcessStartGate =
        Arc::new(|_, _| Err("start gate must not run for reused node".into()));
    let (runner_done_tx, runner_done_rx) = mpsc::channel();
    let observed_state = state.0.clone();
    let runner = std::thread::spawn(move || {
        let observe = |worktree: &Path| {
            observe_only_completed_fixture(&observed_state, &attempt_id, worktree)
        };
        let result = run_composition_inner_with_observer(
            input,
            Some(admission),
            Some(gate),
            None,
            Some(attempt_id.clone()),
            CompositionObservationHooks {
                parent_catalog_loader: None,
                observe_worktree_process: &observe,
                reap_owned_descendants: &|| panic!("no current supervisor receipt"),
                final_observation: FinalWorktreeObservation::Real,
            },
        );
        runner_done_tx.send(()).expect("signal runner completion");
        result.expect("record reused attempt")
    });
    checked_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("reuse admission checked");
    let pause_writer_state = Arc::clone(&paused);
    let pause_events = Arc::clone(&events);
    let (attempting_tx, attempting_rx) = mpsc::channel();
    let (writer_done_tx, writer_done_rx) = mpsc::channel();
    let pause_writer = std::thread::spawn(move || {
        attempting_tx.send(()).expect("signal pause attempt");
        *pause_writer_state.lock().expect("pause state") = true;
        pause_events.lock().expect("events").push("paused");
        writer_done_tx.send(()).expect("signal writer completion");
    });
    attempting_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("pause writer starts");
    assert!(matches!(
        paused.try_lock(),
        Err(std::sync::TryLockError::WouldBlock)
    ));
    resume_tx.send(()).expect("resume acceptance");
    runner_done_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("runner completion");
    writer_done_rx
        .recv_timeout(Duration::from_secs(30))
        .expect("writer completion");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !runner.is_finished() || !pause_writer.is_finished() {
        assert!(Instant::now() < deadline, "test threads did not finish");
        std::thread::sleep(Duration::from_millis(10));
    }
    let attempt = runner.join().expect("composition worker");
    pause_writer.join().expect("pause writer");
    assert!(
        attempt.passed,
        "cache acceptance should finish: {:?}",
        attempt.failure
    );
    assert!(attempt.execution_records[0].reused);
    assert!(*paused.lock().expect("pause state"));
    assert_eq!(*events.lock().expect("events"), vec!["accepted", "paused"]);
    let persisted: CompositionAttempt = serde_json::from_slice(
        &fs::read(attempt_record_path(&state.0, &attempt.attempt_id)).expect("attempt record"),
    )
    .expect("decode attempt");
    assert_eq!(persisted, attempt);
}

#[test]
fn changed_upstream_reexecutes_only_transitive_dependents() {
    let (repository, state, mut input) = case();
    let base = repository.git(&["rev-parse", "HEAD"]);
    repository.git(&["checkout", "-qb", "provider"]);
    fs::write(repository.0.join("api.txt"), "api-v1\n").expect("api input");
    fs::write(repository.0.join("docs.txt"), "docs-stable\n").expect("docs input");
    repository.git(&["add", "."]);
    repository.git(&["commit", "-qm", "provider-v1"]);
    let first_head = repository.git(&["rev-parse", "HEAD"]);
    repository.git(&["checkout", "-q", "main"]);
    let command = |node: &str, program: &str, args: &[&str]| CompositionCommand {
        node_id: node.into(),
        program: program.into(),
        args: args.iter().map(|arg| (*arg).into()).collect(),
        depends_on: Vec::new(),
        environment: Default::default(),
        input_paths: Vec::new(),
        covered_scenarios: Vec::new(),
        covered_constraints: Vec::new(),
    };
    let mut source = command("source", "cat", &["api.txt"]);
    source.input_paths = vec!["api.txt".into()];
    let mut consumer = command("consumer", "true", &[]);
    consumer.depends_on = vec!["source".into()];
    let mut transitive = command("transitive", "true", &[]);
    transitive.depends_on = vec!["consumer".into()];
    let mut independent = command("independent", "true", &[]);
    independent.input_paths = vec!["docs.txt".into()];
    input.commands = vec![source, consumer, transitive, independent];
    input.reusable_node_ids = input.commands.iter().map(|c| c.node_id.clone()).collect();
    input.binding.participant_heads = vec![first_head, base.clone()];
    let first = supervised_seed(&input);
    assert_eq!(first.processes_spawned, 4);
    repository.git(&["checkout", "-q", "provider"]);
    fs::write(repository.0.join("api.txt"), "api-v2\n").expect("update api");
    repository.git(&["add", "api.txt"]);
    repository.git(&["commit", "-qm", "provider-api-v2"]);
    let second_head = repository.git(&["rev-parse", "HEAD"]);
    repository.git(&["checkout", "-q", "main"]);
    input.binding.participant_heads = vec![second_head, base];
    let second = supervised_seed(&input);
    assert_eq!(second.processes_spawned, 3);
    for node in ["source", "consumer", "transitive"] {
        let record = second
            .execution_records
            .iter()
            .find(|r| r.node_id == node)
            .unwrap();
        assert!(record.spawned && !record.reused, "{node} must execute");
    }
    let independent = second
        .execution_records
        .iter()
        .find(|r| r.node_id == "independent")
        .unwrap();
    assert!(!independent.spawned && independent.reused);
    let persisted: CompositionAttempt = serde_json::from_slice(
        &fs::read(attempt_record_path(&state.0, &second.attempt_id)).expect("attempt record"),
    )
    .expect("decode attempt");
    assert_eq!(persisted, second);
}

#[test]
fn changed_source_reexecutes_only_its_observers() {
    let (repository, _state, mut input) = case();
    let base = repository.git(&["rev-parse", "HEAD"]);
    repository.git(&["checkout", "-qb", "provider"]);
    fs::write(repository.0.join("api.txt"), "api-v1\n").expect("api input");
    fs::write(repository.0.join("docs.txt"), "docs-stable\n").expect("docs input");
    repository.git(&["add", "."]);
    repository.git(&["commit", "-qm", "provider-v1"]);
    let first_head = repository.git(&["rev-parse", "HEAD"]);
    repository.git(&["checkout", "-q", "main"]);
    let mut api = input.commands[0].clone();
    api.node_id = "api".into();
    api.input_paths = vec!["api.txt".into()];
    let mut docs = api.clone();
    docs.node_id = "docs".into();
    docs.input_paths = vec!["docs.txt".into()];
    input.commands = vec![api, docs];
    input.reusable_node_ids = vec!["api".into(), "docs".into()];
    input.binding.participant_heads = vec![first_head, base.clone()];
    assert_eq!(supervised_seed(&input).processes_spawned, 2);
    repository.git(&["checkout", "-q", "provider"]);
    fs::write(repository.0.join("api.txt"), "api-v2\n").expect("updated api");
    repository.git(&["add", "api.txt"]);
    repository.git(&["commit", "-qm", "provider-v2"]);
    let second_head = repository.git(&["rev-parse", "HEAD"]);
    repository.git(&["checkout", "-q", "main"]);
    input.binding.participant_heads = vec![second_head, base];
    let second = supervised_seed(&input);
    assert_eq!(second.processes_spawned, 1);
    assert!(second.execution_records[0].spawned);
    assert!(!second.execution_records[0].reused);
    assert!(!second.execution_records[1].spawned);
    assert!(second.execution_records[1].reused);
}

#[test]
fn partial_lsof_output_persists_unknown_and_retains_worktree() {
    let (mut fixture, mut state, mut input) = case();
    input.reusable_node_ids.push("safe-noop".into());
    let first = supervised_seed(&input);
    assert!(is_reusable_terminal_attempt(&first));
    let accepted = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let accepted_by_gate = std::sync::Arc::clone(&accepted);
    let observe = |worktree: &Path| {
        let output = Output {
            status: ExitStatus::from_raw(1 << 8),
            stdout: format!("p42\nn{}/file\n", worktree.display()).into_bytes(),
            stderr: Vec::new(),
        };
        inspect_lsof_worktree_output(worktree, &output)
    };
    let attempt = run_composition_inner_with_observer(
        input,
        Some(std::sync::Arc::new(move |_, accept| {
            accept()?;
            accepted_by_gate.store(true, Ordering::SeqCst);
            Ok(())
        })),
        Some(std::sync::Arc::new(|_, _| {
            Err("reused node must not spawn".into())
        })),
        None,
        None,
        CompositionObservationHooks {
            parent_catalog_loader: None,
            observe_worktree_process: &observe,
            reap_owned_descendants: &|| panic!("no supervisor receipt"),
            final_observation: FinalWorktreeObservation::Real,
        },
    )
    .expect("persist unknown observation");
    fixture.1 = true;
    state.1 = true;
    eprintln!(
        "retained synthetic Unknown fixture directories: repository={} state={}",
        fixture
            .0
            .file_name()
            .expect("repository fixture name")
            .to_string_lossy(),
        state
            .0
            .file_name()
            .expect("state fixture name")
            .to_string_lossy(),
    );
    assert!(
        accepted.load(Ordering::SeqCst),
        "reuse must have been accepted"
    );
    assert!(!attempt.passed);
    assert_eq!(
        attempt.failure.as_deref(),
        Some("verifier_process_state_unknown:lsof exited with status Some(1)")
    );
    assert!(attempt.execution_records[0].reused);
    assert!(!is_reusable_terminal_attempt(&attempt));
    assert!(attempt.cleanup.is_none());
    assert_eq!(
        attempt.execution_outcome,
        CompositionExecutionOutcome::Unknown
    );
    assert!(!attempt.execution_evidence_complete);
    assert!(attempt.owned_tree_termination_unknown);
    assert_eq!(
        attempt.cleanup_disposition,
        CompositionCleanupDisposition::Retained
    );
    assert!(Path::new(&attempt.isolated_worktree).is_dir());
    let retained = fs::canonicalize(&attempt.isolated_worktree).expect("retained worktree path");
    let registrations = fixture.git(&["worktree", "list", "--porcelain"]);
    assert!(
        registrations
            .lines()
            .filter_map(|line| line.strip_prefix("worktree "))
            .any(|path| fs::canonicalize(path).is_ok_and(|path| path == retained)),
        "retained worktree must still be registered: {registrations}"
    );
    let persisted: CompositionAttempt = serde_json::from_slice(
        &fs::read(attempt_record_path(&state.0, &attempt.attempt_id)).expect("attempt record"),
    )
    .expect("decode attempt");
    assert_eq!(persisted, attempt);
}
