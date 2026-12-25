use super::{ordinary_owner::OwnerFailureStage, *};
use crate::local_repository_gates::{
    AdmittedPhaseEvaluation, execute_admitted, execute_gate,
    ordinary_workspace_lane::{
        WorkspaceLaneReference, digest, owned_deadline, read_supervised_challenge,
        verify_exact_source,
    },
    workspace_fallback_partition,
};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
struct MainChallenge {
    schema_version: u32,
    nonce: String,
    binding: WorkspaceLaneReference,
    prefix: BTreeMap<String, Value>,
    prefix_digest: String,
    cutoff_monotonic_ms: u64,
}

pub(super) fn run_stdio() -> i32 {
    match receive() {
        Ok(observation) => {
            println!("COCKPIT_OWNED_MAIN_TERMINAL:{observation}");
            if observation["phase"]["complete"] == true {
                0
            } else {
                1
            }
        }
        Err(error) => {
            eprintln!("private Main lane refused: {error:#}");
            2
        }
    }
}

fn receive() -> Result<Value> {
    let bytes = read_supervised_challenge()?;
    receive_owned(&bytes)
}

pub(super) fn receive_owned(bytes: &[u8]) -> Result<Value> {
    let challenge: MainChallenge = serde_json::from_slice(bytes)?;
    let deadline = owned_deadline(
        challenge.schema_version,
        &challenge.nonce,
        &challenge.binding.impact_digest,
        &challenge.prefix_digest,
        challenge.cutoff_monotonic_ms,
    )?;
    let _owner = session::enter()?;
    let source = std::env::current_dir()?.canonicalize()?;
    let runtime = std::env::current_exe()?.canonicalize()?;
    ensure!(
        runtime == source.join("target/release/ai-cockpit"),
        "owned Main requires the original ordinary hosted checkout"
    );
    let shadow_path = PathBuf::from("target/release/cockpit-runtime-shadow-policy");
    let shadow_checksum = resolve_repo_file(
        &source,
        Path::new("target/release/cockpit-runtime-shadow-policy.sha256"),
        "owned Main shadow checksum",
    )?;
    let shadow_digest = fs::read_to_string(shadow_checksum)?;
    let report = resolve_target_output(&source, Path::new("target/repository-gates.json"))?;
    let prepared = prepare_until(
        &source,
        &report,
        Options {
            repo: source.clone(),
            manifest: MANIFEST.into(),
            route_receipt: "target/quality-route.json".into(),
            report: "target/repository-gates.json".into(),
            contract_gate_report: None,
            release_plan: None,
            shadow: ShadowPolicy {
                runtime_shadow_policy_bin: Some(source.join(shadow_path)),
                runtime_shadow_policy_sha256: Some(shadow_digest.trim_end_matches('\n').into()),
            },
        },
        Some(deadline),
    )
    .context(OwnerFailureStage::MainPreflight)?;
    ensure!(
        prepared.route.stage == "pull_request"
            && prepared.route.contract_path.is_none()
            && prepared.route.contract_digest.is_none()
            && matches!(&prepared.execution, Execution::Hosted(execution)
                if execution.verification.is_none() && execution.release_plan.is_none()
                    && execution.contract_report.is_none()),
        "owned Main route changed or is not ordinary"
    );
    let binding = challenge.binding.bind_route(prepared.route.clone())?;
    verify_exact_source(&binding, &source, deadline)?;
    let impact = verified_hosted_impact_until(&prepared, Some(deadline))?;
    ensure!(
        impact["receiptDigest"] == challenge.binding.impact_digest,
        "owned Main tested impact differs from the admitted parent"
    );
    let phase = evaluate(
        &prepared,
        &challenge,
        deadline,
        |prepared, gate, cutoff, report| {
            super::super::ordinary_progress::emit(&challenge.nonce, &gate.id, deadline, || {
                execute_gate(prepared, gate, cutoff, report)
            })
        },
    )
    .context(OwnerFailureStage::MainExecution)?;
    verify_exact_source(&binding, &source, deadline)?;
    ensure!(Instant::now() < deadline, "owned Main missed its cutoff");
    let result = json!({
        "schemaVersion": 1,
        "nonce": challenge.nonce,
        "challengeDigest": digest(bytes),
        "phase": phase,
    });
    ensure!(
        serde_json::to_vec(&result)?.len() <= 2 * 1024 * 1024,
        "owned Main terminal exceeds its channel limit"
    );
    Ok(result)
}

fn evaluate(
    prepared: &Prepared,
    challenge: &MainChallenge,
    deadline: Instant,
    launch: impl Fn(&Prepared, &GateDefinition, Option<Instant>, Option<&Path>) -> Result<GateExecution>,
) -> Result<Value> {
    ensure!(
        digest(&serde_json::to_vec(&challenge.prefix)?) == challenge.prefix_digest,
        "owned Main prefix differs from the parent digest"
    );
    let partition = workspace_fallback_partition::plan(
        &prepared.route,
        &prepared.manifest.gates,
        &challenge.binding.tested_revision,
        true,
    )
    .context("owned Main has no exact ordinary partition")?;
    let order = partition
        .remaining_order
        .iter()
        .map(|id| (*id).to_owned())
        .collect::<Vec<_>>();
    ensure!(
        !order.is_empty(),
        "owned Main cannot emit an empty terminal"
    );
    let (phase, interrupted) = execute_admitted(
        prepared,
        Some(AdmittedPhaseEvaluation {
            exact_route_digest: &prepared.route.receipt_digest,
            exact_manifest_digest: &prepared.route.manifest_digest,
            tested_revision: &challenge.binding.tested_revision,
            order: &order,
            prefix_terminals: &challenge.prefix,
            remaining_deadline: deadline,
        }),
        launch,
    )?;
    ensure!(
        !interrupted && Instant::now() < deadline,
        "owned Main did not finalize before cutoff"
    );
    Ok(phase)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_repository_gates::ordinary_workspace_lane::WorkspaceLaneBinding;
    use crate::local_repository_gates::{
        admitted_phase_tests::registered_fixture,
        workspace_fallback_partition::same_job::verified_merge_fixture,
    };
    use std::cell::Cell;

    #[test]
    fn main_phase_uses_original_git_output_and_refuses_changed_prefix_or_partial() {
        let Some(_owner) = session::enter_test_owner(
            module_path!(),
            "main_phase_uses_original_git_output_and_refuses_changed_prefix_or_partial",
        ) else {
            return;
        };
        let (fixture, base, head, tested) = verified_merge_fixture();
        let source = fixture.path().canonicalize().unwrap();
        let mut prepared = registered_fixture(source.clone(), tested.clone());
        prepared.route.base_revision = base;
        prepared.route.head_revision = head;
        let archive = source.join("target/main-fixture.tar");
        fs::create_dir(archive.parent().unwrap()).unwrap();
        let gate = prepared
            .manifest
            .gates
            .iter_mut()
            .find(|gate| gate.id == "ordinary_phase_fixture")
            .unwrap();
        gate.command = [
            "git",
            "archive",
            "--format=tar",
            "--output=target/main-fixture.tar",
            "HEAD",
        ]
        .map(str::to_owned)
        .to_vec();
        prepared.manifest_bytes = serde_json::to_vec(&prepared.manifest).unwrap();
        prepared.route.manifest_digest = digest(&prepared.manifest_bytes);
        let prefix = [
            "ci_repository_prechecks",
            "docs_governance_integrity",
            "workspace_clippy",
            "workspace_format",
        ]
        .into_iter()
        .map(|id| (id.into(), json!({"id":id, "state":"passed", "exitCode":0})))
        .collect::<BTreeMap<_, _>>();
        let mut challenge = MainChallenge {
            schema_version: 1,
            nonce: "1".repeat(64),
            binding: WorkspaceLaneBinding::from_admitted(
                &prepared.route,
                &tested,
                &tested,
                &tested,
                &digest(b"input impact"),
            )
            .reference()
            .unwrap(),
            prefix_digest: digest(&serde_json::to_vec(&prefix).unwrap()),
            prefix,
            cutoff_monotonic_ms: 0,
        };
        let invocations = Cell::new(0);
        let refuse_after_write = Cell::new(false);
        let deadline = Instant::now() + Duration::from_secs(10);
        let launch = |prepared: &Prepared,
                      gate: &GateDefinition,
                      bound: Option<Instant>,
                      _: Option<&Path>| {
            invocations.set(invocations.get() + 1);
            let [program, args @ ..] = gate.command.as_slice() else {
                panic!("fixed fixture command")
            };
            let mut command = Command::new(program);
            command
                .args(args)
                .current_dir(&prepared.repository)
                .stdin(Stdio::null());
            let (output, stop) =
                session::capture_until(&mut command, Some(Duration::from_secs(5)), bound)?;
            assert!(stop.is_none());
            Ok(GateExecution {
                exit_code: if refuse_after_write.get() && gate.id == "ordinary_phase_after_fixture"
                {
                    Some(1)
                } else {
                    output.status.code()
                },
                timed_out: false,
                cleanup_uncertain: false,
                interrupted: false,
                stdout: String::from_utf8(output.stdout)?,
                stderr: String::from_utf8(output.stderr)?,
            })
        };
        let red = challenge.prefix.get_mut("workspace_format").unwrap();
        red["state"] = json!("failed");
        assert!(evaluate(&prepared, &challenge, deadline, launch).is_err());
        challenge.prefix_digest = digest(&serde_json::to_vec(&challenge.prefix).unwrap());
        assert!(evaluate(&prepared, &challenge, deadline, launch).is_err());
        assert_eq!(invocations.get(), 0);
        assert!(!archive.exists());
        challenge.prefix.get_mut("workspace_format").unwrap()["state"] = json!("passed");
        challenge.prefix_digest = digest(&serde_json::to_vec(&challenge.prefix).unwrap());
        let ok = evaluate(&prepared, &challenge, deadline, launch).unwrap();
        assert_eq!(ok["complete"], true);
        assert_eq!(
            ok["launchedGateIds"],
            json!(["ordinary_phase_fixture", "ordinary_phase_after_fixture"])
        );
        assert!(fs::metadata(&archive).unwrap().len() > 0);
        refuse_after_write.set(true);
        let partial = evaluate(&prepared, &challenge, deadline, launch).unwrap();
        assert_eq!(partial["complete"], false);
        assert!(
            !prepared.report_path.exists(),
            "child must not publish required green"
        );
    }

    #[test]
    fn direct_main_entry_refuses_before_checkout_or_evaluator() {
        assert!(
            receive().unwrap_err().to_string().contains("supervisor"),
            "unowned input must not reach ordinary Main"
        );
    }
}
