use super::{
    Command, Context, GateDefinition, Path, PathBuf, Result, configure_registered_test_environment,
    ensure, full_gate_inventory, native_governance_integrity, observe_registered_child_terminal,
    session,
};
use crate::local_repository_gates::captured_gate_streams::review_zero_exit_streams;
use cockpit_core::Digest;
use cockpit_verification::gate_plan::{REPOSITORY_PRECHECK_COMMAND, RUNTIME_SHADOW_GATE_ID};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::process::Stdio;
use std::time::{Duration, Instant};

const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
const ROOT_ID: &str = "z_fixture_named_gate";
const FOLLOWUP_ID: &str = "a_fixture_named_dependent";
const ROOT_SELECTOR: &str = "fixture_enrolled_case";
const FOLLOWUP_SELECTOR: &str = "fixture_dependent_case";
const ROOT_COMMAND: [&str; 8] = [
    "cargo",
    "test",
    "--locked",
    "--offline",
    "--lib",
    "--",
    "--exact",
    ROOT_SELECTOR,
];
const FOLLOWUP_COMMAND: [&str; 8] = [
    "cargo",
    "test",
    "--locked",
    "--offline",
    "--lib",
    "--",
    "--exact",
    FOLLOWUP_SELECTOR,
];

pub(crate) struct DiagnosticGateSchedule {
    manifest_digest: String,
    rows: Vec<GateDefinition>,
}

#[derive(Debug, PartialEq, Eq)]
enum RequiredHandler {
    FixtureNamedCargo(&'static str),
    SourceOrder,
    SourceGovernance,
    ScopedShadow,
    NativeWorkspaceCoverage,
    PairedCapture,
    CrossWorkItemEvidence,
    RulePublicationCases,
    RetirementBase,
    NativeBehavior,
    ReviewedCommand,
}

#[derive(Debug)]
enum ComponentRow {
    ObservedNamed {
        child_exit: i32,
        selector: &'static str,
        stdout_digest: String,
    },
    Refused {
        child_exit: Option<i32>,
        selector_issue: Option<&'static str>,
        warning_or_capture_rejected: bool,
    },
    NotRun(RequiredHandler),
    BlockedByDependency(String),
}

struct ComponentObservation {
    manifest_digest: String,
    expected_order: Vec<String>,
    launched: Vec<String>,
    rows: Vec<(String, ComponentRow)>,
}

impl DiagnosticGateSchedule {
    fn parse(bytes: &[u8], expected_digest: &str) -> Result<Self> {
        let manifest_digest = manifest_digest(bytes);
        ensure!(
            manifest_digest == expected_digest,
            "registered Gate manifest digest differs"
        );
        let manifest = crate::repository_gate_inventory::parse_manifest(bytes)?;
        let (required, ordered) = full_gate_inventory(&manifest)?;
        ensure!(
            !required.is_empty() && required.len() == ordered.len(),
            "ordered registered Gate inventory is incomplete"
        );
        let rows = ordered
            .iter()
            .map(|id| {
                manifest
                    .gates
                    .iter()
                    .find(|gate| gate.id == *id)
                    .cloned()
                    .with_context(|| format!("ordered Gate {id} not in registered manifest"))
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            manifest_digest,
            rows,
        })
    }

    fn from_committed_candidate(
        checkout: &Path,
        expected_head: &str,
        manifest_digest: &str,
    ) -> Result<Self> {
        let bytes = crate::read_bounded_regular(checkout, &checkout.join(MANIFEST))?;
        Self::from_committed_capture(checkout, expected_head, manifest_digest, &bytes)
    }

    pub(crate) fn from_committed_capture(
        checkout: &Path,
        expected_head: &str,
        manifest_digest: &str,
        bytes: &[u8],
    ) -> Result<Self> {
        crate::repository_gate_inventory::validate_committed_checkout_manifest(
            checkout,
            expected_head,
            bytes,
        )?;
        Self::parse(bytes, manifest_digest)
    }

    pub(crate) fn registered_source_governance_id(&self) -> Result<&str> {
        self.rows
            .iter()
            .find(|gate| native_governance_integrity::is_registered_gate(&gate.id, &gate.command))
            .map(|gate| gate.id.as_str())
            .context("candidate has no exact registered source-governance Gate")
    }

    fn observe_fixture(&self, cargo: &RegisteredFixtureCargo<'_>) -> Result<ComponentObservation> {
        let mut completed = BTreeSet::new();
        let mut launched = Vec::new();
        let mut rows = Vec::new();
        for gate in &self.rows {
            let row = match gate
                .depends_on
                .iter()
                .find(|dependency| !completed.contains(*dependency))
            {
                Some(dependency) => ComponentRow::BlockedByDependency(dependency.clone()),
                None => match classify_handler(gate)? {
                    RequiredHandler::FixtureNamedCargo(selector) => {
                        let mut command = cargo.command(gate)?;
                        launched.push(gate.id.clone());
                        observe_fixture_child(gate, selector, &mut command)?
                    }
                    missing => ComponentRow::NotRun(missing),
                },
            };
            if matches!(row, ComponentRow::ObservedNamed { .. }) {
                completed.insert(gate.id.clone());
            }
            rows.push((gate.id.clone(), row));
        }
        Ok(ComponentObservation {
            manifest_digest: self.manifest_digest.clone(),
            expected_order: self.rows.iter().map(|gate| gate.id.clone()).collect(),
            launched,
            rows,
        })
    }
}

fn classify_handler(gate: &GateDefinition) -> Result<RequiredHandler> {
    let command = &gate.command;
    let id = gate.id.as_str();
    if command == &REPOSITORY_PRECHECK_COMMAND {
        Ok(RequiredHandler::SourceOrder)
    } else if native_governance_integrity::is_registered_gate(id, command) {
        Ok(RequiredHandler::SourceGovernance)
    } else if id == RUNTIME_SHADOW_GATE_ID {
        Ok(RequiredHandler::ScopedShadow)
    } else if id == crate::workspace_package_runner::WORKSPACE_PACKAGE_GATE_ID {
        Ok(RequiredHandler::NativeWorkspaceCoverage)
    } else if crate::native_gate_execution::mixed_governance_paired_gate::selected(id, command)?
        .is_some()
    {
        Ok(RequiredHandler::PairedCapture)
    } else if id == cockpit_cli::cross_wi_acceptance::GATE_ID {
        Ok(RequiredHandler::CrossWorkItemEvidence)
    } else if id == cockpit_verification::retirement_policy::GATE_ID {
        Ok(RequiredHandler::RetirementBase)
    } else if crate::cargo_test_evidence::required_rule_publication_cases(id).is_some() {
        Ok(RequiredHandler::RulePublicationCases)
    } else if !gate.native_evidence.is_empty() {
        Ok(RequiredHandler::NativeBehavior)
    } else if let Some(selector) = fixture_selector(gate) {
        Ok(RequiredHandler::FixtureNamedCargo(selector))
    } else {
        Ok(RequiredHandler::ReviewedCommand)
    }
}

fn fixture_selector(gate: &GateDefinition) -> Option<&'static str> {
    match gate.id.as_str() {
        ROOT_ID if gate.command == ROOT_COMMAND => Some(ROOT_SELECTOR),
        FOLLOWUP_ID if gate.command == FOLLOWUP_COMMAND => Some(FOLLOWUP_SELECTOR),
        _ => None,
    }
}

struct RegisteredFixtureCargo<'a> {
    source: &'a Path,
    owner_scope: &'a Path,
    cargo: PathBuf,
    rustup_home: PathBuf,
    system_path: OsString,
}

impl RegisteredFixtureCargo<'_> {
    fn command(&self, gate: &GateDefinition) -> Result<Command> {
        ensure!(
            fixture_selector(gate).is_some(),
            "named fixture command is not registered"
        );
        self.registered_cargo(gate)
    }

    fn registered_cargo(&self, gate: &GateDefinition) -> Result<Command> {
        ensure!(
            gate.command
                .first()
                .is_some_and(|program| program == "cargo")
                && self.source == self.source.canonicalize()?
                && self.owner_scope == self.owner_scope.canonicalize()?
                && self.source.parent() == self.owner_scope.parent()
                && self.source != self.owner_scope
                && self.cargo.is_absolute(),
            "owned command escaped its exact registered local Cargo scope"
        );
        let mut command = Command::new(&self.cargo);
        command
            .current_dir(self.source)
            .args(&gate.command[1..])
            .env_clear()
            .env("HOME", self.owner_scope)
            .env("CARGO_HOME", self.owner_scope.join("cargo-home"))
            .env("CARGO_TARGET_DIR", self.owner_scope.join("target"))
            .env("CARGO_BUILD_JOBS", "1")
            .env("CARGO_NET_OFFLINE", "true")
            .env("PATH", &self.system_path)
            .env("RUSTUP_HOME", &self.rustup_home)
            .env("RUSTUP_TOOLCHAIN", "1.100.1")
            .env("RUSTUP_AUTO_INSTALL", "0")
            .stdin(Stdio::null());
        configure_registered_test_environment(&mut command, gate)?;
        Ok(command)
    }
}

fn observe_fixture_child(
    gate: &GateDefinition,
    selector: &'static str,
    command: &mut Command,
) -> Result<ComponentRow> {
    observe_fixture_child_until(
        gate,
        selector,
        command,
        Instant::now() + Duration::from_secs(25),
    )
}

fn observe_fixture_child_until(
    gate: &GateDefinition,
    selector: &'static str,
    command: &mut Command,
    end: Instant,
) -> Result<ComponentRow> {
    let timeout = Duration::from_secs(25);
    let deadline = Some(end);
    let limit = std::num::NonZeroUsize::new(usize::try_from(
        cockpit_verification::MAX_TASK_OUTPUT_CAPTURE_BYTES,
    )?)
    .context("registered capture quota is empty")?;
    let capture = session::capture_bounded_until(command, Some(timeout), end, limit);
    let observed = observe_registered_child_terminal(&gate.id, capture, deadline)?;
    let child_exit = observed.exit_code;
    let capture_rejected = observed.timed_out || observed.interrupted || observed.cleanup_uncertain;
    if capture_rejected || child_exit != Some(0) {
        return Ok(ComponentRow::Refused {
            child_exit,
            selector_issue: None,
            warning_or_capture_rejected: capture_rejected,
        });
    }
    let stdout = observed.stdout;
    let mut stderr = observed.stderr;
    let mut selector_issue = None;
    let mut warning_rejected = false;
    let semantic_exit = review_zero_exit_streams(
        &stdout,
        &mut stderr,
        false,
        |captured| crate::cargo_test_evidence::require_execution(&gate.id, &gate.command, captured),
        |reason| -> Result<()> {
            selector_issue = Some(reason.code);
            Ok(())
        },
        |combined| {
            warning_rejected = !crate::no_warnings::warning_diagnostics(combined).is_empty();
            warning_rejected
        },
    )?;
    if semantic_exit == 0 {
        Ok(ComponentRow::ObservedNamed {
            child_exit: 0,
            selector,
            stdout_digest: Digest::sha256_bytes(stdout.as_bytes()).to_string(),
        })
    } else {
        Ok(ComponentRow::Refused {
            child_exit,
            selector_issue,
            warning_or_capture_rejected: warning_rejected,
        })
    }
}

fn manifest_digest(bytes: &[u8]) -> String {
    Digest::sha256_bytes(bytes).to_string()
}

mod tests;

mod special;

#[path = "../../../../../tests/ci/gate-plan-artifact/src/release_tests_only_ledger.rs"]
mod terminal_ledger;
