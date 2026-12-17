use super::{GateDefinition, Result, ensure};
use crate::native_gate_host_capability::{EVENT_METADATA_MODE, requires_native_hosted_session};
use cockpit_verification::gate_plan::{
    GateManifest, NATIVE_GOVERNANCE_EVENT_METADATA_COMPLETED as EVENT_METADATA_COMPLETED,
    NATIVE_GOVERNANCE_EVENT_METADATA_GATE_ID, NativeEvidencePlatform, NativeExecutionHost,
    PrePushTargetKind,
};

pub(super) struct Selected;

pub(super) fn selected(manifest: &GateManifest, gate: &GateDefinition) -> Result<Option<Selected>> {
    let named = gate.id == NATIVE_GOVERNANCE_EVENT_METADATA_GATE_ID;
    let mode = requires_native_hosted_session(&gate.command);
    ensure!(
        named == mode,
        "native event metadata Gate identity and mode differ"
    );
    if !named {
        return Ok(None);
    }
    let matches = manifest
        .pre_push_regressions
        .iter()
        .filter(|row| {
            row.target_kind == PrePushTargetKind::NativeGovernanceEventMetadata
                && row.native_platform == Some(NativeEvidencePlatform::Linux)
                && row.can_execute_on(NativeExecutionHost::current())
                && gate
                    .command
                    .first()
                    .is_some_and(|program| program == "cargo")
                && gate.command[1..] == row.arguments()
        })
        .count();
    ensure!(
        matches == 1 && gate.native_evidence.is_empty(),
        "native event metadata test lacks its unique registered Linux fixture enrollment"
    );
    Ok(Some(Selected))
}

impl Selected {
    pub(super) fn confirm(self, command: &[String], stdout: &str) -> Result<()> {
        let mode_marker = format!("native governance fixture executed: {EVENT_METADATA_MODE}");
        ensure!(
            stdout
                .lines()
                .filter(|line| *line == EVENT_METADATA_COMPLETED)
                .count()
                == 1
                && stdout.lines().filter(|line| *line == mode_marker).count() == 1,
            "native event metadata fixture terminal did not bind its actual regression and mode"
        );
        crate::cargo_test_evidence::require_execution(
            NATIVE_GOVERNANCE_EVENT_METADATA_GATE_ID,
            command,
            stdout,
        )?;
        Ok(())
    }
}

#[test]
fn canonical_event_metadata_requires_one_linux_fixture_and_both_original_markers() {
    let mut manifest = crate::repository_gate_inventory::parse_manifest(
        cockpit_verification::gate_plan::REGISTERED_REPOSITORY_GATE_MANIFEST,
    )
    .unwrap();
    let gate = manifest
        .gates
        .iter()
        .find(|gate| gate.id == NATIVE_GOVERNANCE_EVENT_METADATA_GATE_ID)
        .unwrap()
        .clone();
    let mode = format!("native governance fixture executed: {EVENT_METADATA_MODE}");
    let terminal = format!("{EVENT_METADATA_COMPLETED}\n{mode}\n");
    selected(&manifest, &gate)
        .unwrap()
        .unwrap()
        .confirm(&gate.command, &terminal)
        .unwrap();
    for bad in [
        mode,
        EVENT_METADATA_COMPLETED.into(),
        format!("{terminal}{terminal}"),
    ] {
        assert!(
            selected(&manifest, &gate)
                .unwrap()
                .unwrap()
                .confirm(&gate.command, &bad)
                .is_err()
        );
    }
    let mut alias = gate.clone();
    alias.id.push_str("_foreign");
    assert!(selected(&manifest, &alias).is_err());
    let mut changed = gate.clone();
    changed.command.push("--different".into());
    assert!(selected(&manifest, &changed).is_err());
    let duplicate = manifest
        .pre_push_regressions
        .iter()
        .find(|row| row.target_kind == PrePushTargetKind::NativeGovernanceEventMetadata)
        .unwrap()
        .clone();
    manifest.pre_push_regressions.push(duplicate);
    assert!(selected(&manifest, &gate).is_err());
    manifest
        .pre_push_regressions
        .retain(|row| row.target_kind != PrePushTargetKind::NativeGovernanceEventMetadata);
    assert!(selected(&manifest, &gate).is_err());
}
