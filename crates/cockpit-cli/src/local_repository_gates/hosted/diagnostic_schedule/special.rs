use super::*;
use crate::local_repository_gates::hosted::{source_policy_command, workspace_package_command};
use cockpit_verification::composition::OwnerInterruptionGuard;
use std::{fs, num::NonZeroUsize};

struct SpecialTestInputs<'a> {
    source: &'a Path,
    head: &'a str,
    manifest_digest: &'a str,
    cargo: &'a Path,
    cargo_sha256: &'a str,
    runtime: &'a Path,
    runtime_digest: &'a Digest,
    shadow: &'a Path,
    shadow_digest: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
enum SpecialEvidence {
    Prechecks {
        source_policy: Digest,
        streams: Digest,
    },
    ScopedShadow {
        streams: Digest,
    },
    CompleteWorkspace {
        receipt: String,
    },
    OwnedPair {
        streams: Digest,
    },
    RulePublication {
        cases: &'static [&'static str],
        streams: Digest,
    },
    CrossWorkItem {
        evidence: Digest,
    },
}

struct OwnedSpecialFixture<'a> {
    inputs: SpecialTestInputs<'a>,
    _owner: OwnerInterruptionGuard,
    completed: BTreeSet<String>,
}

impl<'a> OwnedSpecialFixture<'a> {
    fn enter(inputs: SpecialTestInputs<'a>) -> Result<Self> {
        retained_candidate_schedule(&inputs)?;
        ensure!(
            inputs.cargo.is_absolute()
                && inputs.cargo.canonicalize()? == inputs.cargo
                && inputs.cargo.is_file()
                && cockpit_release::manifest::sha256_file(inputs.cargo)? == inputs.cargo_sha256
                && cargo_resolved_for_children().as_deref() == Some(inputs.cargo),
            "specialized tests require their sealed Cargo executable"
        );
        Ok(Self {
            inputs,
            _owner: session::enter()?,
            completed: BTreeSet::new(),
        })
    }

    fn execute(&mut self, gate: &GateDefinition, deadline: Instant) -> Result<SpecialEvidence> {
        ensure!(
            !self.completed.contains(&gate.id),
            "specialized Gate completed more than once"
        );
        let before = retained_candidate_schedule(&self.inputs)?;
        require_enrolled_special(&before, gate, &self.completed)?;
        let result = self.execute_registered(gate, deadline)?;
        let after = retained_candidate_schedule(&self.inputs)?;
        require_enrolled_special(&after, gate, &self.completed)?;
        self.completed.insert(gate.id.clone());
        Ok(result)
    }

    fn execute_registered(
        &self,
        gate: &GateDefinition,
        deadline: Instant,
    ) -> Result<SpecialEvidence> {
        use crate::native_gate_execution::mixed_governance_paired_gate as paired;
        let source = self.inputs.source;
        match classify_handler(gate)? {
            RequiredHandler::SourceOrder => {
                let runtime = self.verified_runtime()?;
                let command = source_policy_command(
                    runtime,
                    source,
                    self.inputs.head,
                    self.inputs.head,
                    true,
                );
                let policy = bounded_success(gate, source, command, deadline)?;
                let mut command = Command::new(self.inputs.cargo);
                command.args(&gate.command[1..]);
                let prechecks = bounded_success(gate, source, command, deadline)?;
                Ok(SpecialEvidence::Prechecks {
                    source_policy: stream_digest(&policy),
                    streams: nonempty_stream_digest(&prechecks)?,
                })
            }
            RequiredHandler::ScopedShadow => {
                let [executable, directory] = crate::repository_gate_inventory::shadow_command(
                    source,
                    &gate.command,
                    self.inputs.shadow,
                    self.inputs.shadow_digest,
                )?;
                let mut command = Command::new(executable);
                command.arg(directory);
                Ok(SpecialEvidence::ScopedShadow {
                    streams: nonempty_stream_digest(&bounded_success(
                        gate, source, command, deadline,
                    )?)?,
                })
            }
            RequiredHandler::NativeWorkspaceCoverage => {
                ensure!(
                    gate.command == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_COMMAND,
                    "workspace gate differs from its registered command"
                );
                let runtime = self.verified_runtime()?;
                let output = owned_output_directory(source, ".diagnostic-workspace-")?;
                let report = output.path().join("coverage.json");
                let command = workspace_package_command(runtime, source, &report);
                bounded_success(gate, source, command, deadline)?;
                let receipt = crate::workspace_package_runner::read_workspace_coverage_at(
                    source, &report, true,
                )?;
                Ok(SpecialEvidence::CompleteWorkspace {
                    receipt: receipt.digest,
                })
            }
            RequiredHandler::PairedCapture => {
                let profile = paired::selected(&gate.id, &gate.command)?
                    .context("registered pair missing")?;
                let output = owned_output_directory(source, ".diagnostic-paired-")?;
                let receipt = paired::run_until_with_cargo(
                    profile,
                    source,
                    output.path(),
                    super::super::VERIFICATION_NODE_TIMEOUT,
                    Some(deadline),
                    self.inputs
                        .cargo
                        .to_str()
                        .context("sealed Cargo path is not UTF-8")?,
                )?;
                let (stdout, stderr) =
                    paired::checked_output(&receipt, output.path(), profile.id())?;
                crate::cargo_test_evidence::require_execution(&gate.id, &gate.command, &stdout)?;
                ensure!(
                    !stdout.trim().is_empty() || !stderr.trim().is_empty(),
                    "paired test evidence is empty"
                );
                Ok(SpecialEvidence::OwnedPair {
                    streams: stream_digest_parts(&stdout, &stderr),
                })
            }
            RequiredHandler::CrossWorkItemEvidence => {
                let runtime = self.verified_runtime()?;
                let execution = cockpit_cli::cross_wi_acceptance::bind_registered_runtime(
                    &gate.command,
                    runtime,
                )?;
                let mut command = Command::new(self.inputs.cargo);
                command.args(&execution[1..]);
                let evidence = bounded_success(gate, source, command, deadline)?;
                ensure!(
                    crate::repository_gate_report::diagnostic::bounded_acceptance_evidence(
                        &evidence.stdout
                    ),
                    "cross-work-item acceptance evidence is missing or exceeds the official evidence limit"
                );
                cockpit_cli::cross_wi_acceptance::parse_runtime_evidence(
                    &evidence.stdout,
                    self.inputs.runtime_digest,
                )?;
                Ok(SpecialEvidence::CrossWorkItem {
                    evidence: Digest::sha256_bytes(evidence.stdout.as_bytes()),
                })
            }
            _ => anyhow::bail!("required registered Gate has no admitted specialized handler"),
        }
    }

    fn execute_registered_rule_publication(
        &mut self,
        gate: &GateDefinition,
        cargo: &RegisteredFixtureCargo<'_>,
        deadline: Instant,
    ) -> Result<SpecialEvidence> {
        ensure!(
            cargo.source == self.inputs.source
                && cargo.cargo == self.inputs.cargo
                && !self.completed.contains(&gate.id)
                && crate::cargo_test_evidence::rule_publication_requires_unix_evidence(
                    &gate.id,
                    &gate.command,
                ),
            "rule-publication fixture is not the exact enrolled Unix Gate"
        );
        let before = retained_candidate_schedule(&self.inputs)?;
        require_enrolled_special(&before, gate, &self.completed)?;
        let cases = crate::cargo_test_evidence::required_rule_publication_cases(&gate.id)
            .context("missing registered rule-publication cases")?;
        let command = cargo.registered_cargo(gate)?;
        let observed = bounded_success(gate, self.inputs.source, command, deadline)?;
        let after = retained_candidate_schedule(&self.inputs)?;
        require_enrolled_special(&after, gate, &self.completed)?;
        self.completed.insert(gate.id.clone());
        Ok(SpecialEvidence::RulePublication {
            cases,
            streams: nonempty_stream_digest(&observed)?,
        })
    }

    fn verified_runtime(&self) -> Result<&Path> {
        let runtime = self.inputs.runtime;
        ensure!(
            runtime.is_absolute()
                && fs::symlink_metadata(runtime)?.is_file()
                && runtime.canonicalize()? == runtime
                && format!(
                    "sha256:{}",
                    cockpit_release::manifest::sha256_file(runtime)?
                ) == self.inputs.runtime_digest.as_str(),
            "specialized tests require an immutable candidate Runtime"
        );
        Ok(runtime)
    }
}

fn cargo_resolved_for_children() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|directory| directory.join("cargo"))
        .find(|entry| entry.is_file())?
        .canonicalize()
        .ok()
}

fn retained_candidate_schedule(inputs: &SpecialTestInputs<'_>) -> Result<DiagnosticGateSchedule> {
    DiagnosticGateSchedule::from_committed_candidate(
        inputs.source,
        inputs.head,
        inputs.manifest_digest,
    )
}

fn require_enrolled_special(
    schedule: &DiagnosticGateSchedule,
    gate: &GateDefinition,
    confirmed: &BTreeSet<String>,
) -> Result<()> {
    ensure!(
        schedule.rows.iter().any(|registered| registered == gate),
        "specialized test command is not the exact candidate Gate registration"
    );
    ensure!(
        gate.depends_on
            .iter()
            .all(|dependency| confirmed.contains(dependency)),
        "required registered Gate prerequisite is not confirmed"
    );
    Ok(())
}

fn owned_output_directory(source: &Path, prefix: &str) -> Result<tempfile::TempDir> {
    let root = crate::local_repository_gates::resolve_target_output(source, Path::new("target"))?;
    fs::create_dir_all(&root)?;
    ensure!(
        root.canonicalize()? == root,
        "specialized test output root drifted"
    );
    Ok(tempfile::Builder::new().prefix(prefix).tempdir_in(root)?)
}

fn bounded_success(
    gate: &GateDefinition,
    source: &Path,
    mut command: Command,
    deadline: Instant,
) -> Result<super::super::super::GateExecution> {
    configure_registered_test_environment(&mut command, gate)?;
    let workspace = crate::workspace_package_runner::scope_hosted_gate_schedule(
        &mut command,
        &gate.id,
        &gate.command,
    );
    command.current_dir(source).stdin(Stdio::null());
    let limit = NonZeroUsize::new(usize::try_from(
        cockpit_verification::MAX_TASK_OUTPUT_CAPTURE_BYTES,
    )?)
    .context("registered capture quota is empty")?;
    let capture = session::capture_bounded_until(
        &mut command,
        (!workspace).then_some(super::super::VERIFICATION_NODE_TIMEOUT),
        deadline,
        limit,
    );
    let mut observed = observe_registered_child_terminal(&gate.id, capture, Some(deadline))?;
    ensure!(
        observed.exit_code == Some(0)
            && !observed.timed_out
            && !observed.interrupted
            && !observed.cleanup_uncertain,
        "specialized Gate has no successful complete owned terminal"
    );
    let code = review_zero_exit_streams(
        &observed.stdout,
        &mut observed.stderr,
        false,
        |captured| crate::cargo_test_evidence::require_execution(&gate.id, &gate.command, captured),
        |_| -> Result<()> { Ok(()) },
        |combined| !crate::no_warnings::warning_diagnostics(combined).is_empty(),
    )?;
    ensure!(
        code == 0,
        "specialized Gate warnings or execution evidence refused"
    );
    Ok(observed)
}

fn nonempty_stream_digest(observed: &super::super::super::GateExecution) -> Result<Digest> {
    ensure!(
        !observed.stdout.trim().is_empty() || !observed.stderr.trim().is_empty(),
        "specialized Gate evidence is empty"
    );
    Ok(stream_digest(observed))
}

fn stream_digest(observed: &super::super::super::GateExecution) -> Digest {
    stream_digest_parts(&observed.stdout, &observed.stderr)
}

fn stream_digest_parts(stdout: &str, stderr: &str) -> Digest {
    use sha2::{Digest as _, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(stdout.len().to_be_bytes());
    hasher.update(stdout.as_bytes());
    hasher.update(stderr.as_bytes());
    format!("sha256:{}", hex::encode(hasher.finalize()))
        .parse()
        .expect("SHA-256 has a valid Digest representation")
}

#[test]
fn specialized_handlers_require_an_exact_enrolled_row_and_every_prerequisite() {
    let bytes = cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST;
    let schedule = DiagnosticGateSchedule::parse(bytes, &manifest_digest(bytes)).unwrap();
    let gate = schedule
        .rows
        .iter()
        .find(|row| row.id == cockpit_cli::cross_wi_acceptance::GATE_ID)
        .unwrap();
    assert!(require_enrolled_special(&schedule, gate, &BTreeSet::new()).is_err());
    let confirmed = gate.depends_on.iter().cloned().collect();
    assert!(require_enrolled_special(&schedule, gate, &confirmed).is_ok());
    let mut changed = gate.clone();
    changed.command.push("--unexpected".into());
    assert!(require_enrolled_special(&schedule, &changed, &confirmed).is_err());
    let test_entry = OwnedSpecialFixture::enter;
    let test_execute = OwnedSpecialFixture::execute;
    let _ = (test_entry, test_execute);
}

#[derive(Debug)]
enum CommonGateObservation {
    Specialized(SpecialEvidence),
    NamedFixture(ComponentRow),
}

impl OwnedSpecialFixture<'_> {
    fn observe_all_registered(
        mut self,
        fixture: Option<&RegisteredFixtureCargo<'_>>,
        deadline: Instant,
    ) -> Result<super::terminal_ledger::Ledger<CommonGateObservation>> {
        use super::terminal_ledger::{Ledger, Row};

        let schedule = retained_candidate_schedule(&self.inputs)?;
        let mut ledger = Ledger::new(schedule.rows.iter().map(|gate| gate.id.clone()))
            .map_err(anyhow::Error::msg)?;
        for gate in &schedule.rows {
            let row = if Instant::now() >= deadline {
                Row::NotRun("deadline")
            } else if gate
                .depends_on
                .iter()
                .any(|id| !self.completed.contains(id))
            {
                Row::NotRun("prerequisite")
            } else {
                match classify_handler(gate)? {
                    RequiredHandler::SourceOrder
                    | RequiredHandler::ScopedShadow
                    | RequiredHandler::PairedCapture
                    | RequiredHandler::CrossWorkItemEvidence => self
                        .execute(gate, deadline)
                        .map_or(Row::Failed("specialized terminal refused"), |evidence| {
                            Row::Observed(CommonGateObservation::Specialized(evidence))
                        }),
                    RequiredHandler::FixtureNamedCargo(selector) => match fixture {
                        Some(cargo)
                            if cargo.source == self.inputs.source
                                && cargo.cargo == self.inputs.cargo =>
                        {
                            let mut command = cargo.command(gate)?;
                            match observe_fixture_child_until(
                                gate,
                                selector,
                                &mut command,
                                deadline,
                            ) {
                                Ok(row @ ComponentRow::ObservedNamed { .. }) => {
                                    self.completed.insert(gate.id.clone());
                                    Row::Observed(CommonGateObservation::NamedFixture(row))
                                }
                                _ => Row::Failed("required named terminal refused"),
                            }
                        }
                        _ => Row::NotRun("fixture authority absent"),
                    },
                    RequiredHandler::NativeWorkspaceCoverage | RequiredHandler::NativeBehavior => {
                        Row::NotRun("native observation not supplied by registered platform owner")
                    }
                    RequiredHandler::SourceGovernance => Row::NotRun("source-role owner not bound"),
                    RequiredHandler::RulePublicationCases => match fixture {
                        Some(cargo) => self
                            .execute_registered_rule_publication(gate, cargo, deadline)
                            .map_or(
                                Row::Failed("required rule-publication terminal refused"),
                                |evidence| {
                                    Row::Observed(CommonGateObservation::Specialized(evidence))
                                },
                            ),
                        None => Row::NotRun("typed rule-publication observation not bound"),
                    },
                    RequiredHandler::RetirementBase => Row::NotRun("authenticated base not bound"),
                    RequiredHandler::ReviewedCommand => {
                        Row::NotRun("registered command authority not bound")
                    }
                }
            };
            ledger.record(&gate.id, row).map_err(anyhow::Error::msg)?;
        }
        ensure!(
            retained_candidate_schedule(&self.inputs)?.rows == schedule.rows,
            "candidate registered Gate schedule changed during observation"
        );
        Ok(ledger)
    }
}

#[test]
fn full_owner_keeps_exact_terminal_rows_and_refuses_missing_execution() {
    let pinned_cargo = Path::new(env!("CARGO")).canonicalize().unwrap();
    let path = std::env::join_paths(
        std::iter::once(pinned_cargo.parent().unwrap().to_path_buf())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    let request = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", FULL_OWNER_ENTRY, "--ignored", "--nocapture"])
        .env("PATH", path)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        request.status.success(),
        "{} {}",
        String::from_utf8_lossy(&request.stdout),
        String::from_utf8_lossy(&request.stderr)
    );
    assert!(
        String::from_utf8(request.stdout)
            .unwrap()
            .contains("exact-full-ledger-fixture")
    );
}

const FULL_OWNER_ENTRY: &str =
    "local_repository_gates::hosted::diagnostic_schedule::special::owned_full_exact_fixture";

#[test]
#[ignore = "Dedicated local process-owner test fixture; no workflow admission"]
fn owned_full_exact_fixture() {
    use super::terminal_ledger::Row;
    assert!(
        std::env::args()
            .skip(1)
            .eq(["--exact", FULL_OWNER_ENTRY, "--ignored", "--nocapture"])
    );
    let temporary = tempfile::tempdir().unwrap();
    let owned = temporary.path().canonicalize().unwrap();
    let root = owned.join("source");
    let tools = owned.join("tools");
    fs::create_dir(&tools).unwrap();
    super::tests::write_fixture(&root, super::tests::POSITIVE);
    let manifest = super::tests::explicit_manifest();
    fs::create_dir_all(root.join(MANIFEST).parent().unwrap()).unwrap();
    fs::write(root.join(MANIFEST), &manifest).unwrap();
    let git = |args: &[&str]| {
        let outcome = Command::new("git")
            .current_dir(&root)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("GIT_CONFIG_COUNT")
            .env_remove("GIT_CONFIG_PARAMETERS")
            .args(args)
            .output()
            .unwrap();
        assert!(outcome.status.success(), "{args:?}");
        String::from_utf8(outcome.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q"]);
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "commit",
        "-qm",
        "register local fixture",
    ]);
    let head = git(&["rev-parse", "HEAD"]);
    let cargo = super::tests::fixture_cargo(&root, &tools);
    let manifest_digest_fn = manifest_digest;
    let manifest_digest = manifest_digest_fn(&manifest);
    let cargo_sha256 = cockpit_release::manifest::sha256_file(&cargo.cargo).unwrap();
    let absent_tool_digest = Digest::sha256_bytes(b"not used by registered fixture");
    let inputs = || SpecialTestInputs {
        source: &root,
        head: &head,
        manifest_digest: &manifest_digest,
        cargo: &cargo.cargo,
        cargo_sha256: &cargo_sha256,
        runtime: &tools,
        runtime_digest: &absent_tool_digest,
        shadow: &tools,
        shadow_digest: "not used by registered fixture",
    };
    let ledger = OwnedSpecialFixture::enter(inputs())
        .unwrap()
        .observe_all_registered(Some(&cargo), Instant::now() + Duration::from_secs(30))
        .unwrap();
    assert!(ledger.all_observed());
    assert!(matches!(
        ledger.into_rows().as_slice(),
        [
            (
                _,
                Row::Observed(CommonGateObservation::NamedFixture(
                    ComponentRow::ObservedNamed {
                        selector: ROOT_SELECTOR,
                        ..
                    }
                ))
            ),
            (
                _,
                Row::Observed(CommonGateObservation::NamedFixture(
                    ComponentRow::ObservedNamed {
                        selector: FOLLOWUP_SELECTOR,
                        ..
                    }
                ))
            )
        ]
    ));
    let refused = OwnedSpecialFixture::enter(inputs())
        .unwrap()
        .observe_all_registered(None, Instant::now() + Duration::from_secs(30))
        .unwrap();
    assert!(!refused.all_observed());
    assert!(matches!(
        refused.into_rows().as_slice(),
        [
            (_, Row::NotRun("fixture authority absent")),
            (_, Row::NotRun("prerequisite"))
        ]
    ));
    let special = |row: &CommonGateObservation| match row {
        CommonGateObservation::Specialized(evidence) => Some(format!("{evidence:?}")),
        CommonGateObservation::NamedFixture(_) => None,
    };
    let _ = special;
    let canonical = cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST;
    let reg = DiagnosticGateSchedule::parse(canonical, &manifest_digest_fn(canonical)).unwrap();
    let definition = reg
        .rows
        .iter()
        .find(|row| {
            crate::cargo_test_evidence::rule_publication_requires_unix_evidence(
                &row.id,
                &row.command,
            )
        })
        .unwrap();
    let cases = crate::cargo_test_evidence::required_rule_publication_cases(&definition.id)
        .expect("registered Unix fixture selectors");
    let mutation = serde_json::json!({
        "schemaVersion": serde_json::from_slice::<serde_json::Value>(canonical).unwrap()["schemaVersion"],
        "gates": [{"id": definition.id, "category": "ci", "command": definition.command}]
    });
    let manifest = serde_json::to_vec(&mutation).unwrap();
    let new_digest = manifest_digest_fn(&manifest);
    fs::write(root.join(MANIFEST), &manifest).unwrap();
    fs::write(
        root.join("Cargo.toml"),
        "[package]\nname='cockpit-repository'\nversion='0.0.0'\nedition='2024'\n",
    )
    .unwrap();
    fs::write(
        root.join("Cargo.lock"),
        "version = 4\n\n[[package]]\nname = \"cockpit-repository\"\nversion = \"0.0.0\"\n",
    )
    .unwrap();
    fs::create_dir_all(root.join("tests")).unwrap();
    let test_file = root.join("tests/rule_publication.rs");
    for ignored in [false, true] {
        let mut code = String::from("#[test] fn unrelated_still_runs() {}\n");
        for name in cases {
            let closure = name.split("::").collect::<Vec<_>>();
            for module in &closure[..closure.len() - 1] {
                code.push_str(&format!("mod {module} {{"));
            }
            code.push_str("#[test]");
            if ignored {
                code.push_str("#[ignore]");
            }
            code.push_str(&format!("fn {}() {{}}", closure.last().unwrap()));
            code.push_str(&"}".repeat(closure.len() - 1));
        }
        fs::write(&test_file, code).unwrap();
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "commit",
            "-qm",
            "register frozen publication test fixture",
        ]);
        let new_head = git(&["rev-parse", "HEAD"]);
        let mut bound = inputs();
        bound.head = &new_head;
        bound.manifest_digest = &new_digest;
        let ledger = OwnedSpecialFixture::enter(bound)
            .unwrap()
            .observe_all_registered(Some(&cargo), Instant::now() + Duration::from_secs(30))
            .unwrap();
        assert_eq!(ledger.all_observed(), !ignored);
        if ignored {
            assert!(matches!(
                ledger.into_rows().as_slice(),
                [(_, Row::Failed("required rule-publication terminal refused"))]
            ));
        } else {
            assert!(matches!(ledger.into_rows().as_slice(), [
                (_, Row::Observed(CommonGateObservation::Specialized(SpecialEvidence::RulePublication {
                    cases: observed, ..
                })))
            ] if *observed == cases));
        }
    }
    println!("exact-full-ledger-fixture");
}

#[test]
fn exact_retirement_command_keeps_the_authenticated_base_and_refuses_drift() {
    let bytes = cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST;
    let schedule = DiagnosticGateSchedule::parse(bytes, &manifest_digest(bytes)).unwrap();
    let gate = schedule
        .rows
        .iter()
        .find(|gate| gate.id == cockpit_verification::retirement_policy::GATE_ID)
        .unwrap();
    let fake_base = "a".repeat(40);
    let mut command = Command::new("cargo");
    command.args(&gate.command[1..]);
    super::super::append_registered_retirement_base(&mut command, gate, &fake_base).unwrap();
    assert!(
        command
            .get_args()
            .eq(gate.command[1..].iter().map(std::ffi::OsStr::new).chain([
                std::ffi::OsStr::new("--base"),
                std::ffi::OsStr::new(&fake_base)
            ]))
    );
    let mut changed = gate.clone();
    changed.command.push("--base".to_owned());
    assert!(
        super::super::append_registered_retirement_base(&mut command, &changed, &fake_base)
            .is_err()
    );
}
