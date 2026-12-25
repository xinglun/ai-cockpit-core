use std::{
    fs,
    io::{Seek, Write},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
};

use anyhow::{Context, Result, ensure};
use cockpit_verification::gate_plan::GatePlan;
use serde_json::{Value, json};

use super::{git, read_workflow_release_plan, revision};
use crate::local_repository_gates::{read_json_regular, resolve_repo_file, resolve_target_output};

const ROUTE: &str = "target/release-quality-route.json";
const MANIFEST: &str = "tests/ci/repository_gate_manifest.json";
const FAILURE: &str = "target/release-preflight-failure.json";
const GOVERNANCE: &str = "target/release-governance-binding.json";

fn write_receipt(root: &Path, path: &str, receipt: &Value) -> Result<()> {
    let target = root.join("target");
    ensure!(
        target.canonicalize()? == target,
        "release receipt directory must belong to the workflow checkout"
    );
    let output = tempfile::NamedTempFile::new_in(target)?;
    serde_json::to_writer_pretty(output.as_file(), receipt)?;
    writeln!(output.as_file())?;
    output.persist(root.join(path))?;
    Ok(())
}

fn selected_source(workflow: &Path, expected: &str) -> Result<PathBuf> {
    let source = workflow.join("release-source");
    ensure!(
        source.canonicalize()? == source,
        "release source must be the selected checkout"
    );
    let head = git(&source, &["--no-replace-objects", "rev-parse", "HEAD"])
        .context("read release source revision")?;
    ensure!(
        revision(expected) && head.stdout.strip_suffix(b"\n") == Some(expected.as_bytes()),
        "selected release checkout does not match the resolved source revision"
    );
    Ok(source)
}

fn gate_plan(source: &Path, base: &str, head: &str, contract: Option<&str>) -> Result<Command> {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .arg("gate-plan")
        .arg("--repo")
        .arg(source)
        .arg("--manifest")
        .arg(source.join(MANIFEST))
        .args([
            "--base", base, "--head", head, "--stage", "release", "--risk", "high",
        ])
        .arg("--receipt")
        .arg(resolve_target_output(source, Path::new(ROUTE))?);
    if let Some(contract) = contract.filter(|value| !value.is_empty()) {
        command.arg("--contract").arg(resolve_repo_file(
            source,
            Path::new(contract),
            "release source Contract",
        )?);
    }
    Ok(command)
}

fn status_code(status: ExitStatus) -> i32 {
    crate::no_warnings::child_exit_code(&status)
}

pub(super) fn plan_route(workflow: &Path) -> Result<i32> {
    let envelope = read_workflow_release_plan(workflow)?;
    ensure!(
        std::env::var("RELEASE_PLAN_DIGEST").as_deref() == Ok(envelope.plan_digest.as_str()),
        "release route requires the same-run verified ReleasePlan"
    );
    let request = envelope.plan.request;
    let source = selected_source(workflow, &request.source_revision)?;
    ensure!(
        matches!(
            request.mode,
            cockpit_protocol::ReleaseMode::NormalRelease
                | cockpit_protocol::ReleaseMode::SourceOnlyRelease
        ),
        "retired or acceptance-only release mode cannot plan fresh release gates"
    );
    let manifest = Path::new(MANIFEST);
    let manifest_bytes = fs::read(resolve_repo_file(
        &source,
        manifest,
        "selected release manifest",
    )?)?;
    ensure!(
        manifest_bytes
            == fs::read(resolve_repo_file(
                workflow,
                manifest,
                "workflow release manifest",
            )?)?,
        "release source requires the registered workflow manifest"
    );
    let registered_manifest = cockpit_verification::gate_plan::load_manifest(&manifest_bytes)
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    crate::release_native_applicability::validate_all_hosts(&registered_manifest)
        .map_err(anyhow::Error::msg)
        .context("release native applicability inventory rejected before platform fanout")?;
    ensure!(
        git(&source, &["check-ignore", "--quiet", "--", ROUTE]).is_some(),
        "release route must use the selected source's ignored output directory"
    );
    let contract = request
        .source_contract_path
        .as_deref()
        .or(request.contract_path.as_deref());
    let status = gate_plan(
        &source,
        &request.base_revision,
        &request.source_revision,
        contract,
    )?
    .status()?;
    if !status.success() {
        let code = status_code(status);
        write_receipt(
            workflow,
            FAILURE,
            &json!({
                "schemaVersion": 1,
                "kind": "release_preflight_failure",
                "state": "failed",
                "failureCode": "release_quality_route_failed",
                "exitCode": code,
            }),
        )?;
        return Ok(code);
    }
    let selected_receipt = resolve_repo_file(&source, Path::new(ROUTE), "selected release route")?;
    let workflow_receipt = resolve_target_output(workflow, Path::new(ROUTE))?;
    let mut temporary = tempfile::NamedTempFile::new_in(workflow.join("target"))?;
    std::io::copy(
        &mut fs::File::open(selected_receipt)?,
        temporary.as_file_mut(),
    )?;
    temporary.as_file_mut().rewind()?;
    let route: GatePlan = serde_json::from_reader(temporary.as_file())?;
    route
        .validate_receipt_digest()
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    ensure!(
        route.stage == "release"
            && route.head_revision == request.source_revision
            && route.base_revision == request.base_revision
            && !route.execution_order.is_empty(),
        "Release gate plan lost its selected source binding"
    );
    temporary.persist(workflow_receipt)?;
    write_receipt(
        workflow,
        GOVERNANCE,
        &json!({
            "schemaVersion": 1,
            "kind": "release_governance_binding",
            "state": "ready",
            "execution": {"workflowRevision": request.head_revision},
            "governance": {
                "workItemId": request.work_item_id,
                "contractPath": request.contract_path,
                "contractDigest": request.contract_digest,
                "baseRevision": request.base_revision,
            },
            "sourceVerification": {
                "workItemId": request.source_work_item_id,
                "contractPath": request.source_contract_path,
                "contractDigest": request.source_contract_digest,
                "baseRevision": request.base_revision,
                "releaseSourceRevision": request.source_revision,
                "selectionMethod": Value::Null,
            },
        }),
    )?;
    println!(
        "release pre-CI plan (not evidence): {}",
        json!({
            "selection": "full",
            "testedRevision": route.head_revision,
            "selectedGateIds": route.execution_order,
            "selectorValidation": "pending_native",
            "coverageClaimed": false
        })
    );
    Ok(0)
}

pub(super) fn enforce_policy(workflow: &Path) -> Result<i32> {
    let baseline = std::env::var("GITHUB_WORKFLOW_SHA").unwrap_or_default();
    let actual_route = || {
        let path = resolve_repo_file(workflow, Path::new(ROUTE), "release route")?;
        read_json_regular::<GatePlan>(&path, "release route")
    };
    let route = actual_route();
    let head = route
        .as_ref()
        .map(|route| route.head_revision.as_str())
        .unwrap_or_default();
    let record = |failure, code, detail| {
        write_receipt(
            workflow,
            FAILURE,
            &json!({
                "schemaVersion": 1,
                "kind": "release_preflight_failure",
                "state": "failed",
                "failureCode": failure,
                "policyBaselineRevision": baseline,
                "sourceRevision": head,
                "detail": detail,
                "exitCode": code,
            }),
        )?;
        eprintln!("{detail}");
        Ok(code)
    };
    if !revision(&baseline) {
        return record(
            "rust_only_source_policy_baseline_unavailable",
            1,
            "Rust-only source policy requires the workflow commit as its acceptance baseline",
        );
    }
    let expected = std::env::var("SOURCE_REVISION")?;
    if head.is_empty() || head != expected {
        return record(
            "rust_only_source_route_binding_invalid",
            1,
            "Rust-only source policy route does not bind the selected release source",
        );
    }
    let source = selected_source(workflow, head)?;
    if git(
        &source,
        &["cat-file", "-e", &format!("{baseline}^{{commit}}")],
    )
    .is_none()
    {
        return record(
            "rust_only_source_policy_baseline_missing",
            1,
            "Rust-only source policy workflow baseline is unavailable in the selected source history",
        );
    }
    let route = route
        .as_ref()
        .map_err(|error| anyhow::anyhow!("{error:#}"))?;
    let published = fs::read(resolve_repo_file(
        workflow,
        Path::new(ROUTE),
        "release route",
    )?)?;
    let prepared = resolve_repo_file(&source, Path::new(ROUTE), "selected release route");
    if !prepared
        .and_then(|path| fs::read(path).map_err(Into::into))
        .is_ok_and(|bytes| bytes == published)
    {
        return record(
            "release_quality_route_validation_failed",
            1,
            "Rust validation of the selected release route failed",
        );
    }
    let validation = gate_plan(
        &source,
        &route.base_revision,
        head,
        route.contract_path.as_deref(),
    )?
    .arg("--validate-receipt")
    .stdout(Stdio::null())
    .status()?;
    if !validation.success() {
        return record(
            "release_quality_route_validation_failed",
            status_code(validation),
            "Rust validation of the selected release route failed",
        );
    }
    let policy = Command::new(std::env::current_exe()?)
        .arg("__first-party-script-policy")
        .arg("--repo")
        .arg(source)
        .args([
            "--base",
            &baseline,
            "--head",
            head,
            "--require-green-file-sizes",
        ])
        .status()?;
    if policy.code() == Some(crate::first_party_script_policy::SOURCE_BUDGET_EXIT) {
        return record(
            "source_file_budget_exceeded",
            status_code(policy),
            "split the listed Core files by responsibility and recheck until green",
        );
    }
    if !policy.success() {
        return record(
            "rust_only_source_policy_failed",
            status_code(policy),
            "selected release source failed the Rust-only source policy",
        );
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn release_gate_plan_builder_uses_the_current_rust_binary_and_exact_selected_source_argv() {
        let fixture = tempfile::tempdir().unwrap();
        let workflow = fixture.path().canonicalize().unwrap();
        let source = workflow.join("release-source");
        let contract = "synthetic.contract.json";
        fs::create_dir(&source).unwrap();
        fs::write(workflow.join(contract), b"workflow-side fixture").unwrap();
        fs::write(source.join(contract), b"selected-source fixture").unwrap();
        let program = std::env::current_exe().unwrap();

        for contract_input in [None, Some(contract)] {
            let command = gate_plan(&source, "synthetic-base", "synthetic-head", contract_input)
                .expect("construct native gate plan command without running it");
            let mut expected = vec![
                OsString::from("gate-plan"),
                "--repo".into(),
                source.as_os_str().into(),
                "--manifest".into(),
                source
                    .join("tests/ci/repository_gate_manifest.json")
                    .into_os_string(),
                "--base".into(),
                "synthetic-base".into(),
                "--head".into(),
                "synthetic-head".into(),
                "--stage".into(),
                "release".into(),
                "--risk".into(),
                "high".into(),
                "--receipt".into(),
                source
                    .join("target/release-quality-route.json")
                    .into_os_string(),
            ];
            if contract_input.is_some() {
                expected.extend(["--contract".into(), source.join(contract).into_os_string()]);
            }
            assert_eq!(command.get_program(), program.as_os_str());
            assert!(
                command
                    .get_args()
                    .eq(expected.iter().map(OsString::as_os_str))
            );
        }

        assert!(!source.join("target/release-quality-route.json").exists());
        assert!(!workflow.join("target").exists());
    }
}
