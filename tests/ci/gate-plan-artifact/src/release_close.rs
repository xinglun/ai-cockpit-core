use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

#[path = "../../../../crates/cockpit-verification/src/current_release_documentation.rs"]
mod current_release_documentation;

#[path = "release_close/intel.rs"]
mod intel;

#[path = "release_close/public.rs"]
mod public;

#[path = "release_close/scoped_public.rs"]
mod scoped_public;

use intel::{close_intel, run_public_intel, seal_intel_publication};
use public::{
    PublicReceipt, restore_public, restore_selected_handoff, restore_version_rerun,
    select_public_pair, verify_version,
};

struct Close<'a> {
    input: &'a Path,
    tag: &'a str,
    commit: &'a str,
    provider_id: Option<u64>,
    validator: Option<&'a Path>,
    mode: &'a str,
    plan: &'a str,
    work_item: &'a str,
    contract: &'a str,
    source_run: Option<u64>,
    jobs: Jobs,
}

struct Jobs {
    handoff: String,
    version: String,
    install: String,
    upgrade: String,
    preflight: String,
}

impl Jobs {
    fn read(mode: &str) -> Result<Self> {
        let acceptance = |key| {
            if mode == "close_only" {
                Ok("success".into())
            } else {
                env::var(key)
            }
        };
        Ok(Self {
            handoff: acceptance("HANDOFF")?,
            version: acceptance("VERSION_CONSISTENCY")?,
            install: acceptance("INSTALL")?,
            upgrade: acceptance("UPGRADE")?,
            preflight: env::var("INPUT_PREFLIGHT")?,
        })
    }
}

fn main() {
    match run() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            eprintln!("release close: {error:#}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<i32> {
    let scratch = PathBuf::from(env::var_os("RUNNER_TEMP").context("RUNNER_TEMP missing")?);
    let output = scratch.join("release-close");
    match env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [operation] if operation == "export-writer-identity" => {
            export_writer_identity().map(|()| 0)
        }
        [operation] if operation == "probe-writer" => Ok(0),
        [operation] if operation == "write" => write_receipt(&scratch, &output).map(|()| 0),
        [operation] if operation == "restore-recovery" => {
            restore_recovery(&env::current_dir()?).map(|()| 0)
        }
        [operation] if operation == "restore-rerun" => {
            restore_rerun(&env::current_dir()?).map(|()| 0)
        }
        [operation] if operation == "restore-version-rerun" => {
            restore_version_rerun(&scratch).map(|()| 0)
        }
        [operation] if operation == "restore-public-install" => {
            restore_public(&scratch, PublicReceipt::Install).map(|()| 0)
        }
        [operation] if operation == "restore-public-upgrade" => {
            restore_public(&scratch, PublicReceipt::Upgrade).map(|()| 0)
        }
        [operation] if operation == "restore-public-handoff" => {
            restore_public(&scratch, PublicReceipt::Handoff).map(|()| 0)
        }
        [operation] if operation == "restore-selected-handoff" => {
            restore_selected_handoff().map(|()| 0)
        }
        [operation] if operation == "select-public-pair" => select_public_pair().map(|()| 0),
        [operation] if operation == "verify-version" => verify_version(&scratch),
        [operation] if operation == "intel-close" => close_intel(&scratch).map(|()| 0),
        [operation] if operation == "intel-documentation-evidence" => {
            intel::intel_documentation_evidence(&scratch).map(|()| 0)
        }
        [operation] if operation == "intel-documentation-check" => {
            intel::intel_documentation_check(&scratch).map(|()| 0)
        }
        [operation] if operation == "intel-public" => run_public_intel(&scratch).map(|()| 0),
        [operation] if operation == "intel-publish-handoff" => {
            seal_intel_publication(&scratch).map(|()| 0)
        }
        [operation] if operation == "require-passed" => {
            ensure!(
                read_json(&output.join("release-close.json"))
                    .is_some_and(|receipt| receipt["state"] == "passed"),
                "release close receipt is not passed; the close job must remain failed"
            );
            Ok(0)
        }
        _ => bail!("unknown release evidence operation"),
    }
}

fn export_writer_identity() -> Result<()> {
    let attempt = env::var("GITHUB_RUN_ATTEMPT")?;
    ensure!(
        attempt
            .parse::<u64>()
            .is_ok_and(|value| value > 0 && value.to_string() == attempt),
        "close writer producer requires a positive canonical attempt number"
    );
    let writer = env::current_exe().context("cannot identify the current close evidence writer")?;
    let digest = digest(&writer)?.context("close evidence writer is not a file")?;
    let checksum = digest
        .strip_prefix("sha256:")
        .context("close evidence writer digest is not SHA-256")?;
    let mut output = fs::OpenOptions::new()
        .append(true)
        .open(env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?)?;
    writeln!(output, "sha256={checksum}\nattempt={attempt}")?;
    Ok(())
}

struct ReceiptArtifact {
    stem: String,
    folder: &'static str,
    receipt: &'static str,
}

fn receipt_artifacts(tag: &str) -> [ReceiptArtifact; 4] {
    [
        ReceiptArtifact {
            stem: "ai-cockpit-publish-handoff".into(),
            folder: "handoff",
            receipt: "homebrew-handoff.json",
        },
        ReceiptArtifact {
            stem: "post-release-version-consistency".into(),
            folder: "version",
            receipt: "version-consistency.json",
        },
        ReceiptArtifact {
            stem: format!("release-adopter-acceptance-{tag}"),
            folder: "install",
            receipt: "acceptance.json",
        },
        ReceiptArtifact {
            stem: format!("release-adopter-upgrade-{tag}"),
            folder: "upgrade",
            receipt: "acceptance.json",
        },
    ]
}

fn restore_recovery(root: &Path) -> Result<()> {
    let input = root.join("close-inputs");
    fs::create_dir_all(&input)?;
    let result = restore_recovery_inputs(root);
    let diagnostic = result
        .as_ref()
        .err()
        .map(|error| format!("{error:#}\n"))
        .unwrap_or_default();
    fs::write(input.join("reuse-validation.error"), diagnostic)?;
    if result.is_err() {
        fs::write(
            input.join("reuse-validation.failure"),
            "close-only acceptance evidence restore failed\n",
        )?;
    }
    Ok(())
}

fn restore_recovery_inputs(root: &Path) -> Result<()> {
    let id = env::var("SOURCE_RUN_ID")?;
    ensure!(
        id.parse::<u64>()
            .is_ok_and(|value| value > 0 && value.to_string() == id),
        "close-only recovery requires a numeric reuse_acceptance_run_id"
    );
    ensure!(
        id != env::var("CURRENT_RUN_ID")?,
        "close-only recovery cannot reuse the current workflow run"
    );
    let repository = env::var("GITHUB_REPOSITORY")?;
    let run = gh_json(
        root,
        &[
            "run",
            "view",
            &id,
            "--repo",
            &repository,
            "--json",
            "conclusion,event,workflowName,headSha,jobs",
        ],
    )?;
    ensure!(
        successful_acceptance_run(&run),
        "source run must be a release workflow with all required acceptance jobs successful"
    );
    let listing = gh_json(
        root,
        &[
            "api",
            &format!("repos/{repository}/actions/runs/{id}/artifacts"),
        ],
    )?;
    let artifacts = listing["artifacts"]
        .as_array()
        .context("missing acceptance artifact inventory")?;
    for receipt in receipt_artifacts(&env::var("RELEASE_TAG")?) {
        let prefix = format!("{}-", receipt.stem);
        let name = select_artifact(artifacts, &prefix)
            .with_context(|| format!("no unexpired artifact matches {prefix}"))?;
        download(
            root,
            &repository,
            &id,
            name,
            &root.join("close-inputs").join(receipt.folder),
        )?;
    }
    let recovery_upgrade = read_json(&root.join("close-inputs/upgrade/acceptance.json"))
        .context("close-only recovery cannot verify the recorded N-1 receipt")?;
    let pages = public::public_inventory()
        .context("close-only recovery cannot verify published N-1; retry recovery when the provider is available")?;
    verify_recovery_predecessor(&pages, &env::var("RELEASE_TAG")?, &recovery_upgrade)?;
    Ok(())
}

fn verify_recovery_predecessor(
    pages: &[Vec<public::published_predecessor::PublishedRelease>],
    candidate: &str,
    receipt: &Value,
) -> Result<()> {
    use public::published_predecessor::{PairPurpose, select_published_predecessor};
    let selected = match receipt.get("fromTag") {
        Some(Value::Null) if receipt["adopterAcceptance"] == "not_applicable" => None,
        Some(Value::String(tag)) if receipt["adopterAcceptance"] != "not_applicable" => {
            Some(tag.as_str())
        }
        _ => anyhow::bail!("close-only recovery has no valid recorded N-1 selection"),
    };
    select_published_predecessor(pages, candidate, selected, PairPurpose::AfterPublication)
        .map_err(anyhow::Error::msg)
        .context("close-only recovery cannot verify recorded N-1; use an acceptance run with the correct predecessor")?;
    Ok(())
}

fn successful_acceptance_run(run: &Value) -> bool {
    run["workflowName"] == "ai-cockpit release evidence"
        && run["headSha"].as_str().is_some_and(|head| {
            cockpit_release_platform_verifier::shared_lower_hex::has_width(head, &[40])
        })
        && run["jobs"].as_array().is_some_and(|jobs| {
            [
                "publish_handoff",
                "post_release_version_consistency",
                "adopter_acceptance",
                "adopter_upgrade_acceptance",
            ]
            .iter()
            .all(|name| {
                jobs.iter()
                    .any(|job| job["name"] == *name && job["conclusion"] == "success")
            })
        })
}

fn select_artifact<'a>(artifacts: &'a [Value], prefix: &str) -> Option<&'a str> {
    artifacts
        .iter()
        .filter_map(|artifact| {
            let name = artifact["name"].as_str()?;
            (artifact["expired"] == false && name.starts_with(prefix))
                .then_some((artifact["created_at"].as_str().unwrap_or(""), name))
        })
        .max_by_key(|(timestamp, _)| *timestamp)
        .map(|(_, name)| name)
}

fn restore_rerun(root: &Path) -> Result<()> {
    let repository = env::var("GITHUB_REPOSITORY")?;
    let id = env::var("GITHUB_RUN_ID")?;
    let attempt: u64 = env::var("GITHUB_RUN_ATTEMPT")?.parse()?;
    let Some(previous) = attempt.checked_sub(1).filter(|previous| *previous > 0) else {
        return Ok(());
    };
    let receipts = receipt_artifacts(&env::var("RELEASE_TAG")?);
    let restore = |artifact: &ReceiptArtifact, name: &str| {
        let directory = root.join("close-inputs").join(artifact.folder);
        let expected = directory.join(name);
        if !expected.is_file() {
            let name = format!("{}-{id}-{previous}", artifact.stem);
            if download(root, &repository, &id, &name, &directory).is_err() {
                eprintln!(
                    "close input unavailable for this or the previous attempt: {}",
                    expected.display()
                );
            }
        }
    };
    for artifact in &receipts {
        restore(artifact, artifact.receipt);
    }
    for artifact in &receipts[2..] {
        restore(artifact, "phase-receipts.json");
    }
    Ok(())
}

fn gh_json(root: &Path, arguments: &[&str]) -> Result<Value> {
    let output = Command::new("gh")
        .current_dir(root)
        .args(arguments)
        .output()?;
    ensure!(
        output.status.success(),
        "GitHub query failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn download(root: &Path, repository: &str, run: &str, name: &str, target: &Path) -> Result<()> {
    fs::create_dir_all(target)?;
    let result = Command::new("gh")
        .current_dir(root)
        .args([
            "run", "download", run, "--repo", repository, "--name", name, "--dir",
        ])
        .arg(target)
        .output()?;
    ensure!(
        result.status.success(),
        "cannot download {name}: {}",
        String::from_utf8_lossy(&result.stderr).trim()
    );
    Ok(())
}

fn write_receipt(scratch: &Path, output: &Path) -> Result<()> {
    let root = env::current_dir()?;
    let tag = env::var("TAG")?;
    let commit = peeled_commit(&root, &tag)?;
    let repository = env::var("GITHUB_REPOSITORY")?;
    let provider = Command::new("gh")
        .current_dir(&root)
        .args(["api", &format!("repos/{repository}/releases/tags/{tag}")])
        .stderr(Stdio::null())
        .output();
    let provider_id = match provider {
        Ok(output) => {
            fs::write(scratch.join("close-release.json"), &output.stdout)?;
            if output.status.success() {
                serde_json::from_slice::<Value>(&output.stdout)
                    .ok()
                    .and_then(|release| release["id"].as_u64())
            } else {
                None
            }
        }
        Err(_) => None,
    };
    let executable = scratch.join("release-close-validator/release/cockpit-release");
    let validator = (env::var("VALIDATOR_BUILD").as_deref() == Ok("success")
        && executable_file(&executable))
    .then_some(executable.as_path());
    let mode = env::var("PLAN_MODE")?;
    let source_run = env::var("SOURCE_RUN_ID")?;
    let context = Close {
        input: &root.join("close-inputs"),
        tag: &tag,
        commit: &commit,
        provider_id,
        validator,
        mode: &mode,
        plan: &env::var("PLAN_DIGEST")?,
        work_item: &env::var("GOVERNANCE_WORK_ITEM_ID")?,
        contract: &env::var("GOVERNANCE_CONTRACT_DIGEST")?,
        source_run: if source_run.is_empty() {
            None
        } else {
            Some(source_run.parse()?)
        },
        jobs: Jobs::read(&mode)?,
    };
    let receipt = assemble(&context)?;
    save(output, &receipt)?;
    if receipt["state"] != "passed" {
        eprintln!("release close recorded failure; dependent acceptance was not executed");
    }
    Ok(())
}

fn peeled_commit(root: &Path, tag: &str) -> Result<String> {
    let reference = format!("refs/tags/{tag}^{{}}");
    let output = Command::new("git")
        .current_dir(root)
        .args(["ls-remote", "origin", &reference])
        .output()?;
    ensure!(
        output.status.success(),
        "cannot resolve release tag: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout)?;
    let (commit, actual_ref) = stdout
        .trim_end_matches(['\r', '\n'])
        .split_once('\t')
        .context("release tag has no peeled commit")?;
    ensure!(
        actual_ref == reference
            && cockpit_release_platform_verifier::shared_lower_hex::has_width(commit, &[40]),
        "release tag has an invalid or ambiguous peeled commit"
    );
    Ok(commit.to_owned())
}

fn assemble(close: &Close<'_>) -> Result<Value> {
    let jobs = &close.jobs;
    let handoff = close.input.join("handoff/homebrew-handoff.json");
    let lifecycle = close.input.join("preflight/release-lifecycle-handoff.json");
    let version = close.input.join("version/version-consistency.json");
    let install = close.input.join("install/acceptance.json");
    let install_phases = close.input.join("install/phase-receipts.json");
    let upgrade = close.input.join("upgrade/acceptance.json");
    let upgrade_phases = close.input.join("upgrade/phase-receipts.json");
    let mut reasons = Vec::new();
    if close.validator.is_none() {
        reasons.push("acceptance_validator_unavailable".into());
    }
    require_receipt(&mut reasons, &handoff, &jobs.handoff, "handoff");
    if jobs.preflight != "success"
        || !read_json(&lifecycle).is_some_and(|receipt| {
            receipt["kind"] == "release_lifecycle_handoff"
                && receipt["state"] == "ready"
                && receipt["planDigest"] == close.plan
                && receipt["governance"]["workItemId"] == close.work_item
                && receipt["governance"]["contractDigest"] == close.contract
                && receipt["runtimeIdentity"]["digest"]
                    .as_str()
                    .is_some_and(|s| s.starts_with("sha256:"))
        })
    {
        reasons.push("governance_binding_failed".into());
    }
    require_receipt(&mut reasons, &version, &jobs.version, "version_consistency");
    require_receipt(&mut reasons, &install, &jobs.install, "install");
    require_receipt(
        &mut reasons,
        &install_phases,
        &jobs.install,
        "install_phases",
    );
    if jobs.upgrade != "success" {
        reasons.push("upgrade_job_failed_or_skipped".into());
    } else if !upgrade.is_file() {
        reasons.push("missing_upgrade_receipt".into());
    }
    if close.provider_id.is_none() {
        reasons.push("provider_release_lookup_failed".into());
    }
    if handoff.is_file()
        && !read_json(&handoff).is_some_and(|receipt| {
            receipt["release"]["tag"] == close.tag
                && receipt["release"]["commit"] == close.commit
                && close
                    .provider_id
                    .is_some_and(|id| receipt["release"]["providerReleaseId"] == id)
        })
    {
        reasons.push("handoff_binding_invalid".into());
    }
    if version.is_file()
        && !read_json(&version).is_some_and(|receipt| {
            receipt["tag"] == close.tag
                && receipt["commit"] == close.commit
                && receipt["state"] == "passed"
        })
    {
        reasons.push("version_consistency_failed".into());
    }
    validate_acceptance(close, &mut reasons, "install", &install, &install_phases);
    validate_acceptance(close, &mut reasons, "upgrade", &upgrade, &upgrade_phases);
    if close.input.join("reuse-validation.failure").is_file() {
        reasons.push("reused_acceptance_run_invalid".into());
    }
    let mut state = "failed";
    if let Some(validator) = close.validator {
        let expected = if reasons.is_empty() {
            "passed"
        } else {
            "failed"
        };
        let reduced = Command::new(validator)
            .args(["reduce-close-state", "--"])
            .args(&reasons)
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| serde_json::from_slice::<Value>(&output.stdout).ok());
        if reduced.is_some_and(|value| {
            value["state"] == expected && value["failureRoots"] == json!(reasons)
        }) {
            state = expected;
        } else {
            reasons.push("acceptance_close_reducer_failed".into());
        }
    }
    Ok(json!({
        "schemaVersion": 2, "phase": "close", "releasePlanDigest": close.plan,
        "releasePlanMode": close.mode, "tag": close.tag, "commit": close.commit, "state": state,
        "reusedAcceptanceRunId": close.source_run, "closeOnly": close.mode == "close_only",
        "requiredReceipts": {
            "governanceBinding": {"jobState": jobs.preflight, "digest": digest(&lifecycle)?},
            "publishHandoff": {"jobState": jobs.handoff, "digest": digest(&handoff)?},
            "versionConsistency": {"jobState": jobs.version, "digest": digest(&version)?},
            "publicInstall": {"jobState": jobs.install, "digest": digest(&install)?, "phaseDigest": digest(&install_phases)?},
            "publicUpgrade": {"jobState": jobs.upgrade, "digest": digest(&upgrade)?, "phaseDigest": digest(&upgrade_phases)?},
        },
        "failureRoots": reasons,
    }))
}

fn require_receipt(reasons: &mut Vec<String>, path: &Path, status: &str, label: &str) {
    if status != "success" {
        reasons.push(format!("{label}_job_failed"));
    } else if !path.is_file() {
        reasons.push(format!("missing_{label}_receipt"));
    }
}

fn validate_acceptance(
    close: &Close<'_>,
    reasons: &mut Vec<String>,
    kind: &str,
    receipt: &Path,
    phases: &Path,
) {
    if !receipt.is_file() {
        return;
    }
    let record = read_json(receipt);
    let not_applicable = record
        .as_ref()
        .is_some_and(|value| value["adopterAcceptance"] == "not_applicable");
    if !record.as_ref().is_some_and(|value| {
        value["releasePublished"] == true
            && (value["stagedCandidate"] == false
                || (not_applicable && kind == "upgrade" && value["stagedCandidate"].is_null()))
    }) {
        reasons.push(format!("{kind}_public_release_binding_invalid"));
        return;
    }
    if !not_applicable && !phases.is_file() {
        reasons.push(format!("{kind}_phase_receipt_missing"));
        return;
    }
    if let Some(validator) = close.validator {
        let status = Command::new(validator)
            .args(["validate-adopter-acceptance-receipt", "--receipt"])
            .arg(receipt)
            .arg("--phases")
            .arg(phases)
            .args(["--tag", close.tag, "--kind", kind])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !status.is_ok_and(|status| status.success()) {
            let suffix = if not_applicable {
                "not_applicable_receipt_invalid"
            } else {
                "receipt_invalid"
            };
            reasons.push(format!("{kind}_{suffix}"));
        }
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

fn digest(path: &Path) -> Result<Option<String>> {
    if !path.is_file() {
        return Ok(None);
    }
    let mut digest = Sha256::new();
    io::copy(&mut fs::File::open(path)?, &mut digest)?;
    Ok(Some(format!("sha256:{}", hex::encode(digest.finalize()))))
}

fn save(output: &Path, receipt: &Value) -> Result<()> {
    fs::create_dir_all(output)?;
    let mut bytes = serde_json::to_vec_pretty(receipt)?;
    bytes.push(b'\n');
    let checksum = format!(
        "{}  release-close.json\n",
        hex::encode(Sha256::digest(&bytes))
    );
    for (name, content) in [
        ("release-close.json", bytes.as_slice()),
        ("SHA256SUMS", checksum.as_bytes()),
    ] {
        let mut temporary = tempfile::NamedTempFile::new_in(output)?;
        temporary.write_all(content)?;
        temporary.persist(output.join(name))?;
    }
    Ok(())
}

fn executable_file(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    path.is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_only_recovery_rejects_legacy_non_adjacent_predecessor() {
        let pages: Vec<Vec<public::published_predecessor::PublishedRelease>> =
            serde_json::from_value(json!([[
                {"tag_name": "v2.0.0", "draft": false, "prerelease": false},
                {"tag_name": "v2.0.1", "draft": false, "prerelease": false},
                {"tag_name": "v2.0.2", "draft": false, "prerelease": false}
            ]]))
            .unwrap();
        let stale = verify_recovery_predecessor(&pages, "v2.0.2", &json!({"fromTag": "v2.0.0"}))
            .unwrap_err();
        assert!(format!("{stale:#}").contains("from_tag=v2.0.1"));
        assert!(
            verify_recovery_predecessor(&pages, "v2.0.2", &json!({"fromTag": "v2.0.1"})).is_ok()
        );
        assert!(
            verify_recovery_predecessor(
                &pages,
                "v2.0.2",
                &json!({"fromTag": null, "adopterAcceptance": "not_applicable"})
            )
            .is_err()
        );
        assert!(
            verify_recovery_predecessor(
                &pages,
                "v2.0.0",
                &json!({"fromTag": null, "adopterAcceptance": "not_applicable"})
            )
            .is_err()
        );
        assert!(verify_recovery_predecessor(&[], "v2.0.2", &json!({"fromTag": "v2.0.1"})).is_err());
    }

    #[test]
    fn a_missing_validator_still_writes_failure_roots_and_a_checksum() {
        let temporary = tempfile::tempdir().unwrap();
        let input = temporary.path();
        fs::create_dir(input.join("upgrade")).unwrap();
        let upgrade = input.join("upgrade/acceptance.json");
        let bytes = br#"{"adopterAcceptance":"not_applicable","releasePublished":true}"#;
        fs::write(&upgrade, bytes).unwrap();
        let receipt = assemble(&Close {
            input,
            tag: "v1.2.3",
            commit: "fixture-commit",
            provider_id: None,
            validator: None,
            mode: "close_only",
            plan: "fixture-plan",
            work_item: "WI-fixture",
            contract: "fixture-contract",
            source_run: Some(42),
            jobs: Jobs {
                handoff: "success".into(),
                version: "success".into(),
                install: "success".into(),
                upgrade: "success".into(),
                preflight: "success".into(),
            },
        })
        .unwrap();
        assert_eq!(receipt["state"], "failed");
        assert_eq!(receipt["reusedAcceptanceRunId"], 42);
        assert_eq!(
            receipt["failureRoots"],
            json!([
                "acceptance_validator_unavailable",
                "missing_handoff_receipt",
                "governance_binding_failed",
                "missing_version_consistency_receipt",
                "missing_install_receipt",
                "missing_install_phases_receipt",
                "provider_release_lookup_failed",
            ])
        );
        assert_eq!(
            receipt["requiredReceipts"]["publicUpgrade"]["digest"],
            format!("sha256:{}", hex::encode(Sha256::digest(bytes)))
        );
        assert!(receipt["requiredReceipts"]["publicUpgrade"]["phaseDigest"].is_null());
        let output = input.join("output");
        save(&output, &receipt).unwrap();
        let bytes = fs::read(output.join("release-close.json")).unwrap();
        assert_eq!(
            fs::read_to_string(output.join("SHA256SUMS")).unwrap(),
            format!(
                "{}  release-close.json\n",
                hex::encode(Sha256::digest(bytes))
            )
        );
    }

    #[test]
    fn managed_close_rejects_independent_governance_provider_and_staged_substitutions() {
        let tmp = tempfile::tempdir().unwrap();
        let input = tmp.path();
        let write = |path: &str, value: Value| {
            let file = input.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, serde_json::to_vec(&value).unwrap()).unwrap();
        };
        let lifecycle = json!({"kind":"release_lifecycle_handoff","state":"ready","planDigest":"plan","governance":{"workItemId":"WI-current","contractDigest":"contract"},"runtimeIdentity":{"digest":"sha256:fixture"}});
        let handoff = json!({"release":{"tag":"v1.2.3","commit":"commit","providerReleaseId":42}});
        let public =
            json!({"releasePublished":true,"stagedCandidate":false,"adopterAcceptance":"passed"});
        write(
            "preflight/release-lifecycle-handoff.json",
            lifecycle.clone(),
        );
        write("handoff/homebrew-handoff.json", handoff.clone());
        write(
            "version/version-consistency.json",
            json!({"tag":"v1.2.3","commit":"commit","state":"passed"}),
        );
        for kind in ["install", "upgrade"] {
            write(&format!("{kind}/acceptance.json"), public.clone());
            write(&format!("{kind}/phase-receipts.json"), json!({}));
        }
        let close = Close {
            input,
            tag: "v1.2.3",
            commit: "commit",
            provider_id: Some(42),
            validator: None,
            mode: "normal_release",
            plan: "plan",
            work_item: "WI-current",
            contract: "contract",
            source_run: None,
            jobs: Jobs {
                handoff: "success".into(),
                version: "success".into(),
                install: "success".into(),
                upgrade: "success".into(),
                preflight: "success".into(),
            },
        };
        let roots = || assemble(&close).unwrap()["failureRoots"].clone();
        assert_eq!(roots(), json!(["acceptance_validator_unavailable"]));
        for (field, value) in [
            ("workItemId", json!("WI-other")),
            ("contractDigest", json!("other-contract")),
        ] {
            let mut foreign = lifecycle.clone();
            foreign["governance"][field] = value;
            write("preflight/release-lifecycle-handoff.json", foreign);
            assert_eq!(
                roots(),
                json!([
                    "acceptance_validator_unavailable",
                    "governance_binding_failed"
                ])
            );
        }
        write("preflight/release-lifecycle-handoff.json", lifecycle);
        for (field, value) in [
            ("providerReleaseId", json!(43)),
            ("tag", json!("v1.2.4")),
            ("commit", json!("other-commit")),
        ] {
            let mut foreign = handoff.clone();
            foreign["release"][field] = value;
            write("handoff/homebrew-handoff.json", foreign);
            assert_eq!(
                roots(),
                json!([
                    "acceptance_validator_unavailable",
                    "handoff_binding_invalid"
                ])
            );
        }
        write("handoff/homebrew-handoff.json", handoff);
        write(
            "install/acceptance.json",
            json!({"releasePublished":false,"stagedCandidate":true,"adopterAcceptance":"passed"}),
        );
        assert_eq!(
            roots(),
            json!([
                "acceptance_validator_unavailable",
                "install_public_release_binding_invalid"
            ])
        );
        write("install/acceptance.json", public);
        write(
            "upgrade/acceptance.json",
            json!({"releasePublished":false,"stagedCandidate":true,"adopterAcceptance":"not_applicable"}),
        );
        assert_eq!(
            roots(),
            json!([
                "acceptance_validator_unavailable",
                "upgrade_public_release_binding_invalid"
            ])
        );
    }

    #[test]
    fn close_recovery_preserves_required_jobs_and_latest_live_artifact() {
        let jobs = [
            "publish_handoff",
            "post_release_version_consistency",
            "adopter_acceptance",
            "adopter_upgrade_acceptance",
        ];
        let mut run = json!({
            "workflowName": "ai-cockpit release evidence",
            "headSha": "a".repeat(40),
            "jobs": jobs.map(|name| json!({"name": name, "conclusion": "success"})),
        });
        assert!(successful_acceptance_run(&run));
        run["jobs"][2]["conclusion"] = "skipped".into();
        assert!(!successful_acceptance_run(&run));
        let artifacts = [
            json!({"name": "release-adopter-upgrade-v1.2.3-new", "created_at": "2026-12-02", "expired": true}),
            json!({"name": "release-adopter-upgrade-v1.2.3-older", "created_at": "2026-11-30", "expired": false}),
            json!({"name": "release-adopter-upgrade-v1.2.3-live", "created_at": "2026-12-01", "expired": false}),
            json!({"name": "release-adopter-upgrade-v1.2.4-live", "created_at": "2026-12-02", "expired": false}),
        ];
        assert_eq!(
            select_artifact(&artifacts, "release-adopter-upgrade-v1.2.3-"),
            Some("release-adopter-upgrade-v1.2.3-live")
        );
    }
}
