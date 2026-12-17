use super::release_native_test_observation::CommittedNativeObservation;
use anyhow::{Result, anyhow, ensure};
use cockpit_core::Digest;
use cockpit_release::release_native_test_lane::NativeReleaseTestLane;
use cockpit_verification::gate_plan::{
    GatePlan, IMPACT_GATE_MANIFEST_SCHEMA_VERSION, NativeExecutionHost, load_manifest,
    registered_full_release_native_gates,
};
use serde::Serialize;
use std::collections::BTreeSet;

#[derive(Clone, Copy)]
struct BoundCheckout<'a> {
    lane: NativeReleaseTestLane,
    controller: &'a str,
    workflow_blob: &'a str,
    producer: RunnerAttempt,
    source: &'a str,
    tree: &'a str,
    base: &'a str,
}

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum RequiredNativeRow {
    FullReleaseGate {
        gate_id: String,
        registered_argv: Vec<String>,
    },
    RegisteredNativeRegression {
        registry_id: String,
        command_argv: Vec<String>,
        exact_tests: Vec<String>,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NativeTestScope<'a> {
    schema: &'static str,
    controller: &'a str,
    workflow_blob: &'a str,
    producer: RunnerAttempt,
    source: &'a str,
    tree: &'a str,
    base: &'a str,
    target: &'static str,
    runner_image: &'static str,
    manifest_digest: &'a str,
    full_release_route_digest: &'a str,
    full_release_gate_order: &'a [String],
    native_rows: Vec<RequiredNativeRow>,
    supplemental_prepush_rows: Vec<RequiredNativeRow>,
}

impl NativeTestScope<'_> {
    fn digest(&self) -> Result<Digest> {
        Ok(Digest::sha256_bytes(&serde_json::to_vec(self)?))
    }
}

fn scope_from_local_git<'a>(
    source: &'a CommittedNativeObservation,
    plan: &'a GatePlan,
) -> Result<NativeTestScope<'a>> {
    let observed = source.identity();
    let bound = BoundCheckout {
        lane: observed.lane(),
        controller: observed.controller_revision(),
        workflow_blob: observed.workflow_blob(),
        producer: RunnerAttempt::from(observed.run_attempt()),
        source: observed.source_revision(),
        tree: observed.source_tree(),
        base: observed.common_base(),
    };
    select_native_test_scope(bound, source.manifest_bytes(), plan)
}

fn select_native_test_scope<'a>(
    bound: BoundCheckout<'a>,
    manifest_bytes: &[u8],
    plan: &'a GatePlan,
) -> Result<NativeTestScope<'a>> {
    ensure!(
        plan.manifest_digest == Digest::sha256_bytes(manifest_bytes).as_str()
            && plan.head_revision == bound.source
            && plan.base_revision == bound.base,
        "Release route differs from the observed committed source, base or manifest"
    );
    let manifest = load_manifest(manifest_bytes).map_err(|error| anyhow!("{error:?}"))?;
    ensure!(
        manifest.schema_version == IMPACT_GATE_MANIFEST_SCHEMA_VERSION,
        "this diagnostic selects the current full Release route, not legacy tag recovery"
    );
    let native_rows = registered_full_release_native_gates(&manifest, plan, bound.lane.os())
        .map_err(|error| anyhow!("{error:?}"))?
        .into_iter()
        .map(|gate| RequiredNativeRow::FullReleaseGate {
            gate_id: gate.id.clone(),
            registered_argv: gate.command.clone(),
        })
        .collect::<Vec<_>>();

    let mut supplemental_prepush_rows = Vec::new();
    let host = NativeExecutionHost::from_target_facts(
        bound.lane.os(),
        bound.lane.rust_arch(),
        bound.lane.target().ends_with("-gnu"),
    );
    for row in &manifest.pre_push_regressions {
        if row.required_native_label().is_some() && row.can_execute_on(host) {
            let command_argv = std::iter::once("cargo".to_owned())
                .chain(row.arguments())
                .collect();
            supplemental_prepush_rows.push(RequiredNativeRow::RegisteredNativeRegression {
                registry_id: row.id.clone(),
                command_argv,
                exact_tests: row.exact_tests.clone(),
            });
        }
    }
    ensure!(
        !native_rows.is_empty(),
        "registered Release target has no native test route"
    );

    Ok(NativeTestScope {
        schema: "release_native_test_scope/1",
        controller: bound.controller,
        workflow_blob: bound.workflow_blob,
        producer: bound.producer,
        source: bound.source,
        tree: bound.tree,
        base: bound.base,
        target: bound.lane.target(),
        runner_image: bound.lane.runner_image(),
        manifest_digest: &plan.manifest_digest,
        full_release_route_digest: &plan.receipt_digest,
        full_release_gate_order: &plan.execution_order,
        native_rows,
        supplemental_prepush_rows,
    })
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum NativeRowKey<'a> {
    FullReleaseGate(&'a str),
    RegisteredNativeRegression(&'a str),
}

impl RequiredNativeRow {
    fn key(&self) -> NativeRowKey<'_> {
        match self {
            Self::FullReleaseGate { gate_id, .. } => NativeRowKey::FullReleaseGate(gate_id),
            Self::RegisteredNativeRegression { registry_id, .. } => {
                NativeRowKey::RegisteredNativeRegression(registry_id)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
struct RunnerAttempt {
    run_id: u64,
    attempt: u32,
}

impl From<(u64, u32)> for RunnerAttempt {
    fn from((run_id, attempt): (u64, u32)) -> Self {
        Self { run_id, attempt }
    }
}

struct NativeTerminalRows<'a> {
    scope_digest: &'a Digest,
    host_attempt: RunnerAttempt,
    passed_with_registered_predicate: &'a [NativeRowKey<'a>],
}

fn require_exact_terminal_rows(
    expected: &NativeTestScope<'_>,
    terminal: NativeTerminalRows<'_>,
) -> Result<()> {
    ensure!(
        expected.producer.run_id > 0
            && expected.producer.attempt > 0
            && expected.producer == terminal.host_attempt
            && &expected.digest()? == terminal.scope_digest,
        "native terminal has another scope or runner attempt"
    );
    let expected_keys = expected
        .native_rows
        .iter()
        .map(RequiredNativeRow::key)
        .collect::<BTreeSet<_>>();
    let actual_keys = terminal
        .passed_with_registered_predicate
        .iter()
        .copied()
        .collect::<BTreeSet<_>>();
    ensure!(
        expected_keys.len() == expected.native_rows.len()
            && actual_keys.len() == terminal.passed_with_registered_predicate.len()
            && expected_keys == actual_keys,
        "native gate execution owner is missing, duplicate, foreign or deleted"
    );
    Ok(())
}

#[cfg(test)]
#[path = "release_native_test_scope_tests.rs"]
mod tests;
