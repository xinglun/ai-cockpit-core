#[path = "linux_fanout_rule.rs"]
#[macro_use]
mod linux_fanout_rule;

use super::{
    ordinary_parent::{
        LaneJoinInput, LivePrefix, collect_phase, join_lane_results, publish_join,
        select_full_fallback, write_workspace_failure_diagnostic,
    },
    *,
};
use crate::local_repository_gates::{
    AdmittedPhaseEvaluation, execute_admitted, execute_gate, is_post_merge_documentation_gate,
    ordinary_workspace_lane::{digest, verify_exact_source},
    source_only_terminal_records_unavailable,
};
use serde::{Deserialize, Serialize};

const MAIN: &str = "target/linux-quality-main.json";
const WORKSPACE: &str = "target/linux-quality-workspace.json";
const OBSERVED_COVERAGE: &str = "target/linux-quality-workspace-coverage.json";

#[derive(Clone, Copy, clap::ValueEnum)]
pub(super) enum Mode {
    Main,
    Workspace,
    Join,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Identity {
    run: String,
    attempt: String,
    repository: String,
    tested_revision: String,
    verified_binding_digest: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Observation<T> {
    version: u8,
    role: String,
    identity: Identity,
    result: T,
}

fn current_identity(
    binding: &crate::local_repository_gates::ordinary_workspace_lane::WorkspaceLaneBinding,
) -> Result<Identity> {
    let number = |key| -> Result<String> {
        let text = std::env::var(key)?;
        ensure!(
            !text.is_empty() && text.len() <= 20 && text.bytes().all(|b| b.is_ascii_digit()),
            "invalid hosted run identity"
        );
        Ok(text)
    };
    let repository = std::env::var("GITHUB_REPOSITORY")?;
    ensure!(
        !repository.is_empty() && repository.len() <= 256,
        "missing hosted repository identity"
    );
    Ok(Identity {
        run: number("GITHUB_RUN_ID")?,
        attempt: number("GITHUB_RUN_ATTEMPT")?,
        repository,
        tested_revision: binding.tested_revision.clone(),
        verified_binding_digest: binding.binding_digest(),
    })
}

fn output(prepared: &Prepared, split: bool) -> Result<()> {
    let path =
        std::env::var_os("GITHUB_OUTPUT").context("Linux quality step output path missing")?;
    writeln!(
        fs::OpenOptions::new().append(true).open(path)?,
        "linux_quality_split={split}"
    )?;
    ensure!(
        prepared.route.stage == "pull_request",
        "Linux quality split requires a pull request"
    );
    Ok(())
}

fn write(prepared: &Prepared, path: &str, bytes: &[u8]) -> Result<()> {
    let path = resolve_target_output(&prepared.repository, Path::new(path))?;
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().context("split output is not scoped")?)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(())
}

fn observed<T: serde::de::DeserializeOwned>(
    prepared: &Prepared,
    path: &str,
    role: &str,
    identity: &Identity,
) -> Result<T> {
    let observation: Observation<T> = super::super::read_json_regular(
        &resolve_repo_file(
            &prepared.repository,
            Path::new(path),
            "Linux quality lane observation",
        )?,
        "Linux quality lane observation",
    )?;
    validate_observation(observation, role, identity)
}

fn validate_observation<T>(
    observation: Observation<T>,
    role: &str,
    identity: &Identity,
) -> Result<T> {
    ensure!(
        linux_fanout_lane_matches!(
            observation.version == 1,
            observation.role == role,
            &observation.identity == identity
        ),
        "Linux quality lane belongs to another role, run, attempt or tested candidate"
    );
    Ok(observation.result)
}

pub(super) fn run(prepared: &Prepared, mode: Mode, deadline: Instant) -> Result<i32> {
    ensure!(
        prepared.route.stage == "pull_request"
            && prepared.route.contract_path.is_none()
            && prepared.route.contract_digest.is_none()
            && matches!(&prepared.execution, Execution::Hosted(execution)
                if execution.verification.is_none() && execution.release_plan.is_none()
                    && execution.contract_report.is_none()),
        "split runner requires a contract-free ordinary PR, never Release"
    );
    let verified = verified_hosted_impact_until(prepared, Some(deadline));
    let admission = if let Ok(verified) = &verified {
        select_full_fallback(prepared, verified, deadline)?
    } else {
        None
    };
    let Some(admission) = admission else {
        ensure!(
            !matches!(mode, Mode::Join),
            "Linux quality aggregate no longer matches an admitted split"
        );
        output(prepared, false)?;
        return if matches!(mode, Mode::Main) {
            let (report, interrupted) = execute(prepared)?;
            Ok(if interrupted {
                130
            } else if report["state"] == "passed" {
                0
            } else {
                1
            })
        } else {
            Ok(0)
        };
    };
    let binding = &admission.workspace_binding;
    verify_exact_source(binding, &prepared.repository, deadline)?;
    let identity = current_identity(binding)?;
    let observe = |role: &str, result: Value| {
        serde_json::to_vec(&Observation {
            version: 1,
            role: role.into(),
            identity: identity.clone(),
            result,
        })
    };
    match mode {
        Mode::Main => {
            let prefix = LivePrefix::run(prepared, &admission, deadline)?;
            let order = admission
                .partition
                .remaining_order
                .iter()
                .map(|id| (*id).to_owned())
                .collect::<Vec<_>>();
            let (phase, interrupted) = execute_admitted(
                prepared,
                Some(AdmittedPhaseEvaluation {
                    exact_route_digest: &prepared.route.receipt_digest,
                    exact_manifest_digest: &prepared.route.manifest_digest,
                    tested_revision: &binding.tested_revision,
                    order: &order,
                    prefix_terminals: &prefix.0,
                    remaining_deadline: deadline,
                }),
                execute_gate,
            )?;
            require_complete_main_phase(&phase, interrupted)?;
            verify_exact_source(binding, &prepared.repository, deadline)?;
            write(
                prepared,
                MAIN,
                &observe("main", json!({"prefix":prefix.1,"phase":phase}))?,
            )?;
        }
        Mode::Workspace => {
            let temp = tempfile::tempdir_in(prepared.repository.join("target"))?;
            let result = crate::workspace_package_runner::run_owned_complete_workspace(
                &prepared.repository,
                &temp.path().join("coverage.json"),
                &binding.tested_revision,
                deadline,
            );
            if let Err(error) = &result {
                let detail = error.downcast_ref::<crate::workspace_package_runner::owned_failure::OwnedWorkspaceFailure>().cloned();
                if let Err(diagnostic) = write_workspace_failure_diagnostic(
                    &prepared.repository,
                    &binding.tested_revision,
                    &super::ordinary_owner::WorkspaceFailureDiagnostic(
                        detail,
                        error.downcast_ref::<crate::workspace_package_runner::owned_failure::OwnedWorkspaceFailures>().cloned(),
                    ),
                ) {
                    eprintln!("Linux workspace failure diagnostic unavailable: {diagnostic:#}");
                }
            }
            let cleanup =
                cockpit_verification::composition::reap_composition_supervisor_descendants()
                    .map_err(anyhow::Error::msg);
            cleanup.context("Linux workspace cleanup unconfirmed")?;
            let coverage = result?;
            verify_exact_source(binding, &prepared.repository, deadline)?;
            write(prepared, OBSERVED_COVERAGE, &coverage)?;
            write(
                prepared,
                WORKSPACE,
                &observe("workspace", json!(digest(&coverage)))?,
            )?;
        }
        Mode::Join => {
            let main: MainResult = observed(prepared, MAIN, "main", &identity)?;
            let workspace_digest: String = observed(prepared, WORKSPACE, "workspace", &identity)?;
            let coverage = crate::read_bounded_regular(
                &prepared.repository,
                &prepared.repository.join(OBSERVED_COVERAGE),
            )?;
            let hci = cockpit_verification::incremental_impact::hosted_hci_impact(
                &serde_json::to_value(&prepared.manifest)?,
                &serde_json::to_value(&prepared.route)?,
                verified
                    .as_ref()
                    .expect("admission requires verified impact"),
            );
            let (prefix, _) = collect_phase(
                &main.prefix,
                &admission.partition.prerequisite_order,
                prepared,
                |_, _| false,
            )?;
            let joined = join_lane_results(
                LaneJoinInput {
                    plan: &admission.partition,
                    prepared,
                    prefix: &prefix,
                    phase: &main.phase,
                    deadline,
                },
                coverage,
                &workspace_digest,
                |gate, observed| match observed["notApplicableReason"].as_str() {
                    Some("confirmed_unaffected_by_tested_source") => {
                        observed["coverageClaimed"] == false
                            && optional_impact(prepared, gate, Some(&verified), hci.as_ref())
                                .is_some_and(|witness| {
                                    witness["state"] == "confirmed_unaffected"
                                        && witness == observed["testedImpact"]
                                })
                    }
                    Some("deferred_until_synchronized_main") => {
                        is_post_merge_documentation_gate(&gate.id)
                    }
                    Some("unattached_source_no_terminal_records") => {
                        is_post_merge_documentation_gate(&gate.id)
                            && source_only_terminal_records_unavailable(&prepared.repository)
                    }
                    _ => false,
                },
            )?;
            verify_exact_source(binding, &prepared.repository, deadline)?;
            publish_join(prepared, joined, deadline)?;
        }
    }
    output(prepared, true)?;
    Ok(0)
}

fn require_complete_main_phase(phase: &Value, interrupted: bool) -> Result<()> {
    if !interrupted && phase["complete"] == true {
        return Ok(());
    }
    let incomplete = phase["gates"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|gate| !matches!(gate["state"].as_str(), Some("passed" | "not_applicable")))
        .take(8)
        .map(|gate| json!({"gateId":gate["id"],"state":gate["state"],"failureCode":gate["failureCode"]}))
        .collect::<Vec<_>>();
    anyhow::bail!(
        "Linux repository gate lane incomplete (interrupted={interrupted}): terminals {}; causes {}",
        json!(incomplete),
        phase["failureRoots"]
    );
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MainResult {
    prefix: Value,
    phase: Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity() -> Identity {
        Identity {
            run: "123".into(),
            attempt: "1".into(),
            repository: "synthetic/core".into(),
            tested_revision: "a".repeat(40),
            verified_binding_digest: digest(b"exact gate plan binding"),
        }
    }

    #[test]
    fn missing_or_malformed_lane_has_no_canonical_completion() {
        let folder = tempfile::tempdir().unwrap();
        let repo = folder.path().canonicalize().unwrap();
        fs::create_dir(repo.join("target")).unwrap();
        let expected = identity();
        let prepared = crate::local_repository_gates::admitted_phase_tests::registered_fixture(
            repo.clone(),
            expected.tested_revision.clone(),
        );
        assert!(observed::<Value>(&prepared, WORKSPACE, "workspace", &expected).is_err());
        fs::write(repo.join(WORKSPACE), br#"{"version":1,"role":"workspace"}"#).unwrap();
        assert!(observed::<Value>(&prepared, WORKSPACE, "workspace", &expected).is_err());
        assert!(!repo.join("target/repository-gates.json").exists());
        assert!(!repo.join("target/workspace-package-coverage.json").exists());
    }

    #[test]
    fn incomplete_main_keeps_the_failing_gate_even_without_phase_roots() {
        let phase = json!({"complete":false,"failureRoots":[],"gates":[
            {"id":"passing_prefix","state":"passed"},
            {"id":"failed_native_fixture","state":"failed","failureCode":"native_gate_failure"},
        ]});
        let diagnostic = require_complete_main_phase(&phase, false)
            .unwrap_err()
            .to_string();
        assert!(diagnostic.contains("failed_native_fixture"));
        assert!(diagnostic.contains("native_gate_failure"));
        assert!(!diagnostic.contains("passing_prefix"));
        assert!(require_complete_main_phase(&json!({"complete":true}), false).is_ok());
    }

    #[test]
    fn no_role_run_attempt_candidate_or_plan_substitution() {
        let original = identity();
        let validate = |role: &str, identity: Identity| {
            validate_observation(
                Observation {
                    version: 1,
                    role: role.into(),
                    identity,
                    result: true,
                },
                "workspace",
                &original,
            )
        };
        assert!(validate("workspace", original.clone()).unwrap());
        assert!(validate("main", original.clone()).is_err());
        for mutate in [
            (|id: &mut Identity| id.run.push('4')) as fn(&mut Identity),
            |id| id.attempt = "2".into(),
            |id| id.repository.push('x'),
            |id| id.tested_revision = "b".repeat(40),
            |id| id.verified_binding_digest = digest(b"different verified plan"),
        ] {
            let mut stale = original.clone();
            mutate(&mut stale);
            assert!(validate("workspace", stale).is_err());
        }
    }
}
