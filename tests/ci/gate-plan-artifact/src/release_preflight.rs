use anyhow::{Context, Result, ensure};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    process::{Command, ExitStatus},
};

use super::{github_json, is_full_commit, regular};

const RESOLVER: &str = "target/release/ai-cockpit";
const SELECTION: &str = "target/release-work-item-selection.json";
const PLAN: &str = "target/release-input-preflight.json";
const PROVIDER_RECEIPT: &str = "target/release-provider-pr.json";
const ARCHIVED_CANDIDATE: &str = "archived_candidate_governance";

fn required(name: &str) -> Result<String> {
    env::var(name).with_context(|| format!("missing or invalid release workflow input {name}"))
}

fn child_exit(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    status.code().unwrap_or(1)
}

fn git_revision(root: &Path, expression: &str) -> Result<String> {
    let output = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "--verify", "--end-of-options", expression])
        .output()
        .context("run Git revision lookup for release preflight")?;
    ensure!(
        output.status.success(),
        "Git cannot resolve release preflight revision {expression}: {}",
        String::from_utf8_lossy(&output.stderr).trim_end()
    );
    let revision = String::from_utf8(output.stdout)?;
    let revision = revision.trim_end_matches(['\r', '\n']);
    ensure!(
        is_full_commit(revision),
        "invalid Git commit for release preflight"
    );
    Ok(revision.to_owned())
}

fn open_parent(root: &Path, path: &Path) -> Result<(Dir, String)> {
    let mut directory = Dir::open_ambient_dir(root, ambient_authority())?;
    let mut components = path.components().peekable();
    while let Some(component) = components.next() {
        let Component::Normal(name) = component else {
            anyhow::bail!(
                "release preflight path must be inside the repository: {}",
                path.display()
            );
        };
        if components.peek().is_none() {
            let name = name
                .to_str()
                .context("release preflight filename is not UTF-8")?;
            return Ok((directory, name.into()));
        }
        directory = directory.open_dir_nofollow(name)?;
    }
    anyhow::bail!("release preflight needs a nonempty file path");
}

fn read_json<T: DeserializeOwned>(root: &Path, path: impl AsRef<Path>) -> Result<T> {
    let path = path.as_ref();
    let (directory, name) = open_parent(root, path)?;
    let file = regular(&directory, &name)?;
    serde_json::from_reader(file)
        .with_context(|| format!("read release preflight {}", path.display()))
}

fn resolver_digest(root: &Path) -> Result<String> {
    let (directory, name) = open_parent(root, Path::new(RESOLVER))?;
    let mut executable = regular(&directory, &name)?;
    #[cfg(unix)]
    {
        use cap_std::fs::PermissionsExt;
        ensure!(
            executable.metadata()?.permissions().mode() & 0o111 != 0,
            "release resolver is not executable"
        );
    }
    let mut digest = Sha256::new();
    io::copy(&mut executable, &mut digest)?;
    Ok(hex::encode(digest.finalize()))
}

fn resolver(root: &Path, operation: &str) -> Result<Command> {
    ensure!(
        resolver_digest(root)? == required("RESOLVER_SHA256")?,
        "release resolver digest does not match the current preflight build"
    );
    let mut command = Command::new(root.join(RESOLVER));
    command.current_dir(root).arg(operation);
    Ok(command)
}

pub(super) fn build_and_seal(root: &Path) -> Result<i32> {
    ensure!(
        git_revision(root, "HEAD")? == required("GITHUB_SHA")?,
        "release resolver checkout differs from the workflow revision"
    );
    let status = Command::new("cargo")
        .current_dir(root)
        .env("CARGO_INCREMENTAL", "0")
        .args(["build", "--locked", "--release", "--package", "cockpit-cli"])
        .status()
        .context("build the shared Rust ReleasePlan resolver")?;
    if !status.success() {
        return Ok(child_exit(status));
    }
    let output_path = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    writeln!(
        fs::OpenOptions::new().append(true).open(output_path)?,
        "sha256={}",
        resolver_digest(root)?
    )?;
    Ok(0)
}

#[derive(Clone, Copy)]
enum ResolverAction {
    SelectWorkItem,
    ResolvePlan,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkItemSelection {
    selection_method: String,
    contract_path: Option<PathBuf>,
    work_item_id: Option<String>,
    release_source_revision: Option<String>,
    head_revision: Option<String>,
}

impl WorkItemSelection {
    fn archived_contract(&self) -> Result<Option<&Path>> {
        if self.selection_method != ARCHIVED_CANDIDATE {
            return Ok(None);
        }
        Ok(Some(
            self.contract_path
                .as_deref()
                .filter(|path| !path.as_os_str().is_empty())
                .context("archived release selection lacks a Contract path")?,
        ))
    }
}

fn append_option(command: &mut Command, flag: &str, value: impl Into<OsString>) {
    let value = value.into();
    if !value.is_empty() {
        command.arg(flag).arg(value);
    }
}

fn prepare_resolver(
    root: &Path,
    action: ResolverAction,
    selection: Option<&WorkItemSelection>,
) -> Result<Command> {
    let command_name = match action {
        ResolverAction::SelectWorkItem => "__resolve-work-item",
        ResolverAction::ResolvePlan => "__resolve-release-plan",
    };
    let revision = git_revision(root, &format!("{}^{{commit}}", required("GITHUB_SHA")?))?;
    let event = required("EVENT_NAME")?;
    let publish_intel = required("PUBLISH_INTEL_CANDIDATE")? == "true";
    let intel = required("STAGE_INTEL_CANDIDATE")? == "true" || publish_intel;
    let apple_silicon = env::var("STAGE_APPLE_SILICON_CANDIDATE").as_deref() == Ok("true");
    ensure!(
        !(intel && apple_silicon),
        "select only one macOS candidate target"
    );
    let scoped_target = if intel {
        Some("x86_64-apple-darwin")
    } else {
        apple_silicon.then_some("aarch64-apple-darwin")
    };
    let publish_candidate = if scoped_target.is_some() {
        "true".into()
    } else {
        required("PUBLISH_CANDIDATE")?
    };
    let output = match action {
        ResolverAction::SelectWorkItem => SELECTION,
        ResolverAction::ResolvePlan => PLAN,
    };
    let mut command = resolver(root, command_name)?;
    command
        .arg("--repo")
        .arg(root)
        .args(["--event", &event])
        .args(["--head", &revision])
        .args(["--from-tag", &required("INPUT_FROM_TAG")?])
        .args(["--to-tag", &required("INPUT_TO_TAG")?])
        .args(["--publish-existing-tag", &required("PUBLISH_EXISTING_TAG")?])
        .args(["--publish-candidate", &publish_candidate])
        .args([
            "--post-release-acceptance",
            &required("INPUT_POST_RELEASE_ACCEPTANCE")?,
        ])
        .args(["--close-only", &required("INPUT_CLOSE_ONLY")?])
        .args(["--output", output]);
    if matches!(action, ResolverAction::ResolvePlan) {
        if let Some(target) = scoped_target {
            command.args(["--publish-target", target]);
        }
        if publish_intel {
            command.args(["--publish-selected-platform", "true"]);
        }
    }
    append_option(
        &mut command,
        "--work-item-id",
        required("INPUT_WORK_ITEM_ID")?,
    );
    match selection
        .map(WorkItemSelection::archived_contract)
        .transpose()?
        .flatten()
    {
        Some(path) => {
            command.arg("--contract-path").arg(path);
        }
        None => append_option(
            &mut command,
            "--contract-path",
            required("INPUT_CONTRACT_PATH")?,
        ),
    }
    for (flag, input) in [
        ("--source-work-item-id", "INPUT_SOURCE_WORK_ITEM_ID"),
        ("--source-contract-path", "INPUT_SOURCE_CONTRACT_PATH"),
    ] {
        append_option(&mut command, flag, required(input)?);
    }
    if matches!(action, ResolverAction::ResolvePlan) {
        append_option(
            &mut command,
            "--source-only-pull-request",
            env::var("INPUT_SOURCE_ONLY_PULL_REQUEST").unwrap_or_default(),
        );
        append_option(
            &mut command,
            "--source-only-ci-run",
            env::var("INPUT_SOURCE_ONLY_CI_RUN").unwrap_or_default(),
        );
        if env::var("INPUT_SOURCE_ONLY_PREVIEW").as_deref() == Ok("true") {
            command.arg("--source-only-preview");
        }
        append_option(
            &mut command,
            "--recovery-evidence",
            required("INPUT_RECOVERY_EVIDENCE_PATH")?,
        );
    }
    for (flag, input) in [
        ("--handoff-run-id", "INPUT_HANDOFF_RUN_ID"),
        ("--reuse-run-id", "INPUT_REUSE_RUN_ID"),
        ("--reuse-acceptance-run-id", "INPUT_REUSE_ACCEPTANCE_RUN_ID"),
    ] {
        append_option(&mut command, flag, required(input)?);
    }
    if event == "push" {
        command.args(["--github-repository", &required("GITHUB_REPOSITORY")?]);
    }
    Ok(command)
}

pub(super) fn select_work_item(root: &Path) -> Result<i32> {
    let status = prepare_resolver(root, ResolverAction::SelectWorkItem, None)?
        .status()
        .context("resolve release Work Item")?;
    Ok(child_exit(status))
}

pub(super) fn resolve_plan(root: &Path) -> Result<i32> {
    let source_only = [
        "INPUT_SOURCE_ONLY_PULL_REQUEST",
        "INPUT_SOURCE_ONLY_CI_RUN",
        "INPUT_SOURCE_ONLY_PREVIEW",
    ]
    .into_iter()
    .any(|name| {
        env::var(name).is_ok_and(|value| {
            !value.is_empty() && (name != "INPUT_SOURCE_ONLY_PREVIEW" || value == "true")
        })
    });
    let selection = (!source_only)
        .then(|| read_json(root, SELECTION))
        .transpose()?;
    let status = prepare_resolver(root, ResolverAction::ResolvePlan, selection.as_ref())?
        .status()
        .context("resolve the typed ReleasePlan")?;
    if !status.success() {
        return Ok(child_exit(status));
    }
    let status = resolver(root, "__export-workflow-release-plan")?
        .status()
        .context("export the typed ReleasePlan outputs")?;
    Ok(child_exit(status))
}

pub(super) fn verify_provider(root: &Path) -> Result<i32> {
    let selection: WorkItemSelection = read_json(root, SELECTION)?;
    let Some(contract_path) = selection.archived_contract()? else {
        return Ok(0);
    };
    let work_item = selection
        .work_item_id
        .as_deref()
        .context("archived release Work Item missing")?;
    let source = selection
        .release_source_revision
        .as_deref()
        .context("archived release source revision missing")?;
    let merge = selection
        .head_revision
        .as_deref()
        .context("archived release merge revision missing")?;
    let contract: Value = read_json(root, contract_path)?;
    let pull_request = contract["resourceContext"]["pullRequest"]
        .as_str()
        .context("bound PR missing from release Contract")?;
    let repository = required("GITHUB_REPOSITORY")?;
    let pull_number = pull_request
        .strip_prefix(&format!("https://github.com/{repository}/pull/"))
        .context("bound PR is not in the release repository")?;
    ensure!(
        pull_number
            .as_bytes()
            .first()
            .is_some_and(|byte| (b'1'..=b'9').contains(byte))
            && pull_number.bytes().all(|byte| byte.is_ascii_digit()),
        "bound PR number is invalid"
    );
    let endpoint = format!("repos/{repository}");
    let pr_evidence = github_json(root, &["api", &format!("{endpoint}/pulls/{pull_number}")])?;
    let (directory, name) = open_parent(root, Path::new(PROVIDER_RECEIPT))?;
    let receipt = directory.open_with(
        name,
        OpenOptions::new()
            .write(true)
            .truncate(true)
            .create(true)
            .follow(FollowSymlinks::No),
    )?;
    serde_json::to_writer(receipt, &pr_evidence)?;
    let repo = github_json(root, &["api", &endpoint])?;
    ensure!(
        repo["default_branch"] == "main",
        "release repository default branch is not main"
    );
    let branch = github_json(root, &["api", &format!("{endpoint}/branches/main")])?;
    let default_head = branch["commit"]["sha"]
        .as_str()
        .filter(|head| is_full_commit(head))
        .context("provider default branch head is invalid")?;
    let present = Command::new("git")
        .current_dir(root)
        .args(["cat-file", "-e", &format!("{default_head}^{{commit}}")])
        .output()
        .context("look up provider head commit")?;
    if !present.status.success() {
        let status = Command::new("git")
            .current_dir(root)
            .args(["fetch", "--no-tags", "origin", default_head])
            .status()
            .context("fetch the provider default branch head for release preflight")?;
        if !status.success() {
            return Ok(child_exit(status));
        }
    }
    let status = resolver(root, "__verify-release-transition")?
        .arg("--repo")
        .arg(root)
        .args([
            "--source",
            source,
            "--merge",
            merge,
            "--work-item",
            work_item,
        ])
        .args(["--provider-repository", &repository])
        .args(["--provider-pr-json", PROVIDER_RECEIPT])
        .args(["--provider-default-head", default_head])
        .status()
        .context("verify archived release provider binding")?;
    Ok(child_exit(status))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourcePlanEnvelope {
    plan_digest: String,
    plan: SourcePlan,
}

#[derive(Deserialize)]
struct SourcePlan {
    request: SourcePlanRequest,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SourcePlanRequest {
    mode: String,
    source_release_evidence: Option<Value>,
    head_revision: String,
    source_revision: String,
    base_revision: String,
    source_contract_path: Option<String>,
    contract_path: Option<String>,
}

pub(super) fn bind_source(root: &Path) -> Result<i32> {
    let envelope: SourcePlanEnvelope = read_json(root, PLAN)?;
    let SourcePlanRequest {
        mode,
        source_release_evidence,
        head_revision,
        source_revision,
        base_revision,
        source_contract_path,
        contract_path,
    } = envelope.plan.request;
    let plan_digest = required("RELEASE_PLAN_DIGEST")?;
    ensure!(
        !plan_digest.is_empty() && envelope.plan_digest == plan_digest,
        "release source receipt differs from the same-run ReleasePlan"
    );
    ensure!(
        is_full_commit(&head_revision) && head_revision == required("GITHUB_SHA")?,
        "release source receipt is bound to another workflow revision"
    );
    ensure!(
        is_full_commit(&source_revision),
        "release source identity must be a full immutable commit SHA"
    );
    ensure!(
        is_full_commit(&base_revision),
        "release source baseline must be a full commit SHA"
    );
    let source_path = if mode == "source_only_release" {
        let evidence =
            source_release_evidence.context("source-only release plan has no public evidence")?;
        ensure!(
            source_contract_path.is_none()
                && contract_path.is_none()
                && evidence["target"]["sourceRevision"].as_str() == Some(source_revision.as_str())
                && evidence["baseRevision"].as_str() == Some(base_revision.as_str()),
            "source-only release requires evidence bound to its selected clean source"
        );
        String::new()
    } else {
        source_contract_path
            .or(contract_path)
            .filter(|path| !path.is_empty())
            .context("release source identity must include a Contract path")?
    };
    ensure!(
        !source_path.contains(['\r', '\n']),
        "release source Contract path must be a single line"
    );
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    writeln!(
        fs::OpenOptions::new().append(true).open(output)?,
        "source_revision={source_revision}\nsource_base_revision={base_revision}\nsource_contract_path={source_path}"
    )?;
    Ok(0)
}
