use anyhow::{Context, Result, ensure};
use clap::Parser;
use cockpit_core::Digest;
use serde_json::{Value, json};
use std::{env, ffi::OsString, path::PathBuf};

const CHILD: &str = "release-tests-owned-source-component";
#[path = "cockpit-release-tests-owner/capture.rs"]
mod capture;
use capture::{owned_capture, owned_capture_with_environment};
#[path = "cockpit-release-tests-owner/proof_acceptance.rs"]
mod proof_acceptance;
use proof_acceptance::decode_proofs;
#[path = "cockpit-release-tests-owner/provider.rs"]
mod provider;
#[path = "cockpit-release-tests-owner/source.rs"]
mod source;
use source::{SourceSnapshot, cutoff, source_snapshot, verify_owner_job_context, verify_tools};

#[path = "cockpit-release-tests-owner/source_role_checkout.rs"]
mod source_role_checkout;
#[path = "cockpit-release-tests-owner/staging.rs"]
mod staging;

#[derive(Parser)]
struct Request {
    #[arg(long)]
    stage_reviewed_tools: bool,
    #[arg(long)]
    controller: PathBuf,
    #[arg(long)]
    source: PathBuf,
    #[arg(long)]
    scratch: PathBuf,
    #[arg(long)]
    approved_repository_id: u64,
    #[arg(long)]
    approval_id: String,
    #[arg(long)]
    approved_run_id: u64,
    #[arg(long)]
    approved_issued_at: u64,
    #[arg(long)]
    curl_sha256: String,
    #[arg(long)]
    approved_origin: String,
    #[arg(long)]
    approved_controller: String,
    #[arg(long)]
    approved_workflow_blob: String,
    #[arg(long)]
    base: String,
    #[arg(long)]
    baseline_ref: String,
    #[arg(long)]
    head: String,
    #[arg(long)]
    candidate_ref: String,
    #[arg(long)]
    tree: String,
    #[arg(long)]
    runtime: PathBuf,
    #[arg(long)]
    runtime_sha256: String,
    #[arg(long)]
    cargo: PathBuf,
    #[arg(long)]
    cargo_sha256: String,
    #[arg(long)]
    rustc: PathBuf,
    #[arg(long)]
    rustc_sha256: String,
    #[arg(long)]
    rustup: PathBuf,
    #[arg(long)]
    rustup_sha256: String,
    #[arg(long)]
    cargo_home: PathBuf,
    #[arg(long)]
    rustup_home: PathBuf,
    #[arg(long)]
    formal: PathBuf,
    #[arg(long)]
    formal_sha256: String,
    #[arg(long)]
    verus: PathBuf,
    #[arg(long)]
    verus_sha256: String,
    #[arg(long)]
    proof_cargo_sha256: String,
    #[arg(long)]
    proof_rustc_sha256: String,
    #[arg(long)]
    solver_sha256: String,
    #[arg(long)]
    verus_tool_root: PathBuf,
    #[arg(long)]
    approved_expires_at: u64,
}

#[path = "cockpit-release-tests-owner/source_acceptance.rs"]
mod source_acceptance;
use source_acceptance::{Scope as SourceAcceptanceScope, decode_component};

fn run(request: Request) -> Result<Value> {
    ensure!(
        cfg!(all(
            target_os = "linux",
            target_arch = "x86_64",
            target_env = "gnu"
        )),
        "the common source component must run on the enrolled Linux owner"
    );
    let observed_job = verify_owner_job_context(&request)?;
    let deadline = cutoff(request.approved_expires_at)?;
    let initial = source_snapshot(&request, deadline)?;
    source::verify_bootstrap_tools(&request, deadline)?;
    let verified_job =
        provider::read_approved_in_progress_job(&request, &observed_job, &initial, deadline)?;
    let source_role = if request.stage_reviewed_tools {
        staging::prepare(&request, deadline)?;
        ensure!(
            source_snapshot(&request, deadline)? == initial,
            "candidate changed during owned tool preparation"
        );
        Some(source_role_checkout::PreparedCheckout::prepare(
            &request.source,
            &request.scratch,
            &request.base,
            &initial,
            deadline,
        )?)
    } else {
        None
    };
    verify_tools(&request, deadline)?;
    let argv_paths = [
        &request.source,
        &request.cargo,
        &request.cargo_home,
        &request.rustup_home,
    ]
    .into_iter()
    .map(|path| {
        path.to_str()
            .context("pinned source/tool path must be UTF-8")
    })
    .collect::<Result<Vec<_>>>()?;
    let mut argv: Vec<String> = [
        "__release-tests-source-diagnostic",
        "--local-component",
        "--repo",
        argv_paths[0],
        "--base",
        request.base.as_str(),
        "--head",
        request.head.as_str(),
        "--tree",
        request.tree.as_str(),
        "--cargo",
        argv_paths[1],
        "--cargo-home",
        argv_paths[2],
        "--rustup-home",
        argv_paths[3],
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();

    if let Some(role) = &source_role {
        role.verify(&request.base, &initial, deadline)?;
        argv.extend([
            "--source-role-checkout".into(),
            role.root()
                .to_str()
                .context("source-role path must be UTF-8")?
                .to_owned(),
        ]);
    }
    let output = owned_capture(&request, &request.runtime, CHILD, argv, deadline);
    if let Some(role) = &source_role {
        role.verify(&request.base, &initial, deadline)?;
    }
    let output = output?;
    ensure!(
        source_snapshot(&request, deadline)? == initial,
        "scope changed during owned source execution"
    );
    verify_tools(&request, deadline)?;
    let mut review = decode_component(
        &output,
        SourceAcceptanceScope {
            repository: &request.source,
            base: &request.base,
            head: &request.head,
            tree: &request.tree,
            manifest: &initial.manifest,
            lock: &initial.lock,
            runtime: &request.runtime,
            runtime_digest: &request.runtime_sha256,
            deadline,
        },
    )?;
    let schedule_bytes = owned_capture(
        &request,
        &request.formal,
        "release-tests-proof-schedule",
        vec!["--describe-release-tests-proof-schedule".into()],
        deadline,
    )?;
    let schedule: Value = serde_json::from_slice(&schedule_bytes)?;
    ensure!(
        schedule["schemaVersion"] == 1
            && schedule["kind"] == "release_tests_registered_proof_schedule"
            && schedule["formalAcceptance"] == false,
        "formal tool failed to project its own registered proof schedule"
    );
    let proof_toolchain = schedule["toolchain"]
        .as_str()
        .context("formal toolchain projection unavailable")?;
    source::verify_proof_tool_inputs(&request, proof_toolchain)?;
    let proof_argv = vec![
        "--observe-release-test-only".into(),
        request
            .source
            .to_str()
            .context("candidate path not UTF-8")?
            .into(),
        request.base.clone(),
        request.head.clone(),
        request.tree.clone(),
        Digest::sha256_bytes(&initial.manifest).as_str().into(),
        Digest::sha256_bytes(&initial.lock).as_str().into(),
        request
            .verus
            .to_str()
            .context("Verus path not UTF-8")?
            .into(),
        request
            .verus_tool_root
            .to_str()
            .context("verifier tool root not UTF-8")?
            .into(),
        format!("sha256:{}", request.verus_sha256),
        format!("sha256:{}", request.rustup_sha256),
    ];
    let proofs = owned_capture(
        &request,
        &request.formal,
        "release-tests-owned-proof-component",
        proof_argv,
        deadline,
    )?;
    ensure!(
        source_snapshot(&request, deadline)? == initial,
        "scope changed during owned proof execution"
    );
    verify_tools(&request, deadline)?;
    source::verify_proof_tool_inputs(&request, proof_toolchain)?;
    review["proofs"] = decode_proofs(&proofs, &schedule, &request, &initial)?;
    let final_job =
        provider::read_approved_in_progress_job(&request, &observed_job, &initial, deadline)?;
    ensure!(
        final_job == verified_job,
        "provider changed the approved source component job"
    );
    review["observedLocalJob"] = json!({
        "repository": observed_job.repository,
        "repositoryId": request.approved_repository_id,
        "run": observed_job.run,
        "attempt": observed_job.attempt,
        "job": verified_job,
        "workflowCommit": request.approved_controller,
        "workflowBlob": request.approved_workflow_blob
    });
    Ok(review)
}

fn main() {
    let mut args = env::args_os().skip(1);
    if args.next().as_deref() == Some(std::ffi::OsStr::new("--verify-local-source-terminal")) {
        match source_acceptance::verify_local(args) {
            Ok(summary) => println!("{summary}"),
            Err(error) => {
                eprintln!("local source terminal readback refused: {error:#}");
                std::process::exit(1);
            }
        }
        return;
    }
    if env::args_os()
        .skip(1)
        .eq([OsString::from("__verification-supervisor")])
    {
        match cockpit_verification::run_verification_supervisor_stdio() {
            Ok(()) => return,
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
    }
    match run(Request::parse()) {
        Ok(component) => println!("{component}"),
        Err(error) => {
            eprintln!("owned source component did not complete: {error:#}");
            std::process::exit(1);
        }
    }
}
