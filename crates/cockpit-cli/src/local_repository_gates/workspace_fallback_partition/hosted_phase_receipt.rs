use super::WorkspaceFallbackPartition;
use anyhow::{Context, Result, ensure};
use cockpit_verification::gate_plan::GateManifest;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const PATH_BUDGET_MS: u64 =
    cockpit_verification::workflow_structure::ORDINARY_LINUX_GATE_STEP_MILLIS;
const MAX_RECEIPT_BYTES: usize = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RunIdentity {
    workflow_revision: String,
    run_id: u64,
    run_attempt: u32,
    tested_revision: String,
    source_tree_digest: String,
    manifest_digest: String,
    route_receipt_digest: String,
    prefix_started_ms: u64,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Prefix,
    Main,
    Workspace,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct GateTerminal {
    gate_id: String,
    state: TerminalState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum TerminalState {
    Executed { evidence_digest: String },
    Unchanged { impact_digest: String },
    DeferredPostMerge,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PhaseReceipt {
    schema_version: u32,
    identity: RunIdentity,
    phase: Phase,
    predecessor_digest: Option<String>,
    started_ms: u64,
    finished_ms: u64,
    terminals: Vec<GateTerminal>,
    workspace_coverage_digest: Option<String>,
}

struct PhaseClock<'a> {
    predecessor_digest: Option<&'a str>,
    started_ms: u64,
    finished_ms: u64,
}

struct ObservedPhase<'a> {
    role: Phase,
    provider_job_success: bool,
    receipt_content_digest: &'a str,
    verified_workspace_content_digest: Option<&'a str>,
    receipt_bytes: &'a [u8],
}

struct HostedSplit<'a> {
    partition: &'a WorkspaceFallbackPartition<'a>,
    identity: &'a RunIdentity,
    affected_no_launch: &'a BTreeMap<&'a str, &'a str>,
}

fn sha256(value: &str) -> bool {
    value
        .strip_prefix("sha256:")
        .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

fn git_oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl HostedSplit<'_> {
    fn deadline(&self) -> Result<u64> {
        self.identity
            .prefix_started_ms
            .checked_add(PATH_BUDGET_MS)
            .context("ordinary CI deadline overflow")
    }

    fn gate_ids(&self, phase: Phase) -> &[&str] {
        match phase {
            Phase::Prefix => &self.partition.prerequisite_order,
            Phase::Main => &self.partition.remaining_order,
            Phase::Workspace => std::slice::from_ref(&self.partition.workspace_gate),
        }
    }

    fn produce_from_terminal_gate_results(
        &self,
        manifest: &GateManifest,
        role: Phase,
        launched: &[&str],
        reused: &[&str],
        gate_results: &[Value],
        clock: PhaseClock<'_>,
    ) -> Result<PhaseReceipt> {
        ensure!(
            reused.is_empty(),
            "phase cannot reuse another gate execution"
        );
        let ids = self.gate_ids(role);
        ensure!(
            gate_results.len() == ids.len(),
            "phase terminal count differs from route"
        );
        let launch_set: BTreeSet<_> = launched.iter().copied().collect();
        ensure!(
            launch_set.len() == launched.len(),
            "phase launched a gate more than once"
        );
        let mut executed = BTreeSet::new();
        let mut terminals = Vec::with_capacity(ids.len());
        let mut workspace_coverage_digest = None;
        for (result, id) in gate_results.iter().zip(ids) {
            let registered = manifest
                .gates
                .iter()
                .find(|gate| gate.id == *id)
                .context("phase gate is not in the verified manifest")?;
            ensure!(
                result["id"] == *id && result["command"] == serde_json::json!(registered.command),
                "terminal gate command differs from verified route"
            );
            let state = if result["state"] == "passed" {
                ensure!(
                    result["exitCode"] == 0
                        && launch_set.contains(id)
                        && result["timedOut"] != true
                        && result["cleanupUncertain"] != true,
                    "passed gate has no clean live launch"
                );
                executed.insert(*id);
                if role == Phase::Workspace {
                    let digest = result["workspaceCoverageDigest"]
                        .as_str()
                        .filter(|digest| sha256(digest))
                        .context("live workspace gate did not emit complete coverage evidence")?;
                    workspace_coverage_digest = Some(digest.to_owned());
                }
                let bytes = serde_json::to_vec(result).context("encode observed terminal gate")?;
                TerminalState::Executed {
                    evidence_digest: cockpit_core::Digest::sha256_bytes(&bytes).to_string(),
                }
            } else if role == Phase::Main
                && result["state"] == "not_applicable"
                && !launch_set.contains(id)
            {
                match result["notApplicableReason"].as_str() {
                    Some("confirmed_unaffected_by_tested_source")
                        if result["coverageClaimed"] == false =>
                    {
                        let digest = result["testedImpact"]["receiptDigest"]
                            .as_str()
                            .filter(|digest| sha256(digest))
                            .context("no-launch terminal lacks a tested-impact digest")?;
                        ensure!(
                            self.affected_no_launch.get(id) == Some(&digest),
                            "no-launch impact was not authorized for this gate"
                        );
                        TerminalState::Unchanged {
                            impact_digest: digest.to_owned(),
                        }
                    }
                    Some("deferred_until_synchronized_main")
                        if self.post_merge_deferral(role, id) =>
                    {
                        TerminalState::DeferredPostMerge
                    }
                    _ => anyhow::bail!("unsupported no-launch terminal"),
                }
            } else {
                anyhow::bail!("phase contains non-terminal or failed gate");
            };
            terminals.push(GateTerminal {
                gate_id: (*id).to_owned(),
                state,
            });
        }
        ensure!(executed == launch_set, "phase recorded an unplanned launch");
        Ok(PhaseReceipt {
            schema_version: 1,
            identity: self.identity.clone(),
            phase: role,
            predecessor_digest: clock.predecessor_digest.map(str::to_owned),
            started_ms: clock.started_ms,
            finished_ms: clock.finished_ms,
            terminals,
            workspace_coverage_digest,
        })
    }

    fn post_merge_deferral(&self, role: Phase, id: &str) -> bool {
        role == Phase::Main
            && self.partition.stage == "pull_request"
            && matches!(
                id,
                "docs_closed_work_item_promotion" | "docs_work_item_status_consistency"
            )
    }

    fn verify_phase(&self, actual: &ObservedPhase<'_>, now_ms: u64) -> Result<PhaseReceipt> {
        let deadline = self.deadline()?;
        ensure!(
            actual.provider_job_success
                && actual.receipt_bytes.len() <= MAX_RECEIPT_BYTES
                && cockpit_core::Digest::sha256_bytes(actual.receipt_bytes).to_string()
                    == actual.receipt_content_digest,
            "phase is not a successful workflow-owned artifact"
        );
        let receipt: PhaseReceipt = serde_json::from_slice(actual.receipt_bytes)
            .context("decode exact hosted phase receipt")?;
        ensure!(
            receipt.schema_version == 1
                && receipt.identity == *self.identity
                && receipt.phase == actual.role
                && self.identity.prefix_started_ms <= receipt.started_ms
                && receipt.started_ms <= receipt.finished_ms
                && receipt.finished_ms <= now_ms
                && now_ms <= deadline,
            "phase identity, timing, or role does not match admitted route"
        );
        let expected = self.gate_ids(actual.role);
        ensure!(
            receipt.terminals.len() == expected.len()
                && receipt
                    .terminals
                    .iter()
                    .zip(expected)
                    .all(|(terminal, id)| {
                        terminal.gate_id == *id
                            && match &terminal.state {
                                TerminalState::Executed { evidence_digest } => {
                                    sha256(evidence_digest)
                                }
                                TerminalState::DeferredPostMerge => {
                                    self.post_merge_deferral(actual.role, id)
                                }
                                TerminalState::Unchanged { impact_digest } => {
                                    actual.role == Phase::Main
                                        && sha256(impact_digest)
                                        && self.affected_no_launch.get(id).copied()
                                            == Some(impact_digest.as_str())
                                }
                            }
                    }),
            "phase terminal gates are missing, duplicated, reused, or out of order"
        );
        ensure!(
            if actual.role == Phase::Workspace {
                receipt
                    .workspace_coverage_digest
                    .as_deref()
                    .is_some_and(sha256)
                    && receipt.workspace_coverage_digest.as_deref()
                        == actual.verified_workspace_content_digest
            } else {
                receipt.workspace_coverage_digest.is_none()
                    && actual.verified_workspace_content_digest.is_none()
            },
            "phase does not carry the required workspace coverage binding"
        );
        Ok(receipt)
    }

    fn aggregate(&self, phases: [&ObservedPhase<'_>; 3], now_ms: u64) -> Result<Vec<String>> {
        ensure!(
            git_oid(&self.identity.workflow_revision)
                && git_oid(&self.identity.tested_revision)
                && self.identity.tested_revision == self.partition.tested_revision
                && sha256(&self.identity.source_tree_digest)
                && self.identity.manifest_digest == self.partition.manifest_digest
                && self.identity.route_receipt_digest == self.partition.route_receipt_digest
                && self.identity.run_id > 0
                && self.identity.run_attempt > 0,
            "workflow identity does not match verified ordinary split"
        );
        let mut by_phase = BTreeMap::new();
        let mut digests = BTreeSet::new();
        for artifact in phases {
            ensure!(
                digests.insert(artifact.receipt_content_digest),
                "duplicated phase artifact"
            );
            let receipt = self.verify_phase(artifact, now_ms)?;
            ensure!(
                by_phase
                    .insert(artifact.role, (receipt, artifact.receipt_content_digest))
                    .is_none(),
                "duplicated phase role"
            );
        }
        let (prefix, prefix_digest) = by_phase
            .get(&Phase::Prefix)
            .context("prefix result missing")?;
        ensure!(
            prefix.predecessor_digest.is_none()
                && prefix.started_ms == self.identity.prefix_started_ms,
            "prefix does not anchor the original validation cutoff"
        );
        for role in [Phase::Main, Phase::Workspace] {
            let (lane, _) = by_phase.get(&role).context("required lane missing")?;
            ensure!(
                lane.predecessor_digest.as_deref() == Some(*prefix_digest)
                    && lane.started_ms >= prefix.finished_ms,
                "lane was not authorized by the current completed prefix"
            );
        }
        let mut ids = BTreeSet::new();
        for (phase, _) in by_phase.values() {
            for terminal in &phase.terminals {
                ensure!(
                    ids.insert(terminal.gate_id.as_str()),
                    "overlapping phase gate"
                );
            }
        }
        ensure!(
            ids.len() == self.partition.canonical_order.len(),
            "phase receipts do not exhaust the exact canonical inventory"
        );
        self.partition
            .canonical_order
            .iter()
            .map(|id| {
                ensure!(
                    ids.contains(id),
                    "canonical gate missing from phase receipts"
                );
                Ok((*id).to_owned())
            })
            .collect()
    }
}

#[test]
fn exact_hosted_roles_cover_the_real_plan_once_under_original_deadline() {
    use super::plan;
    use cockpit_verification::gate_plan::{
        GateManifest, GatePlan, REGISTERED_REPOSITORY_GATE_MANIFEST, full_gate_inventory,
    };

    fn hash(character: char) -> String {
        format!("sha256:{}", character.to_string().repeat(64))
    }

    let manifest: GateManifest =
        serde_json::from_slice(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    let (required, order) = full_gate_inventory(&manifest).unwrap();
    let revision = "0123456789012345678901234567890123456789";
    let identity = RunIdentity {
        workflow_revision: "ab".repeat(20),
        run_id: 11,
        run_attempt: 2,
        tested_revision: revision.into(),
        source_tree_digest: hash('a'),
        manifest_digest: hash('b'),
        route_receipt_digest: hash('c'),
        prefix_started_ms: 10_000,
    };
    let route = GatePlan {
        schema_version: 1,
        kind: "gate-plan".into(),
        base_revision: "12".repeat(20),
        head_revision: revision.into(),
        stage: "pull_request".into(),
        risk: String::new(),
        requested_risk: String::new(),
        requested_profile: None,
        manifest_digest: identity.manifest_digest.clone(),
        changed_paths: vec![],
        contract_path: None,
        contract_digest: None,
        automatic_profile: String::new(),
        path_decisions: vec![],
        reasons: vec![],
        required_gate_ids: required,
        execution_order: order.clone(),
        selected_profile: String::new(),
        receipt_digest: identity.route_receipt_digest.clone(),
    };
    let partition = plan(&route, &manifest.gates, revision, true).unwrap();
    let no_launch = BTreeMap::new();
    let split = HostedSplit {
        partition: &partition,
        identity: &identity,
        affected_no_launch: &no_launch,
    };
    let workspace_coverage = hash('d');
    let receipt = |phase, predecessor_digest, started_ms, finished_ms| PhaseReceipt {
        schema_version: 1,
        identity: identity.clone(),
        phase,
        predecessor_digest,
        started_ms,
        finished_ms,
        terminals: split
            .gate_ids(phase)
            .iter()
            .map(|id| GateTerminal {
                gate_id: (*id).to_owned(),
                state: TerminalState::Executed {
                    evidence_digest: hash('e'),
                },
            })
            .collect(),
        workspace_coverage_digest: (phase == Phase::Workspace).then(|| workspace_coverage.clone()),
    };
    let prefix = receipt(Phase::Prefix, None, 10_000, 20_000);
    let prefix_digest =
        cockpit_core::Digest::sha256_bytes(&serde_json::to_vec(&prefix).unwrap()).to_string();
    let main = receipt(Phase::Main, Some(prefix_digest.clone()), 21_000, 30_000);
    let workspace = receipt(Phase::Workspace, Some(prefix_digest), 21_000, 32_000);
    let run = |a: &PhaseReceipt,
               b: &PhaseReceipt,
               c: &PhaseReceipt,
               roles: [Phase; 3],
               now,
               success,
               verify_coverage| {
        let payloads = [a, b, c].map(|receipt| serde_json::to_vec(receipt).unwrap());
        let hashes = payloads
            .each_ref()
            .map(|payload| cockpit_core::Digest::sha256_bytes(payload).to_string());
        let observations = std::array::from_fn::<_, 3, _>(|i| ObservedPhase {
            role: roles[i],
            provider_job_success: success || i != 1,
            receipt_content_digest: &hashes[i],
            receipt_bytes: &payloads[i],
            verified_workspace_content_digest: (verify_coverage && roles[i] == Phase::Workspace)
                .then_some(workspace_coverage.as_str()),
        });
        split.aggregate(observations.each_ref(), now)
    };
    let roles = [Phase::Prefix, Phase::Main, Phase::Workspace];
    assert_eq!(
        run(&prefix, &main, &workspace, roles, 32_000, true, true).unwrap(),
        order
    );
    assert!(run(&prefix, &main, &workspace, roles, 32_000, false, true).is_err());
    assert!(run(&prefix, &main, &workspace, roles, 32_000, true, false).is_err());
    assert!(
        run(
            &prefix,
            &main,
            &workspace,
            [Phase::Prefix, Phase::Main, Phase::Main],
            32_000,
            true,
            true
        )
        .is_err()
    );
    assert!(
        run(
            &prefix,
            &main,
            &workspace,
            roles,
            10_000 + PATH_BUDGET_MS + 1,
            true,
            true
        )
        .is_err()
    );
    let mut changed = workspace.clone();
    changed.predecessor_digest = Some(hash('f'));
    assert!(run(&prefix, &main, &changed, roles, 32_000, true, true).is_err());
    let mut changed = workspace.clone();
    changed.started_ms = 19_999;
    assert!(run(&prefix, &main, &changed, roles, 32_000, true, true).is_err());
    let mut changed = workspace.clone();
    changed.identity.run_attempt += 1;
    assert!(run(&prefix, &main, &changed, roles, 32_000, true, true).is_err());
    let mut changed = workspace.clone();
    changed.identity.source_tree_digest = hash('f');
    assert!(run(&prefix, &main, &changed, roles, 32_000, true, true).is_err());
    let mut changed = workspace.clone();
    changed.workspace_coverage_digest = Some(hash('f'));
    assert!(run(&prefix, &main, &changed, roles, 32_000, true, true).is_err());
    let mut changed = main.clone();
    changed.terminals.pop();
    assert!(run(&prefix, &changed, &workspace, roles, 32_000, true, true).is_err());
    let mut changed = main.clone();
    changed.terminals[1] = changed.terminals[0].clone();
    assert!(run(&prefix, &changed, &workspace, roles, 32_000, true, true).is_err());
    let mut changed = main.clone();
    changed.terminals[0].state = TerminalState::Unchanged {
        impact_digest: hash('e'),
    };
    assert!(run(&prefix, &changed, &workspace, roles, 32_000, true, true).is_err());
    let bytes = serde_json::to_vec(&workspace).unwrap();
    assert!(
        split
            .verify_phase(
                &ObservedPhase {
                    role: Phase::Workspace,
                    provider_job_success: true,
                    receipt_content_digest: &hash('a'),
                    receipt_bytes: &bytes,
                    verified_workspace_content_digest: Some(&workspace_coverage)
                },
                32_000
            )
            .is_err()
    );
}

#[test]
fn ordinary_fixture_projects_real_command_terminals_without_accepting_unplanned_launch() {
    use super::plan;
    use cockpit_verification::gate_plan::{GatePlan, REGISTERED_REPOSITORY_GATE_MANIFEST};
    use std::process::Command;

    let mut manifest: GateManifest =
        serde_json::from_slice(REGISTERED_REPOSITORY_GATE_MANIFEST).unwrap();
    let ids = [
        "ci_repository_prechecks",
        "docs_governance_integrity",
        "workspace_clippy",
        "workspace_format",
        "workspace_package_tests",
    ];
    manifest
        .gates
        .retain(|gate| ids.contains(&gate.id.as_str()));
    for gate in &mut manifest.gates {
        if gate.id != "workspace_package_tests" {
            gate.command = ["git", "--version"].map(str::to_owned).to_vec();
        }
    }
    let revision = "12".repeat(20);
    let digest = |value: &'static [u8]| cockpit_core::Digest::sha256_bytes(value).to_string();
    let identity = RunIdentity {
        workflow_revision: "ab".repeat(20),
        run_id: 11,
        run_attempt: 2,
        tested_revision: revision.clone(),
        source_tree_digest: digest(b"fixture tree"),
        manifest_digest: digest(b"fixture manifest"),
        route_receipt_digest: digest(b"fixture route"),
        prefix_started_ms: 10_000,
    };
    let route = GatePlan {
        schema_version: 1,
        kind: "gate-plan".into(),
        base_revision: "34".repeat(20),
        head_revision: revision.clone(),
        stage: "pull_request".into(),
        risk: String::new(),
        requested_risk: String::new(),
        requested_profile: None,
        manifest_digest: identity.manifest_digest.clone(),
        changed_paths: vec![],
        contract_path: None,
        contract_digest: None,
        automatic_profile: String::new(),
        path_decisions: vec![],
        reasons: vec![],
        required_gate_ids: ids.map(str::to_owned).to_vec(),
        execution_order: ids.map(str::to_owned).to_vec(),
        selected_profile: String::new(),
        receipt_digest: identity.route_receipt_digest.clone(),
    };
    let partition = plan(&route, &manifest.gates, &revision, true).unwrap();
    let no_launch = BTreeMap::new();
    let split = HostedSplit {
        partition: &partition,
        identity: &identity,
        affected_no_launch: &no_launch,
    };
    let run = |gate_id: &str| {
        let registered = manifest
            .gates
            .iter()
            .find(|gate| gate.id == gate_id)
            .unwrap();
        let (program, args) = registered.command.split_first().unwrap();
        let output = Command::new(program).args(args).output().unwrap();
        assert!(output.status.success() && output.stdout.starts_with(b"git version "));
        serde_json::json!({"id":gate_id,"command":registered.command,"state":"passed","exitCode":output.status.code()})
    };
    let launched = &ids[..4];
    let results = launched.iter().map(|id| run(id)).collect::<Vec<_>>();
    let clock = || PhaseClock {
        predecessor_digest: None,
        started_ms: 10_000,
        finished_ms: 11_000,
    };
    let produce = |launched: &[&str], reused: &[&str], result: &[Value]| {
        split.produce_from_terminal_gate_results(
            &manifest,
            Phase::Prefix,
            launched,
            reused,
            result,
            clock(),
        )
    };
    let prefix = produce(launched, &[], &results).unwrap();
    assert_eq!(prefix.terminals.len(), 4);
    assert!(produce(&ids[..3], &[], &results).is_err());
    assert!(produce(launched, &["workspace_format"], &results).is_err());
    let duplicate = [ids[0], ids[1], ids[2], ids[2]];
    assert!(produce(&duplicate, &[], &results).is_err());
    let mut changed = results.clone();
    changed[3]["command"] = serde_json::json!(["git", "status"]);
    assert!(produce(launched, &[], &changed).is_err());
    let mut changed = results.clone();
    changed[3]["cleanupUncertain"] = serde_json::json!(true);
    assert!(produce(launched, &[], &changed).is_err());
    let mut changed = results;
    changed[3]["state"] = serde_json::json!("failed");
    assert!(produce(launched, &[], &changed).is_err());
}
