use super::*;
use cockpit_verification::gate_plan::{
    INTERFACE_REFERENCE_GENERATION_GATE_ID, QUALITY_ROUTE_REGRESSION_COMMAND,
    QUALITY_ROUTE_REGRESSION_ID, WORKFLOW_CONVERGENCE_COMMAND, WORKFLOW_CONVERGENCE_ID,
    WORKSPACE_FORMAT_COMMAND,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SourceCheck {
    Format,
    InterfaceReferences,
    OptionalHistorical,
    Silent,
    Nonempty,
    Marker(&'static str),
}

impl SourceCheck {
    pub(super) fn accepts_stdout(self, stdout: &str) -> bool {
        match self {
            Self::Format | Self::InterfaceReferences | Self::Silent => true,
            Self::Nonempty => !stdout.trim().is_empty(),
            Self::Marker(marker) => stdout.lines().any(|line| line == marker),
            Self::OptionalHistorical => false,
        }
    }

    pub(super) fn configure(self, command: &mut Command, cargo: &Path) -> Result<()> {
        match self {
            Self::Format => {
                let env = crate::native_gate_execution::registered_test_environment::for_pinned_cargo_format(cargo)?;
                command.envs(env.into_iter().filter(|(key, _)| key != "PATH"));
            }
            Self::InterfaceReferences => {
                command.env(
                    cockpit_cli::INTERFACE_REFERENCE_BINARY_ENV,
                    std::env::current_exe()?.canonicalize()?,
                );
            }
            _ => {}
        }
        Ok(())
    }
}

fn fixed_source_run(command: &[String]) -> Option<(&str, &str, Vec<&str>)> {
    let words: Vec<_> = command.iter().map(String::as_str).collect();
    let ["cargo", "run", rest @ ..] = words.as_slice() else {
        return None;
    };
    let split = rest.iter().position(|word| *word == "-p")?;
    let (flags, tool) = rest.split_at(split);
    let ["-p", package, "--bin", bin, "--", args @ ..] = tool else {
        return None;
    };
    let mut seen = BTreeSet::new();
    if !flags
        .iter()
        .all(|flag| matches!(*flag, "--locked" | "--offline" | "--quiet") && seen.insert(*flag))
        || !seen.contains("--locked")
    {
        return None;
    }
    Some((*package, *bin, args.to_vec()))
}

pub(super) fn selected(gate: &GateDefinition) -> Option<SourceCheck> {
    use SourceCheck::*;
    let matches = |expected: &[&str]| {
        gate.command
            .iter()
            .map(String::as_str)
            .eq(expected.iter().copied())
    };
    if gate.id == "workspace_format" {
        return matches(&WORKSPACE_FORMAT_COMMAND).then_some(Format);
    }
    if gate.id == WORKFLOW_CONVERGENCE_ID {
        return matches(&WORKFLOW_CONVERGENCE_COMMAND).then_some(Nonempty);
    }
    if gate.id == QUALITY_ROUTE_REGRESSION_ID {
        return matches(&QUALITY_ROUTE_REGRESSION_COMMAND).then_some(Nonempty);
    }
    if gate.id == "release_workflow_policy" {
        return matches(crate::repository_gate_inventory::RELEASE_WORKFLOW_POLICY_COMMAND)
            .then_some(Silent);
    }
    if gate.id == "release_policy_regression" {
        return matches(crate::repository_gate_inventory::RELEASE_GATE_SOURCE_POLICY_COMMAND)
            .then_some(Marker("release gate policy passed"));
    }
    if crate::reference_inventory_gate::canonical_optional(gate)
        || crate::historical_applicability::registered_arguments(&gate.id, &gate.command).is_some()
    {
        return Some(OptionalHistorical);
    }
    if super::applicability::documentation_acceptance(gate) {
        return Some(Marker("documentation acceptance passed"));
    }
    let (package, bin, args) = fixed_source_run(&gate.command)?;
    match (package, bin, args.as_slice()) {
        ("cockpit-verification", "cockpit-projection-boundary", ["inspect", "."]) => {
            Some(Marker("inspect projection boundary passed"))
        }
        ("cockpit-verification", "cockpit-projection-boundary", ["knowledge", "."]) => {
            Some(Marker("knowledge projection boundary passed"))
        }
        ("cockpit-verification", "cockpit-projection-boundary", ["ssot", "."]) => Some(Marker(
            "source ownership and archive impact boundaries passed",
        )),
        ("cockpit-verification", "cockpit-action-runtime-policy", ["."])
            if gate.id == "release_action_runtime" =>
        {
            Some(Silent)
        }
        ("cockpit-cli", "cockpit-interface-references", ["--repo", ".", "--check"])
            if gate.id == INTERFACE_REFERENCE_GENERATION_GATE_ID =>
        {
            Some(InterfaceReferences)
        }
        ("cockpit-cli", "ai-cockpit", [crate::parity_fixture_documents::RUN_FIXED_REGRESSION])
            if gate.id == "docs_parity_regression" =>
        {
            Some(Marker("parity status regression passed"))
        }
        _ => None,
    }
}
#[test]
fn typed_source_checker_refuses_external_modes_and_mutating_options() {
    let manifest = crate::repository_gate_inventory::parse_manifest(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let admitted = |id| {
        manifest
            .gates
            .iter()
            .find(|gate| gate.id == id)
            .unwrap()
            .clone()
    };
    for id in [
        "workspace_format",
        "ci_inspect_projection_boundary",
        "ci_workflow_convergence",
        "release_action_runtime",
        "release_policy_regression",
        "release_workflow_policy",
        "docs_interface_reference_generation",
        "conformance_reference_file_inventory",
    ] {
        let mut gate = admitted(id);
        assert!(selected(&gate).is_some(), "{id}");
        gate.command.push("--publish".into());
        assert!(selected(&gate).is_none(), "{id}");
    }
    let mut format = admitted("workspace_format");
    format.command.pop();
    assert!(selected(&format).is_none());
    let mut interfaces = admitted("docs_interface_reference_generation");
    interfaces.command.pop();
    assert!(selected(&interfaces).is_none());
    let mut projection = admitted("ci_inspect_projection_boundary");
    *projection.command.last_mut().unwrap() = "/tmp".into();
    assert!(selected(&projection).is_none());
    let mut workflow = admitted("ci_workflow_convergence");
    *workflow.command.last_mut().unwrap() = "arbitrary".into();
    assert!(selected(&workflow).is_none());
    assert!(!SourceCheck::Marker("release gate policy passed").accepts_stdout(""));
    assert!(
        SourceCheck::Marker("release gate policy passed")
            .accepts_stdout("release gate policy passed\n")
    );
}
