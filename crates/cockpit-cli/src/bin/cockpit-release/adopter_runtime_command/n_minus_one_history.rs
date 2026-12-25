use std::{
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{append_step, require_n_minus_one_root};
use crate::staged_attempt_validation::file_sha256;

#[derive(Debug, Args)]
pub(crate) struct Inputs {
    #[arg(value_enum)]
    pub(super) operation: Operation,
    #[arg(long)]
    pub(super) run_root: PathBuf,
    #[arg(long)]
    pub(super) output: PathBuf,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
pub(super) enum Operation {
    Capture,
    Verify,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryDigest<'a> {
    schema_version: u8,
    old_evidence_digest: &'a str,
    new_evidence_digest: &'a str,
    result: &'static str,
}

pub(crate) fn run(inputs: Inputs) -> Result<ExitCode> {
    run_with_reason(inputs, |reason| println!("{reason}"))
}

pub(super) fn run_with_reason(
    inputs: Inputs,
    report_failure: impl FnOnce(&str),
) -> Result<ExitCode> {
    let root = &inputs.run_root;
    require_n_minus_one_root(root, "historical evidence")?;
    let repository = root.join("old-control");
    let manifest = evidence_manifest(&repository)?;
    let before = root.join("evidence-before");
    let steps = root.join("steps.jsonl");
    match inputs.operation {
        Operation::Capture => {
            write_evidence(&before, &manifest)?;
            write_evidence(&inputs.output.join("evidence-before.sha256"), &manifest)?;
            append_step(&steps, "historical-evidence-captured", "passed", None, true)?;
        }
        Operation::Verify => {
            write_evidence(&root.join("evidence-after"), &manifest)?;
            if !fs::symlink_metadata(&before).is_ok_and(|metadata| metadata.is_file())
                || fs::read(&before)? != manifest
            {
                let reason = "historical evidence changed during migration";
                eprintln!("adopter upgrade acceptance failed: {reason}");
                report_failure(reason);
                return Ok(ExitCode::FAILURE);
            }
            let digest = format!("sha256:{}", hex::encode(Sha256::digest(&manifest)));
            let report = HistoryDigest {
                schema_version: 1,
                old_evidence_digest: &digest,
                new_evidence_digest: &digest,
                result: "byte-identical",
            };
            let mut bytes = serde_json::to_vec_pretty(&report)?;
            bytes.push(b'\n');
            write_evidence(&inputs.output.join("history-digest.json"), &bytes)?;
            append_step(
                &steps,
                "historical-evidence-preserved",
                "passed",
                None,
                true,
            )?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn write_evidence(path: &Path, bytes: &[u8]) -> Result<()> {
    fs::write(path, bytes).with_context(|| format!("write historical evidence {}", path.display()))
}

fn evidence_manifest(repository: &Path) -> Result<Vec<u8>> {
    let evidence = repository.join(".ai/evidence");
    for directory in [repository, &repository.join(".ai"), &evidence] {
        ensure!(
            fs::symlink_metadata(directory).is_ok_and(|metadata| metadata.is_dir()),
            "historical evidence requires a regular directory: {}",
            directory.display()
        );
    }
    let mut files = Vec::new();
    collect_evidence(&evidence, b".ai/evidence", &mut files)?;
    files.sort_unstable_by(|(left, _), (right, _)| left.cmp(right));
    let mut manifest = Vec::new();
    for (relative, path) in files {
        let digest = file_sha256(&path)
            .with_context(|| format!("hash historical evidence {}", path.display()))?;
        manifest.extend_from_slice(digest.as_bytes());
        manifest.extend_from_slice(b"  ");
        manifest.extend_from_slice(&relative);
        manifest.push(b'\n');
    }
    Ok(manifest)
}

fn collect_evidence(
    directory: &Path,
    relative_directory: &[u8],
    files: &mut Vec<(Vec<u8>, PathBuf)>,
) -> Result<()> {
    for entry in fs::read_dir(directory)
        .with_context(|| format!("read historical evidence directory {}", directory.display()))?
    {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_file() || file_type.is_dir() {
            let name = entry.file_name();
            let name = name.as_encoded_bytes();
            ensure!(
                !name.contains(&b'\n'),
                "historical evidence path contains a newline: {}",
                entry.path().display()
            );
            let relative = [relative_directory, b"/", name].concat();
            if file_type.is_dir() {
                collect_evidence(&entry.path(), &relative, files)?;
            } else {
                files.push((relative, entry.path()));
            }
        }
    }
    Ok(())
}
