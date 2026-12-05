use anyhow::{Context, Result, anyhow, ensure};
use cockpit_verification::gate_plan::GatePlan;
use serde::Deserialize;
use std::{
    env,
    ffi::OsString,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

use crate::{
    GatePlanCliFailure, GatePlanOptions, resolve_git_revision, resolve_repo_path, run_gate_plan,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Selection {
    contract_path: Option<PathBuf>,
}

pub(crate) fn run(arguments: impl Iterator<Item = OsString>) -> i32 {
    match run_from_environment(arguments) {
        Ok(()) => 0,
        Err(error) => crate::print_cli_error(&error),
    }
}

fn run_from_environment(arguments: impl Iterator<Item = OsString>) -> Result<()> {
    let repo = PathBuf::from(env::var_os("GITHUB_WORKSPACE").context("GITHUB_WORKSPACE missing")?)
        .canonicalize()?;
    match arguments.collect::<Vec<_>>().as_slice() {
        [] => plan_from_environment(&repo),
        [argument] if argument == "record-build-digests" => record_build_digests(&repo),
        [argument] if argument == "verify-shared-profile" => verify_shared_profile(&repo),
        [argument] if argument == "verify-work-item-counterparts" => {
            verify_work_item_counterparts(&repo)
        }
        #[cfg(target_os = "linux")]
        [argument] if argument == "evaluate-contract" => evaluate_contract(&repo),
        #[cfg(target_os = "linux")]
        [argument] if argument == "verify-hosted-observer" => verify_hosted_observer(&repo),
        #[cfg(target_os = "linux")]
        [argument] if argument == "run-hosted-gates" => run_hosted_gates(&repo),
        _ => anyhow::bail!("unknown CI quality route operation"),
    }
}

fn plan_from_environment(repo: &Path) -> Result<()> {
    let event = env::var("GITHUB_EVENT_NAME")?;
    let stage = match event.as_str() {
        "pull_request" => "pull_request",
        "push" => "merge",
        _ => return Err(anyhow!("unsupported shared CI quality route event")),
    };
    let head = env::var("ROUTE_HEAD_REVISION")?;
    ensure!(
        matches!(head.len(), 40 | 64) && head.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "CI route requires a full head commit ID"
    );
    let base = match env::var("ROUTE_BASE_REVISION")?.as_str() {
        "" => resolve_git_revision(repo, &format!("{head}^"))?,
        base => base.to_owned(),
    };
    let selection = resolve_repo_path(repo, Path::new("target/quality-selection.json"))?;
    let selection: Selection = serde_json::from_slice(&fs::read(selection)?)
        .context("read shared CI work-item selection")?;
    let receipt = Path::new("target/quality-route.json");
    run_gate_plan(GatePlanOptions {
        repo,
        manifest: Path::new("tests/ci/repository_gate_manifest.json"),
        base: &Some(base),
        head: &Some(head),
        stage: &Some(stage.to_owned()),
        risk: &Some("normal".to_owned()),
        contract: selection.contract_path.as_ref(),
        profile: None,
        receipt,
        validate_receipt: false,
        hosted_verification_repository: None,
        hosted_verification_orchestration: None,
        run_hosted_workspace_packages: false,
    })
    .map_err(|error| anyhow::Error::new(GatePlanCliFailure::from_error(error)))?;
    let route: GatePlan = serde_json::from_slice(&fs::read(resolve_repo_path(repo, receipt)?)?)?;
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    writeln!(
        OpenOptions::new().append(true).open(output)?,
        "profile={}",
        route.selected_profile
    )?;
    Ok(())
}

fn record_build_digests(repo: &Path) -> Result<()> {
    use sha2::{Digest, Sha256};
    use std::io;
    let target = repo.join("target");
    let release = target.join("release");
    for directory in [&target, &release] {
        ensure!(
            fs::symlink_metadata(directory)?.is_dir(),
            "CI build destination must be a regular directory"
        );
    }
    for name in [
        "ai-cockpit",
        "cockpit-runtime-shadow-policy",
        "cockpit-process-observer-test-runner",
    ] {
        let path = release.join(name);
        let metadata = fs::symlink_metadata(&path)?;
        ensure!(
            metadata.is_file(),
            "CI build artifact {name} must be a regular file"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                metadata.permissions().mode() & 0o111 != 0,
                "CI build artifact {name} is not executable"
            );
        }
        let mut digest = Sha256::new();
        io::copy(&mut fs::File::open(path)?, &mut digest)?;
        let mut output = fs::File::create_new(release.join(format!("{name}.sha256")))?;
        writeln!(output, "{}", hex::encode(digest.finalize()))?;
    }
    Ok(())
}

fn verify_shared_profile(repo: &Path) -> Result<()> {
    let expected = env::var("ROUTE_PROFILE_FROM_PLAN")?;
    let route_path = crate::local_repository_gates::resolve_repo_file(
        repo,
        Path::new("target/quality-route.json"),
        "shared quality route",
    )?;
    let route: GatePlan =
        crate::local_repository_gates::read_json_regular(&route_path, "shared quality route")?;
    route
        .validate_receipt_digest()
        .map_err(|error| anyhow!("{error:?}"))?;
    ensure!(
        route.selected_profile == expected,
        "quality profile changed between planning and execution"
    );
    Ok(())
}

fn verify_work_item_counterparts(repo: &Path) -> Result<()> {
    let directory = repo.join("docs/work-items");
    let mut english = Vec::new();
    let entries = fs::read_dir(&directory)
        .context("read Work Item documentation directory docs/work-items")?;
    for entry in entries {
        let entry = entry?;
        let name = entry.file_name();
        let path = Path::new(&name);
        let bytes = name.as_encoded_bytes();
        if bytes.starts_with(b"WI-")
            && bytes.ends_with(b".md")
            && !bytes.ends_with(b".zh-CN.md")
            && !bytes.ends_with(b".ja.md")
        {
            english.push(
                path.file_stem()
                    .context("Work Item document has no stem")?
                    .to_owned(),
            );
        }
    }
    english.sort_unstable();
    for stem in english {
        for suffix in [".zh-CN.md", ".ja.md"] {
            let mut name = stem.clone();
            name.push(suffix);
            ensure!(
                directory.join(&name).is_file(),
                "missing Work Item counterpart docs/work-items/{}",
                name.to_string_lossy()
            );
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn verify_hosted_observer(repo: &Path) -> Result<()> {
    let observer = repo.join("target/release/cockpit-process-observer-test-runner");
    ensure!(
        env::var_os("CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER").as_deref()
            == Some(observer.as_os_str()),
        "hosted quality gate has a different process observer"
    );
    let observer_digest = env::var("AI_COCKPIT_PROCESS_OBSERVER_RUNNER_SHA256")?;
    crate::workspace_package_runner::verify_native_observer(&observer, &observer_digest)
}

#[cfg(target_os = "linux")]
fn evaluate_contract(repo: &Path) -> Result<()> {
    use std::{os::unix::process::CommandExt, process::Command};

    let contract = crate::local_repository_gates::resolve_repo_file(
        repo,
        Path::new(&env::var("ROUTE_CONTRACT_PATH")?),
        "CI route Contract",
    )?;
    Err(Command::new(env::current_exe()?)
        .current_dir(repo)
        .args(["gate", "--repo"])
        .arg(repo)
        .arg("--contract")
        .arg(contract)
        .args(["--stage", &env::var("ROUTE_STAGE")?, "--runner", "hosted"])
        .args(["--base-revision", &env::var("ROUTE_BASE_REVISION")?])
        .arg("--report")
        .arg(repo.join("target/rust-contract-quality-gate.json"))
        .exec())
    .context("start the registered hosted Contract quality gate")
}

#[cfg(target_os = "linux")]
fn run_hosted_gates(repo: &Path) -> Result<()> {
    use std::os::unix::process::CommandExt;
    use std::process::Command;

    verify_hosted_observer(repo)?;
    let contract = env::var("ROUTE_CONTRACT_PATH")?;
    let verification_repository = match env::var("ROUTE_LANE")?.as_str() {
        "active" if !contract.is_empty() => {
            crate::hosted_worktree_cleanup::resolve_consumer_repository(
                repo,
                Path::new("target/hosted-runtime-worktree-cleanup.json"),
            )?
        }
        "archived" if !contract.is_empty() => repo.to_owned(),
        "ordinary" if contract.is_empty() => repo.to_owned(),
        _ => anyhow::bail!("hosted quality route lane and Contract do not agree"),
    };
    let runtime = repo.join("target/release/ai-cockpit");
    ensure!(
        env::current_exe()?.canonicalize()? == runtime,
        "hosted gate is not using the verified Runtime"
    );
    let checker = repo.join("target/release/cockpit-runtime-shadow-policy");
    let checksum = crate::local_repository_gates::resolve_repo_file(
        repo,
        Path::new("target/release/cockpit-runtime-shadow-policy.sha256"),
        "shadow checker checksum",
    )?;
    let digest = fs::read_to_string(checksum)?;
    let mut command = Command::new(&runtime);
    command
        .current_dir(repo)
        .env(
            "AI_COCKPIT_VERIFICATION_REPOSITORY",
            verification_repository,
        )
        .env("AI_COCKPIT_REPOSITORY_GATE_INVENTORY_BIN", &runtime)
        .args(["__repository-gate-execute", "--hosted-session", "--repo"])
        .arg(repo)
        .args(["--manifest", "tests/ci/repository_gate_manifest.json"])
        .args(["--route-receipt", "target/quality-route.json"])
        .args(["--report", "target/repository-gates.json"])
        .arg("--runtime-shadow-policy-bin")
        .arg(checker)
        .args([
            "--runtime-shadow-policy-sha256",
            digest.trim_end_matches('\n'),
        ]);
    if !contract.is_empty() {
        command
            .arg("--contract-gate-report")
            .arg("target/rust-contract-quality-gate.json");
    }
    Err(command.exec()).context("start registered hosted repository gate")
}
