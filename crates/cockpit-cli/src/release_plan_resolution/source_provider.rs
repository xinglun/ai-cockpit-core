use cockpit_cli::release_observation::ReleaseObservation;
mod archived_destination;
mod platform_ci;
mod release_branch;
use platform_ci::VerifiedSkippedJobs;

pub(crate) use archived_destination::{bound_archive_source, observe_current_archived_destination};

use anyhow::{Context, Result, ensure};
use cockpit_protocol::source_release::{
    MergedSourceObservation, SourceCiObservation, SourceReleaseEvidence, SourceReleaseTarget,
    check_source_release_observations,
};
use cockpit_release::published_predecessor::{
    PairPurpose, PublishedRelease, select_published_predecessor,
};
use serde::Deserialize;
use std::num::NonZeroU64;

#[derive(Debug, thiserror::Error)]
enum ProviderBindingError {
    #[error("provider run identity does not match the required CI workflow")]
    RequiredCiIdentity,
    #[error(
        "the authenticated release run does not bind the repository and expected source branch"
    )]
    DispatchIdentity,
    #[error("source-only publication requires an authenticated authorized release initiator")]
    DispatchAuthority,
    #[error(
        "source-only release requires an explicit full-publication dispatch without managed or recovery inputs"
    )]
    ModeConflict,
}

const CI_PATH: &str = ".github/workflows/ci.yml";
const REQUIRED_CI_JOBS: &[&str] = &[
    "route",
    "Dependency audit",
    "quality",
    "Linux SBOM smoke gate",
    "windows-runtime",
    "macos-workspace",
    "v1-behavioral-oracle",
];

#[derive(Deserialize)]
pub(super) struct Repository {
    pub(super) id: NonZeroU64,
    pub(super) default_branch: String,
}

#[derive(Deserialize)]
struct RepositoryIdentity {
    id: NonZeroU64,
}

#[derive(Deserialize)]
struct PullBranch {
    sha: String,
    #[serde(rename = "ref")]
    branch: String,
    repo: RepositoryIdentity,
}

#[derive(Deserialize)]
pub(super) struct PullRequest {
    number: NonZeroU64,
    merged: bool,
    state: String,
    merge_commit_sha: String,
    base: PullBranch,
    head: PullBranch,
}

#[derive(Deserialize)]
struct GitObject {
    sha: String,
}

#[derive(Deserialize)]
pub(super) struct GitCommit {
    sha: String,
    tree: GitObject,
    parents: Vec<GitObject>,
}

#[derive(Deserialize)]
pub(super) struct Workflow {
    id: NonZeroU64,
    path: String,
}

#[derive(Deserialize)]
pub(super) struct Run {
    id: NonZeroU64,
    workflow_id: NonZeroU64,
    run_attempt: NonZeroU64,
    path: String,
    repository: RepositoryIdentity,
    head_sha: String,
    event: String,
    status: String,
    conclusion: Option<String>,
}

#[derive(Deserialize)]
struct Jobs {
    total_count: usize,
    jobs: Vec<Job>,
}

#[derive(Deserialize)]
struct Job {
    name: String,
    status: String,
    conclusion: Option<String>,
    #[serde(flatten)]
    provider: JobProviderIdentity,
}

#[derive(Default, Deserialize)]
struct JobProviderIdentity {
    id: Option<NonZeroU64>,
    run_id: Option<NonZeroU64>,
    run_attempt: Option<NonZeroU64>,
    head_sha: Option<String>,
    steps: Option<Vec<serde_json::Value>>,
}

fn verify_required_jobs(result: &Jobs, skipped: Option<&VerifiedSkippedJobs>) -> Result<()> {
    ensure!(
        result.jobs.len() == result.total_count,
        "CI job results are incomplete"
    );
    let rejected = REQUIRED_CI_JOBS
        .iter()
        .copied()
        .filter(|name| {
            let mut observed = result.jobs.iter().filter(|job| job.name == *name);
            !observed.next().is_some_and(|job| {
                job.status == "completed"
                    && (job.conclusion.as_deref() == Some("success")
                        || skipped.is_some_and(|verified| verified.admits(job)))
            }) || observed.next().is_some()
        })
        .collect::<Vec<_>>();
    ensure!(
        rejected.is_empty(),
        "required CI jobs missing, skipped, failed or ambiguous: {}",
        rejected.join(", ")
    );
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct RevisionBinding {
    schema_version: u32,
    kind: String,
    event_name: String,
    event_base_revision: String,
    tested_base_revision: String,
    source_head_revision: String,
    route_head_revision: String,
    tested_revision: String,
    tested_parents: Vec<String>,
}

impl RevisionBinding {
    pub(super) fn tested_revision(&self) -> &str {
        &self.tested_revision
    }
}

pub(super) struct ObservedSource {
    pub(super) repository: Repository,
    pub(super) pull: PullRequest,
    pub(super) merge: GitCommit,
    pub(super) workflow: Workflow,
    pub(super) run: Run,
    pub(super) binding: RevisionBinding,
    pub(super) tested: GitCommit,
}

pub(super) fn verify_provider_source(
    target: &SourceReleaseTarget,
    run_id: NonZeroU64,
    facts: ObservedSource,
) -> Result<SourceReleaseEvidence> {
    let ObservedSource {
        repository,
        pull,
        merge,
        workflow,
        run,
        binding,
        tested,
    } = facts;
    ensure!(
        repository.id == target.repository_id
            && repository.default_branch == target.default_branch
            && pull.state == "closed",
        "provider default branch or pull request binding does not match"
    );
    let workflow_matches = workflow.id == target.required_workflow
        && workflow.path == CI_PATH
        && run.path == CI_PATH
        && run.id == run_id
        && run.head_sha == pull.head.sha;
    if !workflow_matches {
        return Err(ProviderBindingError::RequiredCiIdentity.into());
    }
    ensure!(
        merge.sha == pull.merge_commit_sha
            && merge
                .parents
                .iter()
                .map(|entry| entry.sha.as_str())
                .eq([pull.base.sha.as_str(), pull.head.sha.as_str(),]),
        "provider merge commit must have exactly the observed base and review parents"
    );
    ensure!(
        binding.schema_version == 1
            && binding.kind == "ci_revision_binding"
            && binding.event_name == "pull_request"
            && binding.source_head_revision == run.head_sha
            && binding.route_head_revision == run.head_sha
            && binding.event_base_revision == pull.base.sha
            && binding.tested_base_revision == pull.base.sha
            && binding.tested_revision == tested.sha
            && binding
                .tested_parents
                .iter()
                .map(String::as_str)
                .eq([pull.base.sha.as_str(), pull.head.sha.as_str(),])
            && tested
                .parents
                .iter()
                .map(|entry| entry.sha.as_str())
                .eq([pull.base.sha.as_str(), pull.head.sha.as_str(),]),
        "CI revision artifact disagrees with GitHub's test commit or the merged parents"
    );
    let evidence = SourceReleaseEvidence {
        target: target.clone(),
        base_revision: pull.base.sha.clone(),
        reviewed_revision: pull.head.sha.clone(),
        tested_revision: tested.sha,
        required_ci_run: run_id,
        branch_binding: None,
    };
    check_source_release_observations(
        target,
        &MergedSourceObservation {
            repository_id: pull.base.repo.id,
            head_repository_id: pull.head.repo.id,
            pull_request: pull.number,
            base_branch: pull.base.branch,
            base_revision: pull.base.sha,
            reviewed_revision: pull.head.sha,
            merge_revision: merge.sha,
            merge_tree: merge.tree.sha,
            merged: pull.merged,
        },
        &SourceCiObservation {
            repository_id: run.repository.id,
            workflow: run.workflow_id,
            run: run.id,
            pull_request: pull.number,
            base_revision: binding.tested_base_revision,
            reviewed_revision: binding.source_head_revision,
            tested_tree: tested.tree.sha,
            event: run.event,
            status: run.status,
            conclusion: run.conclusion.context("CI has no terminal conclusion")?,
        },
    )?;
    Ok(evidence)
}

#[derive(clap::Parser)]
#[command(name = "ai-cockpit __release-source-provider-preflight")]
struct Options {
    #[arg(long)]
    repo: std::path::PathBuf,
    #[arg(long)]
    repository: String,
    #[arg(long)]
    source_revision: String,
    #[arg(long)]
    pull_request: NonZeroU64,
    #[arg(long)]
    ci_run: NonZeroU64,
    #[arg(long)]
    planned_tag: Option<String>,
    #[arg(long, requires = "planned_tag")]
    previous_tag: Option<String>,
}

fn repository_path(value: &str) -> Result<&str> {
    fn segment(value: &str) -> bool {
        !matches!(value, "" | "." | "..")
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    }
    let (owner, name) = value
        .split_once('/')
        .context("repository must be owner/name")?;
    ensure!(
        segment(owner) && segment(name),
        "repository must be owner/name"
    );
    Ok(value)
}

fn object_id(value: &str) -> Result<&str> {
    ensure!(
        cockpit_core::lower_hex::has_width(value, &[40]) && value.bytes().any(|byte| byte != b'0'),
        "expected a full Git object identity"
    );
    Ok(value)
}

fn git_output(root: &std::path::Path, args: &[&str]) -> Result<Vec<u8>> {
    let mut guarded = vec![
        "--no-replace-objects",
        "--no-optional-locks",
        "-c",
        "core.fsmonitor=false",
    ];
    guarded.extend_from_slice(args);
    super::git(root, &guarded)
        .map(|output| output.stdout)
        .with_context(|| format!("cannot verify local Git facts for {}", args[0]))
}

fn verify_origin(root: &std::path::Path, repository: &str) -> Result<()> {
    let repository = repository_path(repository)?;
    let remote = String::from_utf8(git_output(root, &["remote", "get-url", "origin"])?)?;
    let expected = format!("https://github.com/{repository}");
    ensure!(
        remote.trim_end() == expected || remote.trim_end() == format!("{expected}.git"),
        "Git origin is not the selected release repository"
    );
    Ok(())
}

fn verify_source_checkout(root: &std::path::Path, revision: &str) -> Result<String> {
    ensure!(
        std::str::from_utf8(&git_output(root, &["rev-parse", "HEAD"])?)?.trim_end() == revision,
        "checkout is not the exact requested release source"
    );
    ensure!(
        git_output(root, &["status", "--porcelain=v1", "--untracked-files=no"])?.is_empty(),
        "tracked files differ from the release source"
    );
    let tracked = git_output(root, &["ls-tree", "-rz", "--name-only", revision])?;
    ensure!(
        tracked
            .split(|byte| *byte == 0)
            .filter(|name| *name == b".ai" || name.starts_with(b".ai/"))
            .all(|name| name == b".ai/README.md"),
        "source-only release contains tracked private governance files"
    );
    let expr = format!("{revision}^{{tree}}");
    let tree = String::from_utf8(git_output(root, &["rev-parse", "--verify", &expr])?)?;
    Ok(object_id(tree.trim_end())?.to_owned())
}

fn github_json<T: serde::de::DeserializeOwned>(
    root: &std::path::Path,
    endpoint: &str,
) -> Result<T> {
    let mut command = std::process::Command::new("gh");
    command
        .current_dir(root)
        .args(["api", "--hostname", "github.com", endpoint]);
    let output = ReleaseObservation::new()
        .output(command)
        .with_context(|| format!("query GitHub for {endpoint}"))?;
    ensure!(output.status.success(), "GitHub check failed: {endpoint}");
    serde_json::from_slice(&output.stdout).with_context(|| format!("read {endpoint}"))
}

fn read_revision_binding(
    root: &std::path::Path,
    repository: &str,
    run_id: NonZeroU64,
) -> Result<RevisionBinding> {
    let directory = tempfile::tempdir().context("prepare temporary CI evidence directory")?;
    let mut command = std::process::Command::new("gh");
    command
        .current_dir(root)
        .args(["run", "download"])
        .arg(run_id.to_string())
        .arg("--repo")
        .arg(format!("github.com/{repository}"))
        .args(["--name", "ci-quality-revision-binding", "--dir"])
        .arg(directory.path());
    let status = ReleaseObservation::new()
        .status(command)
        .context("read CI revision binding from its recorded run")?;
    ensure!(
        status.success(),
        "CI revision binding is missing or unavailable"
    );
    let path = directory.path().join("ci-revision-binding.json");
    let metadata = std::fs::symlink_metadata(&path)?;
    ensure!(
        metadata.is_file() && metadata.len() <= 16 * 1024,
        "invalid CI revision artifact"
    );
    serde_json::from_reader(std::fs::File::open(path)?).context("read typed CI revision binding")
}

pub(super) fn observe_and_verify(
    root: &std::path::Path,
    repository: &str,
    source: &str,
    pull_request: NonZeroU64,
    ci_run: NonZeroU64,
) -> Result<SourceReleaseEvidence> {
    let repository = repository_path(repository)?;
    verify_origin(root, repository)?;
    let source = object_id(source)?;
    let source_tree = verify_source_checkout(root, source)?;
    observe_bound_source(root, repository, source, source_tree, pull_request, ci_run)
}

fn observe_bound_source(
    root: &std::path::Path,
    repository: &str,
    source: &str,
    source_tree: String,
    pull_request: NonZeroU64,
    ci_run: NonZeroU64,
) -> Result<SourceReleaseEvidence> {
    let endpoint = format!("repos/{repository}");
    let repo: Repository = github_json(root, &endpoint)?;
    let pull = github_json(root, &format!("{endpoint}/pulls/{pull_request}"))?;
    let merge = github_json(root, &format!("{endpoint}/git/commits/{source}"))?;
    let workflow: Workflow = github_json(root, &format!("{endpoint}/actions/workflows/ci.yml"))?;
    let run: Run = github_json(root, &format!("{endpoint}/actions/runs/{ci_run}"))?;
    let jobs: Jobs = github_json(
        root,
        &format!(
            "{endpoint}/actions/runs/{ci_run}/attempts/{}/jobs?per_page=100",
            run.run_attempt,
        ),
    )?;
    let attempt = run.run_attempt;
    let binding = read_revision_binding(root, repository, ci_run)?;
    let tested_id = object_id(binding.tested_revision())?;
    let tested = github_json(root, &format!("{endpoint}/git/commits/{tested_id}"))?;
    let target = SourceReleaseTarget {
        repository_id: repo.id,
        default_branch: repo.default_branch.clone(),
        source_revision: source.to_owned(),
        source_tree,
        pull_request,
        required_workflow: workflow.id,
    };
    let evidence = verify_provider_source(
        &target,
        ci_run,
        ObservedSource {
            repository: repo,
            pull,
            merge,
            workflow,
            run,
            binding,
            tested,
        },
    )?;
    if verify_required_jobs(&jobs, None).is_err() {
        let skipped = platform_ci::verify_omissions(root, repository, attempt, &evidence)
            .context("an omitted PR CI suite requires independently verified impact")?;
        verify_required_jobs(&jobs, Some(&skipped))?;
        let current: Run = github_json(root, &format!("{endpoint}/actions/runs/{ci_run}"))?;
        ensure!(
            current.id == ci_run
                && current.workflow_id == evidence.target.required_workflow
                && current.run_attempt == attempt
                && current.repository.id == evidence.target.repository_id
                && current.path == CI_PATH
                && current.head_sha == evidence.reviewed_revision
                && current.event == "pull_request"
                && current.status == "completed"
                && current.conclusion.as_deref() == Some("success"),
            "PR CI attempt changed during omission validation"
        );
        for job in jobs.jobs.iter().filter(|job| skipped.admits(job)) {
            eprintln!(
                "PR CI run {ci_run} attempt {attempt}, job {}: not_run_confirmed_unaffected (not a test pass)",
                job.name
            );
        }
    }
    Ok(evidence)
}

fn tag_state(root: &std::path::Path, tag: &str, source: &str) -> Result<&'static str> {
    ensure!(
        super::canonical_tag(tag),
        "release version must be a canonical tag"
    );
    let verbatim = format!("refs/tags/{tag}");
    let peeled = format!("{verbatim}^{{}}");
    let references = git_output(root, &["ls-remote", "origin", &verbatim, &peeled])?;
    let refs: Vec<_> = std::str::from_utf8(&references)?
        .lines()
        .map(|line| line.split_once('\t').context("invalid tag response"))
        .collect::<Result<_>>()?;
    match refs.as_slice() {
        [] => Ok("available"),
        [(tag_id, name), (commit, resolved)] if *name == verbatim && *resolved == peeled => {
            object_id(tag_id)?;
            ensure!(
                *commit == source,
                "existing release tag points to a different source"
            );
            Ok("bound")
        }
        _ => anyhow::bail!("release tag must be an unambiguous annotated tag"),
    }
}

fn verify_predecessor(
    root: &std::path::Path,
    repository: &str,
    previous: Option<&str>,
    next: &str,
) -> Result<()> {
    let repository = repository_path(repository)?;
    let mut command = std::process::Command::new("gh");
    command.current_dir(root).args([
        "api",
        "--hostname",
        "github.com",
        "--paginate",
        "--slurp",
        &format!("repos/{repository}/releases"),
    ]);
    let result = ReleaseObservation::new()
        .output(command)
        .context("read published Release inventory")?;
    ensure!(
        result.status.success(),
        "published Release inventory is unavailable; verify provider access and rerun"
    );
    let pages: Vec<Vec<PublishedRelease>> = serde_json::from_slice(&result.stdout)?;
    select_published_predecessor(&pages, next, previous, PairPurpose::BeforePublication)
        .map_err(anyhow::Error::msg)?;
    Ok(())
}

pub(super) fn resolve_source_only_plan(
    evidence: SourceReleaseEvidence,
    tag: &str,
    from_tag: Option<String>,
    preview_only: bool,
) -> Result<cockpit_protocol::ReleasePlanEnvelope> {
    use cockpit_protocol::{
        RELEASE_PLAN_SCHEMA_VERSION, ReleaseMode, ReleasePlan, ReleasePlanEnvelope, ReleaseRequest,
    };

    let Some(version) = tag.strip_prefix('v').filter(|_| super::canonical_tag(tag)) else {
        anyhow::bail!("release version must be a canonical tag");
    };
    let request = ReleaseRequest {
        schema_version: RELEASE_PLAN_SCHEMA_VERSION,
        repository_id: evidence.target.repository_id.to_string(),
        work_item_id: None,
        source_work_item_id: None,
        mode: if preview_only {
            ReleaseMode::SourceOnlyPreview
        } else {
            ReleaseMode::SourceOnlyRelease
        },
        publish_target: None,
        publish_selected_platform: false,
        head_revision: evidence.candidate_revision().to_owned(),
        source_revision: evidence.candidate_revision().to_owned(),
        base_revision: evidence.release_base_revision().to_owned(),
        source_release_evidence: Some(evidence),
        contract_path: None,
        contract_digest: None,
        from_tag,
        version: Some(version.into()),
        tag: Some(tag.into()),
        handoff_run_id: None,
        reuse_run_id: None,
        reuse_acceptance_run_id: None,
        source_contract_path: None,
        source_contract_digest: None,
        recovery_evidence: Vec::new(),
        requested_stage: None,
    };
    Ok(ReleasePlanEnvelope::new(ReleasePlan::resolve(request)?)?)
}

fn preview(options: &Options, tag: &str) -> i32 {
    use cockpit_release::{version_consistency, workflow_targets};
    use serde_json::json;

    let source = observe_and_verify(
        &options.repo,
        &options.repository,
        &options.source_revision,
        options.pull_request,
        options.ci_run,
    );
    let version = (|| -> Result<()> {
        ensure!(
            super::canonical_tag(tag),
            "release version must be a canonical tag"
        );
        let version = version_consistency::validate_generated_region_versions(&options.repo)?;
        ensure!(
            tag.strip_prefix('v') == Some(version.as_str()),
            "planned tag differs from the source version"
        );
        Ok(())
    })();
    let targets = workflow_targets::official_release_targets().collect::<Vec<_>>();
    let workflow = (|| -> Result<()> {
        let workflow = std::fs::read_to_string(options.repo.join(".github/workflows/release.yml"))?;
        workflow_targets::check_official_targets(&workflow).map_err(anyhow::Error::msg)
    })();
    let tag_result = verify_origin(&options.repo, &options.repository)
        .and_then(|()| tag_state(&options.repo, tag, &options.source_revision));
    let predecessor = verify_predecessor(
        &options.repo,
        &options.repository,
        options.previous_tag.as_deref(),
        tag,
    );
    let mut findings = Vec::new();
    for (check, error) in [
        ("source_observations", source.as_ref().err()),
        ("source_version", version.as_ref().err()),
        ("official_targets", workflow.as_ref().err()),
        ("remote_tag", tag_result.as_ref().err()),
        ("predecessor", predecessor.as_ref().err()),
    ] {
        if let Some(error) = error {
            findings.push(json!({"check":check,"reason":format!("{error:#}")}));
        }
    }
    let source = source.ok();
    let mut plan = None;
    if findings.is_empty() {
        match source.as_ref().cloned().map(|source| {
            resolve_source_only_plan(source, tag, options.previous_tag.clone(), false)
        }) {
            Some(Ok(envelope)) => plan = Some(envelope),
            Some(Err(error)) => {
                findings.push(json!({"check":"release_plan","reason":format!("{error:#}")}))
            }
            None => findings.push(
                json!({"check":"release_plan","reason":"verified source observations are missing"}),
            ),
        }
    }
    let facts_passed = findings.is_empty();
    println!(
        "{}",
        json!({
            "state": if facts_passed { "release_facts_verified" } else { "release_facts_blocked" },
            "tag": tag,
            "tagState": tag_result.ok(),
            "source": source.as_ref().map(|evidence| &evidence.target),
            "releasePlan": plan,
            "targets": targets,
            "ciRun": options.ci_run,
            "findings": findings,
            "publicationAuthorized": false
        })
    );
    if facts_passed { 0 } else { 2 }
}

pub(crate) fn run(arguments: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    use clap::Parser;
    let options = match Options::try_parse_from(
        std::iter::once(std::ffi::OsString::from(
            "__release-source-provider-preflight",
        ))
        .chain(arguments),
    ) {
        Ok(options) => options,
        Err(error) => {
            let code = if error.use_stderr() { 64 } else { 0 };
            let _ = error.print();
            return code;
        }
    };
    ReleaseObservation::new().within(|| {
        if let Some(tag) = &options.planned_tag {
            return preview(&options, tag);
        }
        match observe_and_verify(
            &options.repo,
            &options.repository,
            &options.source_revision,
            options.pull_request,
            options.ci_run,
        ) {
            Ok(evidence) => {
                let proof = serde_json::json!({
                    "state": "verified_source_observations",
                    "source": evidence.target,
                    "ciRun": options.ci_run,
                });
                println!("{proof}");
                0
            }
            Err(error) => {
                eprintln!("source release preflight: {error:#}");
                2
            }
        }
    })
}

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
struct DispatchActor {
    login: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct ReleaseRun {
    id: NonZeroU64,
    run_attempt: NonZeroU64,
    event: String,
    path: String,
    head_branch: String,
    head_sha: String,
    repository: RepositoryIdentity,
    actor: DispatchActor,
    triggering_actor: DispatchActor,
}

#[derive(Deserialize)]
struct RepositoryPermission {
    permission: String,
    role_name: Option<String>,
}

#[derive(Clone, Copy)]
struct DispatchTarget<'a> {
    repository_id: NonZeroU64,
    expected_branch: &'a str,
    dispatched_head: &'a str,
}

impl<'a> From<&'a SourceReleaseTarget> for DispatchTarget<'a> {
    fn from(target: &'a SourceReleaseTarget) -> Self {
        Self {
            repository_id: target.repository_id,
            expected_branch: &target.default_branch,
            dispatched_head: &target.source_revision,
        }
    }
}

#[cfg(test)]
fn validate_dispatch(
    facts: &ReleaseRun,
    target: &SourceReleaseTarget,
    run_id: NonZeroU64,
    attempt: NonZeroU64,
    actor: &str,
    permission: &str,
) -> Result<()> {
    validate_dispatch_target(facts, target.into(), run_id, attempt, actor, permission)
}

fn validate_dispatch_target(
    facts: &ReleaseRun,
    target: DispatchTarget<'_>,
    run_id: NonZeroU64,
    attempt: NonZeroU64,
    actor: &str,
    permission: &str,
) -> Result<()> {
    let same_dispatch = facts.id == run_id
        && facts.run_attempt == attempt
        && facts.event == "workflow_dispatch"
        && facts.path == ".github/workflows/release.yml"
        && facts.repository.id == target.repository_id
        && facts.head_branch == target.expected_branch
        && facts.head_sha == target.dispatched_head;
    if !same_dispatch {
        return Err(ProviderBindingError::DispatchIdentity.into());
    }
    let authorized_human_actor = facts.actor.kind == "User"
        && facts.triggering_actor.kind == "User"
        && facts.actor.login == actor
        && facts.triggering_actor.login == actor
        && matches!(permission, "admin" | "maintain");
    if !authorized_human_actor {
        return Err(ProviderBindingError::DispatchAuthority.into());
    }
    Ok(())
}

fn verify_dispatch_target(
    root: &std::path::Path,
    repository: &str,
    target: DispatchTarget<'_>,
) -> Result<()> {
    let required = |key: &str| {
        std::env::var(key).with_context(|| format!("missing GitHub Actions identity: {key}"))
    };
    let run_id: NonZeroU64 = required("GITHUB_RUN_ID")?.parse()?;
    let attempt: NonZeroU64 = required("GITHUB_RUN_ATTEMPT")?.parse()?;
    let actor = required("GITHUB_ACTOR")?;
    ensure!(
        !actor.is_empty()
            && actor
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
        "invalid GitHub release initiator"
    );
    ensure!(
        required("GITHUB_SHA")? == target.dispatched_head
            && required("GITHUB_REF")? == format!("refs/heads/{}", target.expected_branch)
            && required("GITHUB_REPOSITORY_ID")?.parse::<NonZeroU64>()? == target.repository_id
            && !required("GH_TOKEN")?.is_empty(),
        "release workflow context does not match the verified source"
    );
    let endpoint = format!("repos/{repository}");
    let run = github_json(
        root,
        &format!("{endpoint}/actions/runs/{run_id}/attempts/{attempt}"),
    )?;
    let permission: RepositoryPermission = github_json(
        root,
        &format!("{endpoint}/collaborators/{actor}/permission"),
    )?;
    let role = if permission.permission == "write"
        && permission.role_name.as_deref() == Some("maintain")
    {
        "maintain"
    } else {
        permission.permission.as_str()
    };
    validate_dispatch_target(&run, target, run_id, attempt, &actor, role)
}

pub(super) fn resolve_authenticated_dispatch(
    root: &std::path::Path,
    options: &super::Options,
    pull_request: NonZeroU64,
    ci_run: NonZeroU64,
) -> Result<cockpit_protocol::ReleasePlanEnvelope> {
    let explicit_source_only_mode = options.event == "workflow_dispatch"
        && options.publish_candidate == "true"
        && !options.source_only_preview
        && options.publish_existing_tag == "false"
        && options.post_release_acceptance == "false"
        && options.close_only == "false"
        && options.publish_target.is_none()
        && options.publish_selected_platform == "false"
        && options.work_item_id.is_none()
        && options.contract_path.is_none()
        && options.source_work_item_id.is_none()
        && options.source_contract_path.is_none()
        && options.handoff_run_id.is_none()
        && options.reuse_run_id.is_none()
        && options.reuse_acceptance_run_id.is_none()
        && options.recovery_evidence.is_empty()
        && options.release_source_revision.is_none();
    if !explicit_source_only_mode {
        return Err(ProviderBindingError::ModeConflict.into());
    }

    ensure!(
        options.source_only_release_branch,
        "legacy clean-source publication is retired; use the independent release branch and five-host validation"
    );
    let repository = std::env::var("GITHUB_REPOSITORY")?;
    let repository = repository_path(&repository)?;
    let tag = &options.to_tag;
    let evidence =
        release_branch::observe(root, repository, &options.head, tag, pull_request, ci_run)?;
    let version = cockpit_release::version_consistency::validate_generated_region_versions(root)?;
    tag_state(root, tag, evidence.candidate_revision())?;
    ensure!(
        tag.strip_prefix('v') == Some(version.as_str()) && evidence.branch_binding.is_some(),
        "formal release requires the verified branch and matching version"
    );
    cockpit_release::workflow_targets::check_official_targets(&std::fs::read_to_string(
        root.join(".github/workflows/release.yml"),
    )?)
    .map_err(anyhow::Error::msg)?;
    let predecessor = (!options.from_tag.is_empty()).then(|| options.from_tag.clone());
    verify_predecessor(root, repository, predecessor.as_deref(), tag)?;
    resolve_source_only_plan(evidence, tag, predecessor, false)
}
