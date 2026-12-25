use std::{ffi::OsString, fs, path::PathBuf, process::ExitCode};

use anyhow::{Context, Result, ensure};
use clap::Args;
use serde_json::Value;

use super::{NMinusOneCommands, append_step, require_n_minus_one_root};

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(long)]
    pub(super) run_root: PathBuf,
    #[arg(long)]
    pub(super) output: PathBuf,
    #[arg(long)]
    pub(super) work_item: String,
    #[arg(long)]
    pub(super) rustup_home: PathBuf,
    #[arg(long)]
    pub(super) rustup_toolchain: String,
    #[arg(long)]
    pub(super) path: OsString,
    #[arg(long)]
    pub(super) from_version: String,
    #[arg(long)]
    pub(super) from_digest: String,
    #[arg(long, requires = "repository_id")]
    pub(super) finish_and_archive: bool,
    #[arg(long, requires = "finish_and_archive")]
    pub(super) repository_id: Option<String>,
}

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode> {
    verify_and_archive(inputs, |reason| println!("{reason}"))
}

pub(super) fn verify_and_archive(
    inputs: Inputs,
    mut report_failure: impl FnMut(&str),
) -> Result<ExitCode> {
    let root = &inputs.run_root;
    require_n_minus_one_root(root, "verification")?;
    for name in ["adopter", "from", "home", "xdg", "tmp", "cargo"] {
        ensure!(
            fs::symlink_metadata(root.join(name))?.is_dir(),
            "invalid N-1 isolation directory: {name}"
        );
    }
    ensure!(
        !inputs.work_item.is_empty()
            && inputs
                .work_item
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
        "N-1 verification requires a literal Work Item ID"
    );
    let commands = NMinusOneCommands {
        root,
        output: &inputs.output,
        rustup_home: &inputs.rustup_home,
        rustup_toolchain: &inputs.rustup_toolchain,
        path: &inputs.path,
    };
    let repository = root.join("adopter");
    let contract = repository.join(format!(
        ".ai/work-items/active/{}.contract.json",
        inputs.work_item
    ));
    let repo = repository.into_os_string();
    let work_item = OsString::from(inputs.work_item.as_str());
    for (step, arguments) in [
        (
            "old-preflight",
            vec![
                "preflight".into(),
                "--repo".into(),
                repo.clone(),
                "--contract".into(),
                contract.into_os_string(),
            ],
        ),
        (
            "old-checkpoint",
            vec![
                "checkpoint".into(),
                "--repo".into(),
                repo.clone(),
                "--id".into(),
                work_item.clone(),
            ],
        ),
        (
            "old-verify",
            vec![
                "verify".into(),
                "--repo".into(),
                repo.clone(),
                "--work-item".into(),
                work_item.clone(),
                "--workers".into(),
                "1".into(),
            ],
        ),
    ] {
        let status = run_step(&commands, step, arguments, &mut report_failure);
        if status != ExitCode::SUCCESS {
            return Ok(status);
        }
    }
    let verification = fs::read(inputs.output.join("old-verify.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let proof = "old-verify-runtime-identity";
    let steps = root.join("steps.jsonl");
    if verification.is_some_and(|value| {
        value["runtimeVersion"].as_str() == Some(inputs.from_version.as_str())
            && value["runtimeDigest"].as_str() == Some(inputs.from_digest.as_str())
    }) {
        append_step(&steps, proof, "passed", None, true)?;
    } else if inputs.from_version.starts_with("0.1.") || inputs.from_version == "0.2.0" {
        append_step(
            &steps,
            proof,
            "not_applicable",
            Some("historical Runtime predates verify identity fields"),
            true,
        )?;
    } else {
        let reason = "old verification output lacks old Runtime identity";
        eprintln!("adopter upgrade acceptance failed: {reason}");
        report_failure(reason);
        return Ok(ExitCode::FAILURE);
    }
    let status = run_step(
        &commands,
        "old-status-after-verify",
        vec![
            "work-item".into(),
            "status".into(),
            "--repo".into(),
            repo.clone(),
            "--id".into(),
            work_item.clone(),
            "--json".into(),
        ],
        &mut report_failure,
    );
    if status != ExitCode::SUCCESS || !inputs.finish_and_archive {
        return Ok(status);
    }
    let repository_id = inputs
        .repository_id
        .as_deref()
        .context("missing repository identity")?;
    if let Err(error) = super::n_minus_one_finish_status::validate(
        &inputs.output.join("old-status-after-verify.json"),
        &inputs.work_item,
        repository_id,
    ) {
        eprintln!("{error:#}");
        let reason = "old Runtime status is not a fresh, identity-bound finish admission";
        eprintln!("adopter upgrade acceptance failed: {reason}");
        report_failure(reason);
        return Ok(ExitCode::FAILURE);
    }
    for (step, action) in [("old-finish", "finish"), ("old-archive", "archive")] {
        let status = run_step(
            &commands,
            step,
            vec![
                action.into(),
                "--repo".into(),
                repo.clone(),
                "--id".into(),
                work_item.clone(),
            ],
            &mut report_failure,
        );
        if status != ExitCode::SUCCESS {
            return Ok(status);
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn run_step(
    commands: &NMinusOneCommands<'_>,
    step: &str,
    arguments: Vec<OsString>,
    report_failure: impl FnOnce(&str),
) -> ExitCode {
    let name = format!("{step}.json");
    let status = match commands.run(&name, arguments) {
        Ok(status) => status,
        Err(error) => {
            eprintln!("cockpit-release: {error}");
            ExitCode::FAILURE
        }
    };
    if status != ExitCode::SUCCESS {
        report_failure(&format!("{name} failed"));
    }
    status
}
