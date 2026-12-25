#[path = "../../../../crates/cockpit-cli/src/shell_exit_status.rs"]
mod shell_exit_status;

use anyhow::{Context, Result, ensure};
use cap_fs_ext::DirExt;
use cap_std::{ambient_authority, fs::Dir};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Component, Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
};

use super::{github_json, is_full_commit, regular};

const RESOLVER: &str = "target/release/ai-cockpit";
const SELECTION: &str = "target/release-work-item-selection.json";
const PLAN: &str = "target/release-input-preflight.json";
const ARCHIVED_CANDIDATE: &str = "archived_candidate_governance";

fn required(name: &str) -> Result<String> {
    env::var(name).with_context(|| format!("missing or invalid release workflow input {name}"))
}

fn child_exit(status: ExitStatus) -> i32 {
    shell_exit_status::shell_exit_code(&status)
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

fn resolver_build_command(root: &Path) -> Command {
    let mut command = Command::new("cargo");
    command
        .current_dir(root)
        .env("CARGO_INCREMENTAL", "0")
        .args([
            "build",
            "--locked",
            "--release",
            "--package",
            "cockpit-cli",
            "--bin",
            "ai-cockpit",
        ]);
    command
}

#[cfg(test)]
#[test]
fn release_resolver_build_targets_only_the_sealed_runtime() {
    let root = Path::new("release-resolver-source");
    let command = resolver_build_command(root);
    assert_eq!(command.get_program(), "cargo");
    assert_eq!(command.get_current_dir(), Some(root));
    assert_eq!(
        command.get_args().collect::<Vec<_>>(),
        [
            "build",
            "--locked",
            "--release",
            "--package",
            "cockpit-cli",
            "--bin",
            Path::new(RESOLVER).file_name().unwrap().to_str().unwrap()
        ]
    );
}

pub(super) fn build_and_seal(root: &Path) -> Result<i32> {
    ensure!(
        git_revision(root, "HEAD")? == required("GITHUB_SHA")?,
        "release resolver checkout differs from the workflow revision"
    );
    let status = resolver_build_command(root)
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
    for retired in [
        "STAGE_INTEL_CANDIDATE",
        "STAGE_APPLE_SILICON_CANDIDATE",
        "PUBLISH_INTEL_CANDIDATE",
        "INPUT_SOURCE_ONLY_PREVIEW",
    ] {
        ensure!(
            env::var(retired).as_deref() != Ok("true"),
            "retired release mode: {retired}"
        );
    }
    let publish_candidate = required("PUBLISH_CANDIDATE")?;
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
        if env::var("INPUT_SOURCE_ONLY_RELEASE_BRANCH").as_deref() == Ok("true") {
            command.arg("--source-only-release-branch");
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
        "INPUT_SOURCE_ONLY_RELEASE_BRANCH",
    ]
    .into_iter()
    .any(|name| {
        env::var(name).is_ok_and(|value| {
            !value.is_empty()
                && (!matches!(name, "INPUT_SOURCE_ONLY_RELEASE_BRANCH") || value == "true")
        })
    });
    let selection = (!source_only)
        .then(|| read_json(root, SELECTION))
        .transpose()?;
    let mut command = prepare_resolver(root, ResolverAction::ResolvePlan, selection.as_ref())?;
    if selection
        .as_ref()
        .map(WorkItemSelection::archived_contract)
        .transpose()?
        .flatten()
        .is_some()
    {
        command.args([
            "--archived-destination-binding",
            &required("ARCHIVED_DESTINATION_BINDING")?,
        ]);
    }
    let status = command.status().context("resolve the typed ReleasePlan")?;
    if !status.success() {
        return Ok(child_exit(status));
    }
    let status = resolver(root, "__export-workflow-release-plan")?
        .status()
        .context("export the typed ReleasePlan outputs")?;
    Ok(child_exit(status))
}

struct HistoricalArchiveSource<'a> {
    work_item: &'a str,
    finish: &'a str,
    archive: &'a str,
    historical_pr: &'a str,
}

#[derive(Debug, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CurrentArchivedDestination {
    repository_id: std::num::NonZeroU64,
    repository: String,
    default_branch: String,
    default_head: String,
    release_tag: String,
    local_tag: ArchivedLocalTag,
}

#[derive(Debug, Deserialize, serde::Serialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
enum ArchivedLocalTag {
    Absent,
    Commit { object: String, commit: String },
}

impl CurrentArchivedDestination {
    fn historical_pull_number<'a>(&self, source: &HistoricalArchiveSource<'a>) -> Result<&'a str> {
        ensure!(
            matches!(
                &self.local_tag,
                ArchivedLocalTag::Commit { object, commit }
                    if is_full_commit(object) && commit == source.finish
            ),
            "the selected historical source is not the exact locally observed release tag; preserve the archive and re-observe, or use an already authorized successor via work-item recover"
        );
        let prefix = format!("https://github.com/{}/pull/", self.repository);
        let number = source.historical_pr.strip_prefix(&prefix)
            .context("the historical PR belongs to another repository; do not reinterpret the archived source as deployment authority")?;
        ensure!(
            number
                .as_bytes()
                .first()
                .is_some_and(|byte| (b'1'..=b'9').contains(byte))
                && number.bytes().all(|byte| byte.is_ascii_digit()),
            "historical archive PR number is invalid"
        );
        Ok(number)
    }
}

fn observe_current_destination(
    root: &Path,
    source: &HistoricalArchiveSource<'_>,
    repository: &str,
    tag: &str,
) -> Result<CurrentArchivedDestination> {
    let output = resolver(root, "__verify-release-transition")?
        .arg("--repo")
        .arg(root)
        .args([
            "--source",
            source.finish,
            "--merge",
            source.archive,
            "--work-item",
            source.work_item,
        ])
        .args([
            "--observe-current-destination",
            "--provider-repository",
            repository,
            "--release-tag",
            tag,
        ])
        .output()
        .context("observe independently authorized release destination")?;
    ensure!(
        output.status.success(),
        "current deployment destination/ref is unconfirmed: {}; preserve the archive and use an existing authorized successor via work-item recover if appropriate",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    let destination: CurrentArchivedDestination = serde_json::from_slice(&output.stdout)?;
    ensure!(
        destination.repository == repository
            && destination.release_tag == tag
            && !destination.default_branch.is_empty()
            && is_full_commit(&destination.default_head),
        "current destination observation did not identify this release request"
    );
    Ok(destination)
}

fn committed_archive_record(root: &Path, revision: &str, record: &str) -> Result<Vec<u8>> {
    ensure!(
        is_full_commit(revision),
        "historical archive revision is not immutable"
    );
    let output = Command::new("git")
        .current_dir(root)
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("--no-replace-objects")
        .args(["show", &format!("{revision}:{record}")])
        .output()?;
    ensure!(
        output.status.success() && output.stderr.is_empty() && output.stdout.len() <= 1024 * 1024,
        "the exact historical Contract cannot be read locally; preserve the archive"
    );
    Ok(output.stdout)
}

fn read_historical_pr_after_destination(
    source: &HistoricalArchiveSource<'_>,
    mut observe: impl FnMut() -> Result<CurrentArchivedDestination>,
    query: impl FnOnce(&str) -> Result<Value>,
) -> Result<(CurrentArchivedDestination, Value)> {
    let destination = observe()?;
    let number = destination.historical_pull_number(source)?;
    let endpoint = format!("repos/{}/pulls/{number}", destination.repository);
    let pr = query(&endpoint)?;
    let id = destination.repository_id.get();
    ensure!(
        pr["base"]["repo"]["id"].as_u64() == Some(id)
            && pr["head"]["repo"]["id"].as_u64() == Some(id),
        "historical PR is not affiliated with the same independently verified provider repository"
    );
    ensure!(
        observe()? == destination,
        "deployment destination or exact local release references changed; no archived provider evidence was produced"
    );
    Ok((destination, pr))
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
    ensure!(
        work_item.starts_with("WI-")
            && work_item
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')),
        "archived work item identifier is invalid"
    );
    let finish = selection
        .release_source_revision
        .as_deref()
        .context("archived release source revision missing")?;
    let archive = selection
        .head_revision
        .as_deref()
        .context("archived release merge revision missing")?;
    let archived_path = format!(".ai/work-items/archive/{work_item}.contract.json");
    ensure!(
        contract_path == Path::new(&archived_path),
        "historical archive Contract path is not exact"
    );
    let contract_bytes = committed_archive_record(root, archive, &archived_path)?;
    let source_path = format!(".ai/work-items/active/{work_item}.contract.json");
    ensure!(
        contract_bytes == committed_archive_record(root, finish, &source_path)?,
        "archived Contract differs from the historical finish Contract; do not query a provider or continue"
    );
    let contract: Value = serde_json::from_slice(&contract_bytes)?;
    let source = HistoricalArchiveSource {
        work_item,
        finish,
        archive,
        historical_pr: contract["resourceContext"]["pullRequest"]
            .as_str()
            .context("historical PR missing from release Contract")?,
    };
    let repository = required("GITHUB_REPOSITORY")?;
    let tag = required("INPUT_TO_TAG")?;
    let (destination, pr_evidence) = read_historical_pr_after_destination(
        &source,
        || observe_current_destination(root, &source, &repository, &tag),
        |endpoint| github_json(root, &["api", "--hostname", "github.com", endpoint]),
    )?;
    let bytes = serde_json::to_vec(&pr_evidence)?;
    ensure!(
        bytes.len() <= 16 * 1024 * 1024,
        "provider PR response exceeds verification budget"
    );
    let mut child = resolver(root, "__verify-release-transition")?
        .arg("--repo")
        .arg(root)
        .args([
            "--source",
            source.finish,
            "--merge",
            source.archive,
            "--work-item",
            source.work_item,
        ])
        .args(["--provider-repository", &destination.repository])
        .args(["--provider-pr-json", "-"])
        .args(["--provider-default-head", &destination.default_head])
        .stdin(Stdio::piped())
        .spawn()
        .context("start archived release provider binding verification")?;
    let send = child
        .stdin
        .take()
        .context("open archive verifier input")?
        .write_all(&bytes);
    let status = child
        .wait()
        .context("wait for archived release provider binding verification")?;
    if !status.success() {
        return Ok(child_exit(status));
    }
    send.context("send transient provider PR response")?;
    let output = env::var_os("GITHUB_OUTPUT").context("GITHUB_OUTPUT missing")?;
    writeln!(
        fs::OpenOptions::new().append(true).open(output)?,
        "archived_destination_binding={}",
        serde_json::to_string(&json!({
            "workItem": source.work_item,
            "finish": source.finish,
            "archive": source.archive,
            "destination": destination,
        }))?
    )?;
    Ok(0)
}

#[cfg(test)]
mod archived_destination_tests {
    use super::{
        ArchivedLocalTag, CurrentArchivedDestination, HistoricalArchiveSource,
        read_historical_pr_after_destination,
    };

    #[test]
    fn unknown_destination_skips_pr_query_and_a_changed_ref_produces_no_evidence() {
        use std::cell::Cell;

        let finish = &"a".repeat(40);
        let historical = HistoricalArchiveSource {
            work_item: "WI-FIXTURE",
            finish,
            archive: &"c".repeat(40),
            historical_pr: "https://github.com/example/project/pull/1",
        };
        let make = |head| CurrentArchivedDestination {
            repository_id: 1.try_into().unwrap(),
            repository: "example/project".into(),
            default_branch: "release/current".into(),
            default_head: head,
            release_tag: "v1.1.3".into(),
            local_tag: ArchivedLocalTag::Commit {
                object: "b".repeat(40),
                commit: finish.to_owned(),
            },
        };
        assert!(
            read_historical_pr_after_destination(
                &historical,
                || anyhow::bail!("unknown authorized destination"),
                |_| panic!("an unknown destination must not query the historical PR"),
            )
            .is_err()
        );

        let observations = Cell::new(0);
        let queries = Cell::new(0);
        let guarded = |changed: bool, head_repository: u64| {
            observations.set(0);
            queries.set(0);
            read_historical_pr_after_destination(
                &historical,
                || {
                    let n = observations.get();
                    observations.set(n + 1);
                    Ok(make(if n == 0 || !changed {
                        "e".repeat(40)
                    } else {
                        "f".repeat(40)
                    }))
                },
                |endpoint| {
                    assert_eq!(endpoint, "repos/example/project/pulls/1");
                    queries.set(queries.get() + 1);
                    Ok(
                        serde_json::json!({"base":{"repo":{"id":1}}, "head":{"repo":{"id":head_repository}}}),
                    )
                },
            )
        };
        assert!(guarded(false, 1).is_ok());
        assert_eq!((observations.get(), queries.get()), (2, 1));
        assert!(guarded(true, 1).is_err());
        assert_eq!((observations.get(), queries.get()), (2, 1));
        assert!(guarded(false, 2).is_err());
        assert_eq!((observations.get(), queries.get()), (1, 1));
    }

    #[test]
    fn independently_bound_deployment_and_historical_source_are_not_interchanged() {
        let finish = &"a".repeat(40);
        let archive = &"c".repeat(40);
        let mut historical = HistoricalArchiveSource {
            work_item: "WI-FIXTURE",
            finish,
            archive,
            historical_pr: "https://github.com/example/project/pull/1",
        };
        let mut destination = CurrentArchivedDestination {
            repository_id: 1.try_into().unwrap(),
            repository: "example/project".into(),
            default_branch: "release/current".into(),
            default_head: "e".repeat(40),
            release_tag: "v1.1.3".into(),
            local_tag: ArchivedLocalTag::Commit {
                object: "b".repeat(40),
                commit: finish.to_owned(),
            },
        };
        assert_ne!(destination.default_head, historical.finish);
        assert_eq!(
            destination.historical_pull_number(&historical).unwrap(),
            "1"
        );
        historical.historical_pr = "https://github.com/foreign/project/pull/1";
        assert!(destination.historical_pull_number(&historical).is_err());
        historical.historical_pr = "https://github.com/example/project/pull/1";
        destination.local_tag = ArchivedLocalTag::Absent;
        assert!(destination.historical_pull_number(&historical).is_err());
        destination.local_tag = ArchivedLocalTag::Commit {
            object: "b".repeat(40),
            commit: "d".repeat(40),
        };
        assert!(destination.historical_pull_number(&historical).is_err());
    }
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
    tag: Option<String>,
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
        tag,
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
    let tree_expression = format!("{source_revision}^{{tree}}");
    let source_tree = git_revision(root, &tree_expression)?;
    ensure!(
        matches!(mode.as_str(), "source_only_release" | "normal_release"),
        "retired or acceptance-only release mode cannot enter fresh source binding"
    );
    let source_path = if mode == "source_only_release" {
        let evidence =
            source_release_evidence.context("source-only release plan has no public evidence")?;
        let independent = env::var("INPUT_SOURCE_ONLY_RELEASE_BRANCH").as_deref() == Ok("true");
        ensure!(
            source_contract_path.is_none() && contract_path.is_none(),
            "source-only release cannot carry a private Contract path"
        );
        ensure!(
            independent,
            "legacy clean-source binding is retired; require the independent release branch"
        );
        {
            let branch = evidence["branchBinding"]
                .as_object()
                .context("missing independent release branch binding")?;
            let expected_branch = format!(
                "release/{}",
                tag.as_deref().context("missing planned release tag")?
            );
            let (directory, name) =
                open_parent(root, Path::new("tests/ci/repository_gate_manifest.json"))?;
            let mut manifest = regular(&directory, &name)?;
            let mut hasher = Sha256::new();
            io::copy(&mut manifest, &mut hasher)?;
            let manifest_digest = format!("sha256:{:x}", hasher.finalize());
            let run_id: u64 = required("GITHUB_RUN_ID")?.parse()?;
            let run_attempt: u64 = required("GITHUB_RUN_ATTEMPT")?.parse()?;
            let field = |key: &str| branch.get(key).and_then(Value::as_str);
            ensure!(
                mode == "source_only_release"
                    && head_revision == source_revision
                    && git_revision(root, "HEAD")? == source_revision
                    && required("GITHUB_REF")? == format!("refs/heads/{expected_branch}")
                    && field("branch") == Some(expected_branch.as_str())
                    && field("candidateRevision") == Some(source_revision.as_str())
                    && field("candidateTree") == Some(source_tree.as_str())
                    && field("workflowRevision") == Some(source_revision.as_str())
                    && required("GITHUB_WORKFLOW_SHA")? == source_revision
                    && field("manifestDigest") == Some(manifest_digest.as_str())
                    && run_id != 0
                    && run_attempt == 1
                    && branch.get("runId").and_then(Value::as_u64) == Some(run_id)
                    && branch.get("runAttempt").and_then(Value::as_u64) == Some(run_attempt)
                    && field("actor") == Some(required("GITHUB_ACTOR")?.as_str())
                    && evidence["target"]["sourceRevision"].as_str()
                        == Some(base_revision.as_str()),
                "independent release source binding differs from current branch, tree, manifest, anchor or dispatch"
            );
        }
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
        "source_revision={source_revision}\nsource_tree={source_tree}\nsource_base_revision={base_revision}\nsource_contract_path={source_path}"
    )?;
    Ok(0)
}
